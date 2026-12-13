// Track effects and returns, from the song's settings (core/lite.js) to the engine's exports.
// Shared by the AudioWorklet (what you hear) and the export worker (what you render).

// The registered instruments (core/devices/: Analog, Electric, Tension, ...), by their keys.
import { INSTRUMENTS } from '../../../core/devices/index.js';

// Return r is track RETURN_LANE + r in every engine export (core/lite.js RETURN_LANE).
export const RETURN_LANE = 0x1000;

// t: { sends, sendsPre, eq, comp, saturator, gate, utility, autoFilter, chorus, phaser, reverb,
// delay, multiband, chain, output, sidechain } as tracksOf gives them, or a return's (returnsOf,
// on lane RETURN_LANE + r), or `effects` for the last six as effectsOf makes them; any part left
// out is left as it is.
export function applyTrackFx(w, lane, t) {
  const fx = t.effects || effectsOf(t);
  for (const [key, v] of Object.entries(fx)) {
    if (DEVICE_CODE[key] == null || !w.rl_track_effect) continue;
    new Float32Array(w.memory.buffer, w.rl_effect_ptr(), v.length).set(v);
    w.rl_track_effect(lane, DEVICE_CODE[key]);
  }
  // A return sends only to the returns after it.
  const first = lane >= RETURN_LANE ? lane - RETURN_LANE + 1 : 0;
  if (t.sends) t.sends.forEach((amount, i) => { if (i >= first) w.rl_track_send(lane, i, amount); });
  if (t.sendsPre) t.sendsPre.forEach((pre, i) => { if (i >= first) w.rl_send_pre(lane, i, pre ? 1 : 0); });
  const e = t.eq;
  if (e) w.rl_track_eq(lane, e.on ? 1 : 0, e.cut, e.lowFreq, e.low, e.midFreq, e.mid, e.midQ, e.highFreq, e.high);
  const c = t.comp;
  if (c) w.rl_track_comp(lane, c.on ? 1 : 0, c.threshold, c.ratio, c.attack, c.release, c.knee, c.makeup);
  const s = t.saturator;
  if (s) w.rl_track_saturator(lane, s.on ? 1 : 0, CURVE[s.curve] ?? 0, s.drive, s.tone, s.mix, s.output, s.oversample ?? 1);
  const g = t.gate;
  if (g) w.rl_track_gate(lane, g.on ? 1 : 0, g.threshold, g.return, g.range, g.attack, g.hold, g.release);
  const u = t.utility;
  if (u) w.rl_track_utility(lane, u.on ? 1 : 0, u.gain, u.width, u.bassMono, (u.mono ? 1 : 0) | (u.invertLeft ? 2 : 0) | (u.invertRight ? 4 : 0) | (u.dc ? 8 : 0));
  if (t.output !== undefined) w.rl_track_output(lane, t.output ?? -1);
  if (t.sidechain) {
    w.rl_sidechain(lane, DEVICE_CODE.comp, t.sidechain.comp ?? -1, t.sidechain.compPre ? 1 : 0);
    w.rl_sidechain(lane, DEVICE_CODE.gate, t.sidechain.gate ?? -1, t.sidechain.gatePre ? 1 : 0);
  }
  if (t.route) applyRoute(w, lane, t.route);
  // MIDI effects (core/lite.js midiFxFloats), before the instrument.
  const midifx = t.midifx || t.effects?.midifx;
  if (midifx && w.rl_track_midifx) {
    new Float32Array(w.memory.buffer, w.rl_midifx_ptr(), midifx.length).set(midifx);
    w.rl_track_midifx(lane);
  }
  if (t.chain) {
    const codes = t.chain.map((k) => DEVICE_CODE[k]).filter((x) => x != null);
    const [lo, hi] = packChain(codes);
    w.rl_track_chain(lane, lo, hi, codes.length);
  }
}

