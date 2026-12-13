// Renders a song offline through the same engine that plays it (ripple_wasm), faster than real
// time, then encodes it. Used by export-worker.js; plain functions so Node can test it.
//
// job = {
//   tracks:  [{ lane, gain, pan, mute, solo, active? (false: skipped whole), sends?, sendsPre?, eq?, comp? }],
//   samples: [{ left: Float32Array, right: Float32Array }],
//   clips:   [{ track, sample (index), start, offset, len, gain, fadeIn, fadeOut, powerIn?, powerOut?,
//             gainEnv?, panEnv? }]   frames; equal-power fades (a crossfade) and clip envelopes
//             ([[frame from the clip's start, value]]), as mixwasm.js clipShape
//   midi:    [{ track, start, len, notes: [[start, len, pitch, velocity 0..1]] }]   frames (optional)
//   samplers: [{ track, sample (index), settings: samplerOf }], pads: [{ track, pad, sample, settings: padOf }]
//   tracks may carry instrumentKind 'drift' | 'fm' with drift (driftOf) or fm (fmOf)
//   instruments: [{ track (a lane, or a rack chain's lane), synth, kind, settings? }] (optional, in
//            place of the tracks' instrument fields: core/lite.js instrumentTargets)
//   wavetables: [{ track, settings: wavetableOf, samples: [per oscillator: index of its user table's cycles, or null] }]
//            (optional; tracks then carry instrumentKind)
//   instruments' kind may be any registered instrument's key (core/devices/registry.js
//            INSTRUMENTS: 'analog', 'tension', ...; one that plays a sample, as the Granulator,
//            with `sample`: the index of its sample); a Sampler's settings carry its Simpler
//            mode (played at tempo.bpm)
//   irs: [{ track (a lane, RETURN_LANE + r or MASTER), slot, sample (index) }] (optional):
//            Hybrid Reverbs' own impulse responses, after the devices
//   automation: [{ track, param (0 fader, 1 pan, 2.. sends), points: [[frame, value]] }] (optional)
//   master:  gain, masterFx: masterOf(room) (optional: the master chain),
//   returns: returnsOf(room) (optional: every return track, as tracks are), tempo: { bpm, beats, offset } (optional; the delay follows it),
//   tempoMap: { points, meters, offset } (optional: the tempo as it changes, engine.js tempoMap),
//   start, end: frames to render,
//   pd: { wasm, texts } (optional): Pure Data (ripple_pd.wasm's bytes) and the song's patches'
//          texts, so its patch devices play (pd-web.js pdJobOf); without it they pass through
//   stems: [lane] (optional): tracks, groups and returns (RETURN_LANE + r) tapped after their
//          faders in the same pass; the result's `stems` holds each one's { lane, left, right }
// }

import { flacEncode, quantise } from './flac.js';
import { applyTrackFx, applyReturns, applyInstrument, applySampler, applyPad, addMidiClip, setAutomation, applyMaster, setTempoMap, clipShape, setTaps, applyZone, applyWavetable, wavetableFloats, wavetableTables, applySynth2, driftFloats, fmFloats, applySynth3, applyInstrumentSample } from './mixwasm.js';
import { simplerFloats } from '../../../core/sound4.js';
import { INSTRUMENTS, instrumentFloats } from '../../../core/devices/index.js';
import { wavFloat32, wavPcm } from './wav.js';
import { applyDevices, MASTER, RETURN_LANE } from './mixwasm.js';
import { DeviceSlots, devicesMessage, masterDevices, sendsOnly, trackDelayFrames } from '../../../core/lite.js';
import { WASM_ENV, wasmEnv } from './wasmenv.js';
import { PdBridge, registerPatch } from './pd-bridge.js';

// An owner's free device chain as the engine message: the one the page sent (`devicesMsg`, by
// the slots its automation uses) or made here from `devices`.
const devicesOf = (x) => x.devicesMsg || (Array.isArray(x.devices) ? devicesMessage(x.devices, new DeviceSlots(), x.devCtx) : null);
// The master chain: the fixed one's messages, and its devices (masterDevices puts the fixed
// chain's settings, an export's loudness search's limiter among them, on its devices).
// `fx.slots` ([[device id, slot]]): the slots the page's engine gave them, which its automation
// addresses.
const masterDevicesMsg = (fx) => {
  const slots = new DeviceSlots();
  for (const [id, slot] of fx.slots || []) slots.map.set(id, slot);
  return devicesMessage(masterDevices(fx), slots);
};
// The master's automation (`fx.auto`: [{ param, points }] in timeline frames) for an engine whose
// time starts at timeline frame `at` (a pass over a pre-master render starts at the render's
// start): each envelope from its value there on. The curve of the segment cut is left out.
export function masterAutoAt(fx, at = 0) {
  return (fx?.auto || []).map(({ param, points }) => {
    if (!at) return { param, points };
    const i = points.findIndex((p) => p[0] >= at);
    const later = (i < 0 ? [] : points.slice(i)).map(([f, v, c]) => [f - at, v, c]);
    if (i === 0) return { param, points: later };
    const a = points[(i < 0 ? points.length : i) - 1], b = points[i];
    const v = b ? a[1] + ((b[1] - a[1]) * (at - a[0])) / Math.max(1, b[0] - a[0]) : a[1];
    return { param, points: [[0, v, 0], ...later.filter((p) => p[0] > 0)] };
  });
}
// After the devices: putting a device in a slot takes its slot's automation off.
function applyMasterFx(w, fx, at = 0) {
  applyMaster(w, fx);
  if (Array.isArray(fx.devices)) applyDevices(w, MASTER, masterDevicesMsg(fx));
  for (const a of masterAutoAt(fx, at)) setAutomation(w, MASTER, a.param, a.points);
}

const BLOCK = 4096;
// Automation is ramped block to block; shorter blocks follow its corners closely.
const AUTO_BLOCK = 256;
// Room for delay compensation, as the page's engine has (ripple-wasm BROWSER_LATENCY): the
// export hears every device as playback does, look-ahead limiters looking ahead.
export const RENDER_LATENCY = 4096;

// Where a block of `n` frames rendered from frame `a` lands in an export of `total` frames that
// is `lag` frames late: [the block's first frame to keep, where it goes, how many], or null.
export function linedUp(a, n, lag, total) {
  const from = Math.min(n, Math.max(0, lag - a));
  const at = a + from - lag;
  if (at < 0) return null;
  const len = Math.min(n - from, total - at);
  return len > 0 ? [from, at, len] : null;
}

// An engine for rendering `job`: with Pd of its own and the song's patches when it has some.
export function engineFor(wasm, job) {
  if (!job?.pd?.wasm) return new WebAssembly.Instance(new WebAssembly.Module(wasm), WASM_ENV).exports;
  const pd = new PdBridge();
  const w = new WebAssembly.Instance(new WebAssembly.Module(wasm), wasmEnv(pd)).exports;
  pd.attach(w);
  try {
    pd.load(job.pd.wasm);
    w.rl_pd_ready();
  } catch (e) {
    console.warn('Pd did not load for the render:', e); // the patches pass through
  }
  for (const text of job.pd.texts || []) registerPatch(w, text);
  return w;
}