// A track's routes (core/lite.js routeOf, or the `route` message): Audio From (lane, tap), MIDI
// From and To, its crossfader side, and the sources of each of its sidechains (`keys`, at
// `keyTaps`; its compressors and gates name theirs in their numbers). Only the parts given change.
export function applyRoute(w, lane, r) {
  if (!w.rl_audio_from) return;
  if (r.from !== undefined) w.rl_audio_from(lane, r.from ?? -1, r.tap ?? 2);
  if (r.midiFrom !== undefined) w.rl_midi_from(lane, r.midiFrom ?? -1);
  if (r.midiTo !== undefined) w.rl_midi_to(lane, r.midiTo ?? -1);
  if (r.side !== undefined) w.rl_crossfade(lane, r.side || 0);
  if (Array.isArray(r.keys)) {
    r.keys.forEach((from, k) => from.forEach((s, i) => w.rl_sidechain_source(lane, k, i, s ?? -1, r.keyTaps?.[k] ?? 2)));
  }
}

const CURVE = { warm: 0, soft: 1, hard: 2, tape: 3, fold: 4 };
// The engine's device codes (ripple_engine::devices::Device::ALL; the page keeps names).
const DEVICE_CODE = { plugins: 0, eq: 1, comp: 2, saturator: 3, gate: 4, utility: 5, reverb: 6, delay: 7, autoFilter: 8, chorus: 9, phaser: 10, multiband: 11, glue: 12, limiter: 13, eq8: 14, redux: 15 };
const EQ8_TYPE = { lowCut48: 0, lowCut12: 1, lowShelf: 2, bell: 3, notch: 4, highShelf: 5, highCut12: 6, highCut48: 7 };

const FILTER_TYPE = { lowpass: 0, highpass: 1, bandpass: 2, notch: 3 };
const LFO_SHAPE = { sine: 0, triangle: 1, sawUp: 2, sawDown: 3, square: 4, random: 5 };
const b = (v) => (v ? 1 : 0);
const PHASER_MODE = ['phaser', 'flanger', 'doubler'];
// A device's settings (core/lite.js autoFilterOf and the rest) as the numbers the engine reads,
// in ripple_engine::effects::Effect::from_floats's order.
export function effectFloats(key, x) {
  switch (key) {
    case 'autoFilter': return [b(x.on), FILTER_TYPE[x.type] ?? 0, x.cutoff, x.resonance, x.drive, x.lfoAmount, LFO_SHAPE[x.lfoShape] ?? 0, b(x.lfoSync), x.lfoRate, x.lfoBeats, x.lfoStereo, x.envAmount, x.envAttack, x.envRelease, x.mix];
    case 'chorus': return [b(x.on), b(x.ensemble), x.rate, x.depth, x.feedback, x.mix, b(x.vibrato)];
    case 'phaser': return [b(x.on), x.poles, x.freq, x.rate, b(x.sync), x.beats, x.depth, x.feedback, x.mix, Math.max(0, PHASER_MODE.indexOf(x.mode)), x.time ?? 2.5];
    case 'reverb': return [b(x.on), x.size, x.damp, x.width, x.predelay, x.mix];
    case 'delay': return [b(x.on), b(x.sync), x.beats, x.time, x.feedback, b(x.pingPong), x.tone, x.mix];
    case 'multiband': return [b(x.on), x.lowFreq, x.highFreq, x.amount, x.output,
      ...['low', 'mid', 'high'].flatMap((k) => [x[`${k}Above`], x[`${k}Ratio`], x[`${k}Below`], x[`${k}Up`], x[`${k}Attack`], x[`${k}Release`], x[`${k}Gain`]])];
    case 'glue': return [b(x.on), x.threshold, x.ratio, x.attack, x.release, x.makeup, x.range, b(x.clip), x.mix];
    case 'limiter': return [b(x.on), x.gain, x.ceiling, x.release];
    case 'eq8': return [b(x.on), x.output, ...x.bands.flatMap((q) => [b(q.on), EQ8_TYPE[q.type] ?? 3, q.freq, q.gain, q.q])];
    case 'redux': return [b(x.on), x.bits, x.rate, x.mix];
    default: return null;
  }
}
const EFFECT_KEYS = ['autoFilter', 'chorus', 'phaser', 'reverb', 'delay', 'multiband', 'glue', 'limiter', 'eq8', 'redux'];
// A track's Auto Filter, Chorus, Phaser, Reverb, Delay and Multiband as numbers, by key (those
// it has settings for).
export function effectsOf(t) {
  const out = {};
  for (const k of EFFECT_KEYS) if (t[k]) out[k] = effectFloats(k, t[k]);
  return out;
}
// Up to sixteen codes, four bits each from the lowest: the first twelve, then the rest (each
// part exact in a float).
const pack = (codes) => codes.reduce((p, c, i) => p + c * 16 ** i, 0);
export const packChain = (codes) => [pack(codes.slice(0, 12)), pack(codes.slice(12, 16))];

// list: returnsOf(room): each return as the track it is (gain, pan, mute, solo, sends, devices).
export function applyReturns(w, list) {
  list.forEach((r, i) => {
    const lane = RETURN_LANE + i;
    w.rl_track_gain(lane, r.gain);
    w.rl_track_pan(lane, r.pan);
    w.rl_track_mute(lane, r.mute ? 1 : 0);
    w.rl_track_solo(lane, r.solo ? 1 : 0);
    // Track Delay (M30), in frames as a track's.
    // (core/lite.js trackDelayFrames: this module is the worklet's too, which doesn't load lite.js.)
    if (r.trackDelay) w.rl_track_delay?.(lane, Math.round(r.trackDelay * 48));
    applyTrackFx(w, lane, r);
  });
}

// True if any track sends anything to a return: the export then keeps the effects' tail.
export const usesReturns = (tracks, returns) => tracks.some((t) => !t.mute && t.sends?.some((s, i) => s > 0 && returns[i] && !returns[i].mute));

const WAVE = { sine: 0, triangle: 1, saw: 2, square: 3 };

// A track's instrument: synthOf(...) settings, or null for an audio track; `kind` picks which
// instrument plays its notes ('synth', 'sampler', 'drums', ..., or a registered one's key).
const KIND = { synth: 0, sampler: 1, drums: 2, wavetable: 3, drift: 4, fm: 5 };
// An instrument's engine code (ripple_engine::kinds: rl_instrument_kind, rl_synth3 and
// rl_instrument_sample take them), or undefined.
export const instrumentCode = (kind) => KIND[kind] ?? INSTRUMENTS[kind]?.code;
export function applyInstrument(w, lane, x, kind = 'synth') {
  if (!x) return w.rl_instrument_off(lane);
  const p = new Float32Array(w.memory.buffer, w.rl_synth_ptr(), 20);
  p.set([
    WAVE[x.osc1] ?? 2, WAVE[x.osc2] ?? 2, x.semis, x.cents, x.mix, x.sub, x.cutoff, x.resonance, x.filterEnv, x.velocityFilter,
    x.amp.attack, x.amp.decay, x.amp.sustain, x.amp.release, x.filter.attack, x.filter.decay, x.filter.sustain, x.filter.release, x.gain, 0,
  ]);
  const r = w.rl_instrument(lane);
  w.rl_instrument_kind(lane, instrumentCode(kind) ?? 0);
  return r;
}

// The Wavetable synth's settings (core/lite.js wavetableOf) as the numbers the engine reads,
// in ripple_engine::wavetable::WavetableSettings::from_floats's order.
const WT_FILTER = { off: 0, lowpass: 1, highpass: 2, bandpass: 3, notch: 4, ladder: 5 };
const WT_LFO = { sine: 0, triangle: 1, saw: 2, square: 3, random: 4 };
const MOD_SOURCE = ['none', 'env2', 'env3', 'lfo1', 'lfo2', 'velocity', 'key', 'modwheel', 'pressure', 'random'];
const MOD_DEST = ['none', 'posA', 'posB', 'pitchA', 'pitchB', 'pitch', 'cutoff1', 'cutoff2', 'res1', 'res2', 'levelA', 'levelB', 'volume', 'pan'];
export const WAVETABLE_FLOATS = 75;
export function wavetableFloats(x) {
  const out = [];
  for (const o of x.osc) out.push(o.on ? 1 : 0, o.position, o.semis, o.cents, o.level, o.pan, o.unison, o.detune, o.spread);
  out.push(x.sub, x.noise);
  for (const f of x.filter) out.push(WT_FILTER[f.type] ?? 0, f.cutoff, f.resonance, f.env, f.key, f.drive);
  out.push(x.parallel ? 1 : 0);
  for (const e of x.env) out.push(e.attack, e.decay, e.sustain, e.release);
  for (const l of x.lfo) out.push(WT_LFO[l.shape] ?? 0, l.rate);
  for (const m of x.mods) out.push(Math.max(0, MOD_SOURCE.indexOf(m.source)), Math.max(0, MOD_DEST.indexOf(m.dest)), m.amount);
  out.push(x.velocity, x.gain);
  return out;
}
// Each oscillator's table as the engine takes it: { builtin: index } or { sample: id } (a user
// table, `ids[i]` the engine's sample of its cycles), or {} for none (silent).
const BUILTIN = ['basic', 'pwm', 'formant', 'harmonics', 'sync', 'fold'];
export function wavetableTables(x, ids = []) {
  return x.osc.map((o, i) => (o.table === 'user' ? (ids[i] != null ? { sample: ids[i] } : {}) : { builtin: Math.max(0, BUILTIN.indexOf(o.table)) }));
}
// A track's Wavetable synth: m = { floats?, tables? } as wavetableFloats and wavetableTables
// give them; what's left out stays as it is.
export function applyWavetable(w, lane, m) {
  if (m.floats) {
    new Float32Array(w.memory.buffer, w.rl_wavetable_ptr(), WAVETABLE_FLOATS).set(m.floats);
    w.rl_wavetable(lane);
  }
  (m.tables || []).forEach((t, osc) => {
    if (t.builtin != null) w.rl_wavetable_builtin(lane, osc, t.builtin);
    else if (t.sample != null) w.rl_wavetable_sample(lane, osc, t.sample);
  });
}