export function render(wasm, job, progress = () => {}) {
  const w = engineFor(wasm, job);
  const tracks = Math.max(1, ...job.tracks.map((t) => t.lane + 1), ...job.clips.map((c) => c.track + 1), ...(job.midi || []).map((c) => c.track + 1));
  const perTrack = Math.max(1, ...countBy(job.clips.map((c) => c.track)), ...countBy((job.midi || []).map((c) => c.track)));
  w.rl_init(BLOCK, tracks, perTrack, RENDER_LATENCY);
  const view = (ptr, n) => new Float32Array(w.memory.buffer, ptr, n);
  const drain = () => w.rl_process(0); // applies queued commands without making audio

  const ids = job.samples.map((s) => {
    const id = w.rl_sample_new(s.left.length);
    view(w.rl_sample_ptr(id, 0), s.left.length).set(s.left);
    view(w.rl_sample_ptr(id, 1), s.right.length).set(s.right);
    w.rl_sample_commit(id);
    return id;
  });
  let sent = 0;
  const sendCmd = (fn) => { fn(); if (++sent % 1000 === 0) drain(); };
  job.clips.forEach((c, i) => sendCmd(() => { clipShape(w, c); w.rl_clip_add(c.track, i + 1, ids[c.sample], c.start, c.offset, c.len, c.gain, c.fadeIn, c.fadeOut); }));
  for (const t of job.tracks) {
    sendCmd(() => w.rl_track_gain(t.lane, t.gain));
    sendCmd(() => w.rl_track_pan(t.lane, t.pan));
    sendCmd(() => w.rl_track_mute(t.lane, t.mute ? 1 : 0));
    sendCmd(() => w.rl_track_solo(t.lane, t.solo ? 1 : 0));
    if (t.active === false) sendCmd(() => w.rl_track_active(t.lane, 0));
    if (sendsOnly(t)) sendCmd(() => w.rl_track_sends_only(t.lane, 1));
    if (trackDelayFrames(t)) sendCmd(() => w.rl_track_delay(t.lane, trackDelayFrames(t)));
    sendCmd(() => applyTrackFx(w, t.lane, t));
    const dm = devicesOf(t);
    if (dm) sendCmd(() => applyDevices(w, t.lane, dm));
    if (job.instruments) continue; // given lane by lane, below
    if (t.instrument) sendCmd(() => applyInstrument(w, t.lane, t.instrument, t.instrumentKind));
    // The Drift and FM synths' settings ride on the track (drift, fm).
    if (t.instrument && t.instrumentKind === 'drift' && t.drift) sendCmd(() => applySynth2(w, t.lane, 'drift', driftFloats(t.drift)));
    if (t.instrument && t.instrumentKind === 'fm' && t.fm) sendCmd(() => applySynth2(w, t.lane, 'fm', fmFloats(t.fm)));
  }
  // Instruments lane by lane: each track's, and its rack's chains' on their chain lanes.
  for (const x of job.instruments || []) {
    sendCmd(() => applyInstrument(w, x.track, x.synth, x.kind));
    if (x.kind === 'drift' || x.kind === 'fm') sendCmd(() => applySynth2(w, x.track, x.kind, x.kind === 'fm' ? fmFloats(x.settings) : driftFloats(x.settings)));
    // A registered instrument (core/devices/registry.js): its sample, then its numbers.
    const inst = INSTRUMENTS[x.kind];
    if (inst?.media) sendCmd(() => applyInstrumentSample(w, x.track, inst.code, x.sample == null ? -1 : ids[x.sample]));
    if (inst?.floats) sendCmd(() => applySynth3(w, x.track, inst.code, instrumentFloats(x.kind, x.settings)));
  }
  for (const x of job.samplers || []) {
    sendCmd(() => applySampler(w, x.track, { sample: ids[x.sample], settings: x.settings }));
    if (x.settings?.mode) sendCmd(() => applySynth3(w, x.track, 1, simplerFloats(x.settings, job.tempo?.bpm || 120)));
  }
  for (const x of job.wavetables || []) sendCmd(() => applyWavetable(w, x.track, { floats: wavetableFloats(x.settings), tables: wavetableTables(x.settings, x.samples.map((i) => (i == null ? null : ids[i]))) }));
  for (const x of job.zones || []) sendCmd(() => applyZone(w, x.track, x.zone, { sample: ids[x.sample], settings: x.settings }));
  for (const x of job.pads || []) sendCmd(() => applyPad(w, x.track, x.pad, { sample: ids[x.sample], settings: x.settings }));
  (job.midi || []).forEach((c, i) => sendCmd(() => addMidiClip(w, c.track, i + 1, c.start, c.len, c.notes, c.controls)));
  // Returns' devices before the automation: putting a device in a slot takes its automation off.
  if (job.returns) {
    applyReturns(w, job.returns);
    job.returns.forEach((r, i) => { const dm = devicesOf(r); if (dm) sendCmd(() => applyDevices(w, RETURN_LANE + i, dm)); });
  }
  for (const a of job.automation || []) sendCmd(() => setAutomation(w, a.track, a.param, a.points));
  if (job.tempo) w.rl_tempo(job.tempo.bpm, job.tempo.beats, job.tempo.unit || 4, job.tempo.offset);
  if (job.tempoMap?.points?.length) sendCmd(() => setTempoMap(w, job.tempoMap.points, job.tempoMap.meters, job.tempoMap.offset));
  w.rl_master_gain(job.master ?? 1);
  if (job.crossfader && w.rl_crossfader) w.rl_crossfader(job.crossfader);
  if (job.masterFx) applyMasterFx(w, job.masterFx);
  for (const x of job.irs || []) if (w.rl_device_ir) sendCmd(() => w.rl_device_ir(x.track, x.slot, ids[x.sample]));
  const stems = (job.stems || []).map((lane) => ({ lane }));
  if (stems.length) setTaps(w, job.stems);
  w.rl_seek(job.start);
  w.rl_play();
  drain();
  // Export delay compensation: the devices' delays, compensated, make the song this late at
  // the master (and each stem as late as where it meets the mix). The engine renders that much
  // longer and each output skips its own lead, so all of them start on the timeline's frame.
  const lag = w.rl_render_latency(0, 0);
  const lags = stems.map((s) => w.rl_render_latency(2, s.lane));
  const total = Math.max(0, job.end - job.start);
  const end = total + Math.max(lag, ...lags);
  const left = new Float32Array(total), right = new Float32Array(total);
  for (const s of stems) { s.left = new Float32Array(total); s.right = new Float32Array(total); }
  const shaped = job.clips.some((c) => c.gainEnv?.length || c.panEnv?.length);
  const step = job.automation?.length || job.masterFx?.auto?.length || shaped ? AUTO_BLOCK : BLOCK;
  const keep = (into, ptrL, ptrR, a, n, lg) => {
    const x = linedUp(a, n, lg, total);
    if (!x) return;
    const [from, at, len] = x;
    into[0].set(view(ptrL + 4 * from, len), at);
    into[1].set(view(ptrR + 4 * from, len), at);
  };
  // The engine ramps gains across a block when they change. Its gains start at zero, so a
  // one-frame first block reaches full level on the very first frame: no fade-in on the export.
  let done = 0;
  while (done < end) {
    const n = Math.min(done === 0 ? 1 : step, end - done);
    w.rl_process(n);
    keep([left, right], w.rl_out_ptr(0), w.rl_out_ptr(1), done, n, lag);
    stems.forEach((s, i) => keep([s.left, s.right], w.rl_tap_ptr(i, 0), w.rl_tap_ptr(i, 1), done, n, lags[i]));
    done += n;
    if (done % (BLOCK * 64) < step) progress(Math.min(1, done / end));
  }
  progress(1);
  return stems.length ? { left, right, stems } : { left, right };
}