// ---- Round two instruments: Drift and FM ----

const adsr = (a) => [a.attack, a.decay, a.sustain, a.release];

const D_WAVES = ['sine', 'triangle', 'shark', 'saw', 'pulse', 'saturated'];
const D_WAVES2 = ['sine', 'triangle', 'saw', 'square'];
const D_LFO = ['sine', 'triangle', 'saw', 'square', 'random'];
const D_LFO_DEST = ['pitch', 'cutoff', 'shape', 'amp'];
const D_SRC = ['env2', 'lfo', 'velocity', 'modwheel', 'pressure'];
const D_DEST = ['pitch', 'cutoff', 'shape', 'osc2', 'amp'];
const D_MODE = ['poly', 'mono', 'stereo'];
const at = (list, v) => Math.max(0, list.indexOf(v));
// The Drift synth (core/lite.js driftOf) in DriftSettings::from_floats's order.
export function driftFloats(x) {
  return [at(D_WAVES, x.osc1), x.shape, x.oct1, at(D_WAVES2, x.osc2), x.oct2, x.detune, x.level1, x.level2, x.noise, x.cutoff, x.resonance,
    b(x.ladder), x.hp, x.key, x.envAmount, x.drift, ...adsr(x.amp), ...adsr(x.env2), x.lfoRate, at(D_LFO, x.lfoShape), x.lfoAmount,
    at(D_LFO_DEST, x.lfoDest), at(D_SRC, x.modSource), at(D_DEST, x.modDest), x.modAmount, x.velocity, at(D_MODE, x.mode), x.glide, x.spread, x.gain];
}
const FM_FILTER = ['off', 'lowpass', 'highpass', 'bandpass'];
// The FM synth (core/lite.js fmOf) in FmSettings::from_floats's order.
export function fmFloats(x) {
  return [x.algorithm, ...x.ops.flatMap((o) => [o.ratio, o.fine, b(o.fixed), o.freq, o.level, ...adsr(o.amp), o.velocity]),
    x.feedback, at(FM_FILTER, x.filter), x.cutoff, x.resonance, x.filterEnv, ...adsr(x.filterAmp), x.lfoRate, x.vibrato, x.glide, x.gain];
}
// A track's Drift ('drift') or FM ('fm') synth from its numbers (driftFloats, fmFloats).
export function applySynth2(w, lane, kind, floats) {
  if (!w.rl_synth2_ptr) return -1;
  new Float32Array(w.memory.buffer, w.rl_synth2_ptr(), floats.length).set(floats);
  return kind === 'fm' ? w.rl_fm(lane) : w.rl_drift(lane);
}

// Round four (core/sound4.js): kind 1 the Sampler's Simpler mode and slices (simplerFloats), or
// a registered instrument's code with its numbers (core/devices/registry.js instrumentFloats).
// A registered instrument's sample (the Granulator's): the engine's sample id, or -1 for none.
export function applyInstrumentSample(w, lane, code, sample) {
  if (!w.rl_instrument_sample) return -1;
  return w.rl_instrument_sample(lane, code, sample ?? -1);
}