function countBy(list) {
  const m = new Map();
  for (const x of list) m.set(x, (m.get(x) || 0) + 1);
  return [...m.values()];
}

export function peakOf(left, right) {
  let p = 0;
  for (let i = 0; i < left.length; i++) p = Math.max(p, Math.abs(left[i]), Math.abs(right[i]));
  return p;
}

// A render's integrated loudness (LUFS; -Infinity when too short or quiet) and true peak (a
// gain, 4x oversampled), measured by the engine's own meter (BS.1770).
export function analyse(wasm, left, right) {
  const w = new WebAssembly.Instance(new WebAssembly.Module(wasm), WASM_ENV).exports;
  const n = left.length;
  const at = w.rl_analyse_ptr(n); // may grow memory: take the buffer after
  const buf = new Float32Array(w.memory.buffer, at, 2 * n);
  buf.set(left, 0);
  buf.set(right, n);
  w.rl_analyse();
  return { lufs: w.rl_analysed(0), truePeak: w.rl_analysed(1) };
}

const dbOf = (g) => (g > 0 ? 20 * Math.log10(g) : -Infinity);

// Renders to a loudness target. target: { kind: 'none' } (as mixed), { kind: 'peak' } (peak
// normalized to -0.3 dBFS), or { kind: 'lufs', lufs, truePeak } (dBTP). For a LUFS target the
// master limiter is switched on (keeping its release, and its ceiling if lower) and its drive
// is set, pass by pass, until the song measures within 0.3 LU of the target with its true
// peak at or under the ceiling. The song is rendered once, before the master; each pass runs
// only the master chain again. Returns { left, right, lufs, truePeak, passes }.
export function renderTo(wasm, job, target = { kind: 'none' }, progress = () => {}) {
  const renderWith = (masterFx, p, gain) => render(wasm, { ...job, masterFx, master: gain ?? job.master }, p);
  return toTarget(renderWith, wasm, job.masterFx, target, progress, job.master ?? 1);
}

// The master chain switched off: what a pre-master render uses.
export const masterOff = (fx = {}) => ({
  eq: { ...(fx.eq || {}), on: false }, comp: { ...(fx.comp || {}), on: false }, limiter: { ...(fx.limiter || { gain: 0, ceiling: -1, release: 100 }), on: false },
  ...(Array.isArray(fx.devices) ? { devices: masterDevices(fx, true) } : {}),
});