export function applySynth3(w, lane, kind, floats) {
  if (!w.rl_synth3_ptr) return -1;
  const at = w.rl_synth3_ptr(); // first: it may grow the memory
  new Float32Array(w.memory.buffer, at, floats.length).set(floats);
  return w.rl_synth3(lane, kind);
}

const FILTER = { off: 0, lowpass: 1, highpass: 2 };

// A track's Sampler: m = { settings?: samplerOf(...), sample?: the engine's sample id, or -1
// for none }; what's left out stays as it is.
export function applySampler(w, lane, m) {
  const x = m.settings;
  if (x) {
    new Float32Array(w.memory.buffer, w.rl_sampler_ptr(), 25).set([
      x.root, x.transpose, x.fine, x.start, x.end, x.loop ? 1 : 0, x.loopStart, x.loopEnd, x.oneShot ? 1 : 0,
      ...adsr(x.amp), x.velocity, FILTER[x.filter] ?? 0, x.cutoff, x.resonance, x.filterEnv, ...adsr(x.filterAmp), x.gain, x.pan,
      x.loopXfade ?? 0,
    ]);
    w.rl_sampler(lane);
  }
  if (m.sample !== undefined) w.rl_sampler_sample(lane, m.sample ?? -1);
}

// One Sampler zone (0..31): m = { settings?: zoneOf(...), sample? } as applySampler. A zone
// with no sample is silent (and while no zone has one the Sampler plays its own sample).
export function applyZone(w, lane, zone, m) {
  const x = m.settings;
  if (x) {
    new Float32Array(w.memory.buffer, w.rl_sampler_zone_ptr(), 9).set([
      x.lo, x.hi, x.vlo, x.vhi, x.root, x.start, x.end, x.tune, x.gain,
    ]);
    w.rl_sampler_zone(lane, zone);
  }
  if (m.sample !== undefined) w.rl_sampler_zone_sample(lane, zone, m.sample ?? -1);
}

// One Drum Rack pad (0..15): m = { settings?: padOf(...), sample? } as applySampler.
export function applyPad(w, lane, pad, m) {
  const x = m.settings;
  if (x) {
    new Float32Array(w.memory.buffer, w.rl_pad_ptr(), 12).set([
      x.gain, x.pan, x.tune, ...adsr(x.amp), x.oneShot ? 1 : 0, x.choke, x.velocity, x.start, x.end,
    ]);
    w.rl_pad(lane, pad);
  }
  if (m.sample !== undefined) w.rl_pad_sample(lane, pad, m.sample ?? -1);
}

// A MIDI clip. notes: [[start, len, pitch, velocity 0..1], ...], frames from the clip's start;
// controls: its controller lanes' steps, [[frame, kind (0 CC, 1 bend, 2 pressure), number,
// value 0..1 (a bend's -1..1)], ...].
export function addMidiClip(w, lane, id, start, len, notes, controls = []) {
  writeNotes(w, notes, controls);
  return w.rl_midi_clip_add(lane, id, start, len);
}

// Writes the notes and controller steps the next clip takes. Each view is made after the call
// that sizes its room (that call may grow the memory, which detaches older views).
function writeNotes(w, notes, controls) {
  const at = w.rl_notes_ptr(notes.length); // first: it may grow the memory
  const buf = new Float64Array(w.memory.buffer, at, notes.length * 4);
  notes.forEach((n, i) => buf.set(n, i * 4));
  if (!controls?.length) return;
  const cat = w.rl_controls_ptr(controls.length);
  const cbuf = new Float64Array(w.memory.buffer, cat, controls.length * 4);
  controls.forEach((c, i) => cbuf.set(c, i * 4));
}

// Session view: a clip launched on a loop (engine.js launch), or a stop (no clip).
export function launchClip(w, lane, clip, at) {
  if (!clip) return w.rl_launch_stop(lane, at);
  const a = clip.audio;
  const origin = clip.origin ?? -1; // legato: the loop counts from this earlier frame
  if (a) return w.rl_launch_audio(lane, a.sample, a.offset || 0, a.len, a.gain ?? 1, a.fadeIn || 0, a.fadeOut || 0, clip.len, at, origin);
  writeNotes(w, clip.midi?.notes || [], clip.midi?.controls);
  return w.rl_launch_midi(lane, clip.midi?.len ?? clip.len, clip.len, at, origin);
}

// Session view: slot `scene` (a row) of a track's table in the engine (engine.js slot): the
// clip as launchClip takes it, or none to empty it, with its settings: { on, linked, times,
// time, a, b (numbers: FOLLOW_CODES), chanceA, chanceB, jumpA, jumpB (rows or null), legato,
// beats }.
export function setSlot(w, lane, scene, clip, info = {}) {
  if (!clip) return w.rl_slot_clear(lane, scene);
  const f = info || {};
  w.rl_slot_info(f.on ? 1 : 0, f.linked ? 1 : 0, f.times || 1, f.time || 0, f.a || 0, f.b || 0, f.chanceA ?? 0, f.chanceB ?? 0, f.jumpA ?? -1, f.jumpB ?? -1, f.legato ? 1 : 0, f.beats || 0);
  slotEnv(w, clip.env);
  const a = clip.audio;
  if (a) return w.rl_slot_audio(lane, scene, a.sample, a.offset || 0, a.len, a.gain ?? 1, a.fadeIn || 0, a.fadeOut || 0, clip.len);
  // A return's envelope clip: only its envelopes, looping on its length.
  if (!clip.midi) return w.rl_slot_envelope(lane, scene, clip.len);
  writeNotes(w, clip.midi?.notes || [], clip.midi?.controls);
  return w.rl_slot_midi(lane, scene, clip.midi?.len ?? clip.len, clip.len);
}

// A slot's clip envelopes (song.js slotEnvelopes: { loop, params: [[param, points]] }) for the
// next rl_slot_audio or rl_slot_midi: param an automation number, or 'clipGain' / 'clipPan'.
export const SLOT_CLIP_CODES = { clipGain: 0xfffe, clipPan: 0xfffd };
export function slotEnv(w, env) {
  for (const [param, points] of env?.params || []) {
    const buf = ((at) => new Float64Array(w.memory.buffer, at, points.length * 3))(w.rl_auto_points_ptr(points.length)) /* the pointer first: it may grow the memory */;
    points.forEach((p, i) => buf.set([p[0], p[1], p[2] || 0], i * 3));
    w.rl_slot_env(SLOT_CLIP_CODES[param] ?? param, env.loop || 0);
  }
}

// The song's tempo all at once (engine.js timing): the grid and the map, kept on the beat
// (`keep`), now or at frame `at`.
export function retime(w, m) {
  const p = m.points?.length || 0, n = p ? m.meters?.length || 0 : 0;
  const ptr = w.rl_tempo_map_ptr(p, n); // may grow the memory: take the buffer after
  const v = new Float64Array(w.memory.buffer, ptr, p * 3 + n * 3);
  for (let i = 0; i < p; i++) v.set([m.points[i][0], m.points[i][1], m.points[i][2] ? 1 : 0], i * 3);
  for (let i = 0; i < n; i++) v.set([m.meters[i][0], m.meters[i][1], m.meters[i][2] ?? 4], p * 3 + i * 3);
  return w.rl_retime(m.bpm, m.beats, m.unit || 4, m.offset || 0, p, n, m.keep ? 1 : 0, m.at ?? -1);
}

// How many numbers a track's session takes in the status (rl_session_ptr).
export const SESSION_FIELDS = 9;

// A track's session from its numbers (rl_session_ptr's, or the desktop app's): { active,
// launches, playing: { scene (row, or null), base, start, loopStart, loopLen } | null, next:
// { scene, stop, at, auto, follow } | null }.
export function sessionView(v, i = 0) {
  const f = v[i];
  const row = (x) => (x < 0 ? null : x);
  return {
    active: !!(f & 1),
    launches: v[i + 1],
    playing: f & 2 ? { scene: row(v[i + 2]), base: v[i + 3], start: v[i + 4], loopStart: v[i + 5], loopLen: v[i + 6] } : null,
    next: f & 4 ? { scene: row(v[i + 7]), stop: !!(f & 8), at: v[i + 8], auto: !!(f & 16), follow: !!(f & 32) } : null,
  };
}