// Runs a pre-master render through the master chain `fx` and fader `gain`, in the engine's
// own code, and measures it. Returns { left, right, lufs, truePeak }; `pre` is left as it was.
export function masterPass(wasm, pre, fx, gain = 1) {
  const w = new WebAssembly.Instance(new WebAssembly.Module(wasm), WASM_ENV).exports;
  w.rl_init(BLOCK, 1, 1, RENDER_LATENCY);
  applyMasterFx(w, fx, fx.autoAt || 0);
  w.rl_master_gain(gain);
  // The chain in (an empty pass), to ask how late it makes the sound: it looks ahead as it
  // does live, and runs on that much past the end, which is then taken off the start.
  w.rl_analyse_ptr(0);
  w.rl_master_apply();
  const lead = w.rl_render_latency(1, 0);
  const n = pre.left.length, m = n + lead;
  const at = w.rl_analyse_ptr(m); // may grow memory: take the buffer after
  new Float32Array(w.memory.buffer, at, n).set(pre.left);
  new Float32Array(w.memory.buffer, at + 4 * m, n).set(pre.right);
  w.rl_master_apply();
  const left = new Float32Array(w.memory.buffer, at + 4 * lead, n).slice();
  const right = new Float32Array(w.memory.buffer, at + 4 * (m + lead), n).slice();
  const to = w.rl_analyse_ptr(n);
  new Float32Array(w.memory.buffer, to, n).set(left);
  new Float32Array(w.memory.buffer, to + 4 * n, n).set(right);
  w.rl_analyse();
  return { left, right, lufs: w.rl_analysed(0), truePeak: w.rl_analysed(1) };
}

// The same, through any renderer: `renderWith(masterFx, progress, gain)` renders the song with
// that master chain and master fader (gain undefined: the song's own) and returns (or resolves
// with) { left, right } — the desktop engine does it with the plug-ins. Returns a promise when
// the renderer does.
export function toTarget(renderWith, wasm, masterFx, target = { kind: 'none' }, progress = () => {}, gain = 1) {
  const then = (x, f) => (x && typeof x.then === 'function' ? x.then(f) : f(x));
  if (target.kind !== 'lufs') {
    return then(renderWith(masterFx, progress), (out) => {
      if (target.kind === 'peak') normalize(out.left, out.right);
      return { ...out, ...analyse(wasm, out.left, out.right), passes: 1 };
    });
  }
  const search = targetSearch(masterFx, target);
  return then(renderWith(masterOff(masterFx || {}), (p) => progress(p * SONG_SHARE), 1), (pre) => {
    for (;;) {
      const out = masterPass(wasm, pre, search.fx(), gain);
      const done = search.done(out);
      progress(SONG_SHARE + ((1 - SONG_SHARE) * search.passes) / PASSES);
      if (done) { progress(1); return { ...out, passes: search.passes }; }
    }
  });
}

const PASSES = 5, SONG_SHARE = 0.85; // passes at most; the render's share of the progress bar

// The search for a LUFS target's limiter drive: `fx()` is the master chain to try next, and
// `done(measured)` (a pass's { lufs, truePeak }) says whether that pass is the one to keep
// (within 0.3 LU, its true peak at or under the ceiling, or out of passes), else moves on.
export function targetSearch(masterFx, target) {
  const fx = masterFx || {};
  const was = fx.limiter || { on: false, gain: 0, ceiling: -1, release: 100 };
  let ceiling = Math.min(was.on ? was.ceiling : -1, target.truePeak ?? -1);
  let drive = was.on ? was.gain : 0;
  let passes = 0;
  return {
    get passes() { return passes; },
    // Whether the next pass is the last there will be.
    get last() { return passes + 1 >= PASSES; },
    fx: () => ({ ...fx, limiter: { on: true, gain: drive, ceiling, release: was.release ?? 100 } }),
    done(out) {
      passes++;
      if (!Number.isFinite(out.lufs) || passes >= PASSES) return true;
      const short = target.lufs - out.lufs, over = dbOf(out.truePeak) - (target.truePeak ?? -1);
      if (Math.abs(short) < 0.3 && over <= 0.05) return true;
      drive = Math.max(-24, Math.min(24, drive + short));
      if (over > 0.05) ceiling -= over;
      return false;
    },
  };
}