// A track's automation. param: 0 the fader, 1 pan, 2.. the sends; points: [[frame, value, curve?], ...],
// none to take it off.
// The next clip's shape (rl_clip_add or rl_launch_audio takes it): equal-power fades in and
// out (a crossfade), and its gain and pan envelopes ([[frame from its start, value]]).
export function clipShape(w, c) {
  if (c.powerIn || c.powerOut) w.rl_clip_fades(c.powerIn ? 1 : 0, c.powerOut ? 1 : 0);
  [c.gainEnv, c.panEnv].forEach((pts, kind) => {
    if (!pts?.length) return;
    const buf = ((at) => new Float64Array(w.memory.buffer, at, pts.length * 2))(w.rl_points_ptr(pts.length)) /* the pointer first: it may grow the memory */;
    pts.forEach((p, i) => buf.set(p, i * 2));
    w.rl_clip_env(kind);
  });
}

// A warped clip's warp, for the rl_clip_add that follows (engine.js addClip's `warp`): mode
// 0..3 (Beats, Tones, Complex, Re-Pitch; Tones and Re-Pitch are warped in the engine as they
// play, from `points` [[beat from beat0, frame of the recording]], song beats from..to), 4 a
// render, 5 a new render swapping in for the clip's last one on the next bar line.
export function clipWarp(w, c) {
  const k = c.warp;
  if (!k) return;
  // Beats and Complex: the recording's hits, and how it sounds (song.js warpOf).
  if (k.marks?.length) {
    const mb = new Float64Array(w.memory.buffer, w.rl_points_ptr(k.marks.length), k.marks.length * 2);
    k.marks.forEach((m, i) => { mb[i * 2] = m; });
    w.rl_clip_warp_marks();
  }
  if (k.envelope != null || k.transpose || k.formants != null) w.rl_clip_warp_sound(k.envelope ?? 1, k.transpose || 0, k.formants ?? 1);
  const pts = k.points || [];
  const buf = ((at) => new Float64Array(w.memory.buffer, at, pts.length * 2))(w.rl_points_ptr(pts.length)) /* the pointer first: it may grow the memory */;
  pts.forEach((p, i) => buf.set(p, i * 2));
  w.rl_clip_warp(k.mode, k.beat0 || 0, k.from || 0, k.to || 0);
}

// Taps these tracks (return r as RETURN_LANE + r) after their faders: stems in one pass, read
// after each rl_process at rl_tap_ptr(i, channel). None takes them off.
export function setTaps(w, lanes) {
  const buf = new Float64Array(w.memory.buffer, w.rl_points_ptr(lanes.length), lanes.length * 2);
  lanes.forEach((l, i) => buf.set([l, 0], i * 2));
  return w.rl_taps();
}

export function setAutomation(w, lane, param, points) {
  // Three f64 a point: frame, value, the curve of the segment to the next (0 straight).
  const buf = ((at) => new Float64Array(w.memory.buffer, at, points.length * 3))(w.rl_auto_points_ptr(points.length)) /* the pointer first: it may grow the memory */;
  points.forEach((p, i) => buf.set([p[0], p[1], p[2] || 0], i * 3));
  return w.rl_automation(lane, param);
}

// The master chain (masterOf(room)): EQ and glue compressor by the MASTER track number, then the
// limiter. The fader is separate (rl_master_gain).
export const MASTER = 0xffff; // core/lite.js MASTER_LANE (the worklet does not load core/)
export function applyMaster(w, m) {
  const e = m.eq, c = m.comp, l = m.limiter;
  if (e) w.rl_track_eq(MASTER, e.on ? 1 : 0, e.cut, e.lowFreq, e.low, e.midFreq, e.mid, e.midQ, e.highFreq, e.high);
  if (c) w.rl_track_comp(MASTER, c.on ? 1 : 0, c.threshold, c.ratio, c.attack, c.release, c.knee, c.makeup);
  if (l) w.rl_limiter(l.on ? 1 : 0, l.gain, l.ceiling, l.release);
}

// The tempo map (engine.js tempoMap): points [[beat, bpm, ramp]], meters [[bar, beats, unit]]; none
// takes it off.
export function setTempoMap(w, points, meters, offset) {
  const p = points?.length || 0, m = p ? meters?.length || 0 : 0;
  const ptr = w.rl_tempo_map_ptr(p, m); // may grow the memory: take the buffer after
  const v = new Float64Array(w.memory.buffer, ptr, p * 3 + m * 3);
  for (let i = 0; i < p; i++) v.set([points[i][0], points[i][1], points[i][2] ? 1 : 0], i * 3);
  for (let i = 0; i < m; i++) v.set([meters[i][0], meters[i][1], meters[i][2] ?? 4], p * 3 + i * 3);
  return w.rl_tempo_map(p, m, offset || 0);
}

// ---- Free device chains (core/lite.js devicesMessage) ----

// What each engine (by its exports) last got for each owner's chain, so a message only sends
// what changed: a device whose kind changed (or new) is made again; one whose settings changed
// gets them; slots no longer used are emptied; racks' layouts and the order when they changed.
const deviceState = new WeakMap();
const DEVICE_STAGE = 776; // ripple-wasm devices.rs STAGE
function stage(w, list) {
  new Float32Array(w.memory.buffer, w.rl_device_ptr(), DEVICE_STAGE).set(list.slice(0, DEVICE_STAGE));
}
// m: { units: [{ slot, code, on, floats }], order: [entries], racks: [{ slot, chains: [[entries]],
// maps: [[macro, slot, index, min, max, log, curve, sCurve]]] }; lane: a track, RETURN_LANE + r, or MASTER.
export function applyDevices(w, lane, m) {
  if (!w.rl_device) return;
  let all = deviceState.get(w);
  if (!all) deviceState.set(w, (all = new Map()));
  let st = all.get(lane);
  if (!st) all.set(lane, (st = { units: new Map(), racks: new Map(), chains: new Map(), order: null }));
  const seen = new Set();
  for (const u of m.units || []) {
    seen.add(u.slot);
    const prev = st.units.get(u.slot), key = JSON.stringify([u.on, u.floats]);
    if (!prev || prev.code !== u.code) {
      stage(w, u.floats);
      w.rl_device(lane, u.slot, u.code, u.on ? 1 : 0);
      st.racks.delete(u.slot);
      st.chains.delete(u.slot);
    } else if (prev.key !== key) {
      stage(w, u.floats);
      w.rl_device_params(lane, u.slot, u.on ? 1 : 0);
    }
    st.units.set(u.slot, { code: u.code, key });
  }
  for (const r of m.racks || []) {
    const key = JSON.stringify([r.chains, r.maps]);
    if (st.racks.get(r.slot) === key) continue;
    stage(w, [...r.chains.flatMap((c) => [c.length, ...c]), ...r.maps.flat()]);
    w.rl_rack_layout(lane, r.slot, r.chains.length, r.maps.length);
    st.racks.set(r.slot, key);
  }
  // Instrument, Drum and MIDI Effect Racks' chains (ripple_engine::racks::ChainLayout::from_floats).
  for (const c of m.chains || []) {
    if (!w.rl_chain_layout) break;
    const key = JSON.stringify([c.chains, c.returns, c.floats]);
    if (st.chains.get(c.slot) === key) continue;
    const at = w.rl_chain_ptr(); // first: making the staging room may grow the memory
    new Float32Array(w.memory.buffer, at, c.floats.length).set(c.floats);
    w.rl_chain_layout(lane, c.slot, c.chains, c.returns);
    st.chains.set(c.slot, key);
  }
  const order = JSON.stringify(m.order || []);
  if (st.order !== order) {
    stage(w, m.order || []);
    w.rl_device_order(lane, (m.order || []).length);
    st.order = order;
  }
  for (const slot of [...st.units.keys()]) {
    if (seen.has(slot)) continue;
    w.rl_device_clear(lane, slot);
    st.units.delete(slot);
    st.racks.delete(slot);
    st.chains.delete(slot);
  }
}

// The tracks renumbered (ripple_engine::Command::Relane, M25 referee): lane `i` (i < to.length)
// becomes lane to[i], with everything it holds. What each chain last got moves with it.
export function relane(w, to) {
  if (!w.rl_relane) return 1;
  new Uint32Array(w.memory.buffer, w.rl_relane_ptr(to.length), to.length).set(to);
  const done = w.rl_relane(to.length);
  const all = deviceState.get(w);
  if (done === 0 && all) {
    const moved = [];
    for (const [lane, st] of all) if (lane < to.length) { moved.push([to[lane], st]); all.delete(lane); }
    for (const [lane, st] of moved) all.set(lane, st);
  }
  return done;
}