// The same through the desktop engine (native.js), with the plug-ins, without the audio
// coming to the page until the end: the song is rendered once and kept there, each pass runs
// natively on it and only its measure comes back, and the chosen pass is kept in place.
// link: { renderKeep(messages, start, frames, progress), masterPass({ chain, keep, normalize })
// → { lufs, truePeak, peak }, rendered() → { left, right, buffer } }. `messages` describe the
// song (song.offlineMessages). Resolves with { left, right, buffer, lufs, truePeak, peak, passes }.
export async function toTargetNative(link, messages, job, target = { kind: 'none' }, progress = () => {}) {
  const frames = job.end - job.start, gain = job.master ?? 1, fx = job.masterFx || {};
  const chainOf = (masterFx, g) => [
    { type: 'masterfx', ...masterFx },
    ...(Array.isArray(masterFx.devices) ? [{ type: 'devices', track: MASTER, ...masterDevicesMsg(masterFx) }] : []),
    ...(g == null ? [] : [{ type: 'master', gain: g }]),
  ];
  // The master's automation goes with its chain, by the slots `fx.slots` gives its devices (the
  // song's messages' own is left out): from the timeline's start in a whole render, from the
  // render's start in a pass over one; none in a render before the master.
  const withAuto = (masterFx, g, at) => [...chainOf(masterFx, g), ...masterAutoAt(masterFx, at).map((a) => ({ type: 'automation', track: MASTER, ...a }))];
  const song = messages.filter((m) => !(m.type === 'automation' && m.track === MASTER));
  if (target.kind !== 'lufs') {
    await link.renderKeep([...song, ...withAuto(fx, undefined, 0)], job.start, frames, (p) => progress(p * SONG_SHARE));
    const m = await link.masterPass({ normalize: target.kind === 'peak' });
    progress(1);
    return { ...(await link.rendered()), ...m, passes: 1 };
  }
  await link.renderKeep([...song, ...chainOf(masterOff(fx), 1)], job.start, frames, (p) => progress(p * SONG_SHARE));
  const search = targetSearch(fx, target);
  let m;
  for (;;) {
    const chain = withAuto(search.fx(), gain, fx.autoAt || 0), last = search.last;
    m = await link.masterPass({ chain, keep: last });
    const done = search.done(m);
    progress(SONG_SHARE + ((1 - SONG_SHARE) * search.passes) / PASSES);
    if (done) {
      if (!last) m = await link.masterPass({ chain, keep: true }); // the same pass, kept
      break;
    }
  }
  progress(1);
  return { ...(await link.rendered()), ...m, passes: search.passes };
}

// Scales to a peak of -0.3 dBFS.
export function normalize(left, right) {
  const p = peakOf(left, right);
  if (!p) return;
  const g = 10 ** (-0.3 / 20) / p;
  for (let i = 0; i < left.length; i++) { left[i] *= g; right[i] *= g; }
}

// MP3 through ripple_mp3.wasm (rusty_mp3, pure Rust, Apache-2.0): 48 kHz CBR at `kbps`.
export function encodeMp3(mp3wasm, left, right, kbps) {
  const m = new WebAssembly.Instance(new WebAssembly.Module(mp3wasm), {}).exports;
  const n = left.length;
  const at = m.mp3_input(n); // may grow memory: take the buffer after
  const input = new Float32Array(m.memory.buffer, at, 2 * n);
  for (let i = 0; i < n; i++) { input[2 * i] = left[i]; input[2 * i + 1] = right[i]; }
  const len = m.mp3_encode(n, kbps);
  if (len < 0) throw new Error('the MP3 encoder failed');
  const bytes = new Uint8Array(m.memory.buffer, m.mp3_output(), len).slice();
  m.mp3_free();
  return bytes;
}

// format: { kind: 'wav' | 'flac' | 'mp3', bits: 16 | 24 | 32 (32 is float, WAV only), or kbps
// for MP3 }. MP3 needs the encoder module's bytes.
export function encode(left, right, format, mp3wasm) {
  if (format.kind === 'mp3') return { bytes: encodeMp3(mp3wasm, left, right, format.bits), mime: 'audio/mpeg', ext: 'mp3' };
  if (format.kind === 'wav' && format.bits === 32) return { bytes: wavFloat32(left, right), mime: 'audio/wav', ext: 'wav' };
  const l = quantise(left, format.bits), r = quantise(right, format.bits);
  if (format.kind === 'flac') return { bytes: flacEncode(l, r, format.bits), mime: 'audio/flac', ext: 'flac' };
  return { bytes: wavPcm(l, r, format.bits), mime: 'audio/wav', ext: 'wav' };
}
