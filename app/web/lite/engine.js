// The page's handle on Ripple's engine, which runs on the browser's audio thread
// (engine-worklet.js + ripple_wasm.wasm). Everything here is asynchronous messages; the engine
// never waits for the page.

import { createWarper } from './warp.js';
import { sessionView, SESSION_FIELDS, wavetableFloats, wavetableTables, driftFloats, fmFloats } from './mixwasm.js';
import { simplerFloats } from '../../../core/sound4.js';
import { INSTRUMENTS, instrumentFloats } from '../../../core/devices/index.js';
import { DeviceSlots, devicesMessage, unitParam, kindOfId, masterDevices, MASTER_LANE, MASTER_TRACK, SIDECHAINS, KEY_SOURCES, CHAIN_LANE, CHAINS_PER_TRACK, sendsOnly, trackDelayFrames } from '../../../core/lite.js';
import { WASM_ENV } from './wasmenv.js';
import { CPU_ROW } from './cpumeter.js';
import { threadsOption, spawner } from './threads.js';
import { installPd, patchTexts, patchSource } from './pd-web.js';

// The master, in the device and automation messages and as an Audio From
// (ripple_engine::MASTER_TRACK): the song's MASTER_LANE.
export { MASTER_TRACK };
export const RATE = 48000;
// The analyser: frames it looks at, and bands it gives (as engine/…/master.rs SCOPE and BANDS).
export const SCOPE = 4096;
export const BANDS = 96;
// Return tracks the engine has (engine RETURNS), and the meters' place in the status.
export const RETURNS = 8;
const HEAD = 12 + RETURNS;

export class EngineLink {
  constructor({ tracks = 64, clipsPerTrack = 256 } = {}) {
    this.tracks = tracks;
    this.clipsPerTrack = clipsPerTrack;
    this.ctx = null;
    this.node = null;
    this.refs = 0;
    this.seq = 0;
    this.waiting = new Map();
    this.status = { position: 0, at: 0, playing: false, peaks: new Float32Array(tracks), reductions: new Float32Array(tracks), pads: new Uint32Array(tracks), padsAt: 0, returns: new Float32Array(RETURNS), master: [0, 0], masterReductions: [0, 0], loudness: [-Infinity, -Infinity, -Infinity] };
    this.listeners = new Set();
    // What was sent, as the engine will hold it (send holds what comes before it runs).
    this.generation = 1; // the engine song.js syncs (one per page)
    this.trackSentMap = new Map();
    this.sendsSentMap = new Map();
    this.devicesMemoMap = new Map();
  }

  // Starts the engine once; every caller (and one that comes while it starts) waits for it.
  start(base = '') {
    this.starting ||= this.startNow(base);
    return this.starting;
  }
  async startNow(base) {
    // The context's rate is the standard 48 kHz, so decodeAudioData converts everything to it.
    this.ctx = new AudioContext({ sampleRate: RATE, latencyHint: 'interactive' });
    const [wasm, threads] = await Promise.all([
      fetch(`${base}ripple_wasm.wasm`).then((r) => {
        if (!r.ok) throw new Error('The engine is not built yet: run scripts/build-web.sh');
        return r.arrayBuffer();
      }),
      threadsOption(base), // the worker pool, where the page is cross-origin isolated (M23)
      this.ctx.audioWorklet.addModule(`${base}engine-worklet.js`),
    ]);
    this.threads = threads;
    this.spawn = spawner(base, threads);
    this.wasm = wasm; // kept for offline renders (exports)
    this.base = base; // where ripple_pd.wasm is, when a song needs it (sendPatches)
    this.node = new AudioWorkletNode(this.ctx, 'ripple-engine', {
      numberOfInputs: 1,
      outputChannelCount: [2],
      processorOptions: { wasm, threads, maxBlock: 1024, tracks: this.tracks, clipsPerTrack: this.clipsPerTrack },
    });
    this.node.connect(this.ctx.destination);
    this.node.port.onmessage = (e) => this.receive(e.data);
    this.sendHeld();
  }
  // What the page sent before the engine ran (the startup song, Alt+N, edits before the first
  // Space) goes to it now, in order, so what this side remembers sending is what it holds (M25
  // referee bug 1: an instrument chosen before the first Space never reached it). Pd's patches
  // first, ahead of the devices that play them.
  sendHeld() {
    const held = this.held || [];
    this.held = null;
    if (this.pdWaiting) { const texts = [...this.pdWaiting]; this.pdWaiting = null; this.sendPatches(texts); }
    for (const [m, transfer] of held) this.send(m, transfer);
  }

  receive(m) {
    if (this.spawn?.(m)) return;
    if (m.type === 'threads') {
      console.warn('Ripple: the engine stays on one thread:', m.error);
      this.threads = null;
    } else if (m.type === 'takes') {
      this.waiting.get(`t${m.ref}`)?.(m);
      this.waiting.delete(`t${m.ref}`);
    } else if (m.type === 'scope') {
      this.scopeBuf = m.buf;
      this.scopeWait?.(m.buf);
      this.scopeWait = null;
    } else if (m.type === 'cvboard') {
      this.cvWait?.(m.buf);
      this.cvWait = null;
    } else if (m.type === 'probe') {
      this.probeWait?.(m.buf);
      this.probeWait = null;
    } else if (m.type === 'sample') {
      this.waiting.get(m.ref)?.(m.id);
      this.waiting.delete(m.ref);
    } else if (m.type === 'pdready' || m.type === 'pdconsole') {
      this.pdReceive(m);
    } else if (m.type === 'status') {
      const st = readStatus(m.s);
      this.send({ type: 'status-back', s: m.s }, [m.s.buffer]);
      // A status sent before the engine saw our last seek still has the old position: skip it.
      if (st.seq !== this.seq) return;
      this.status.position = st.position;
      this.status.at = this.now();
      this.status.peaks = st.peaks;
      this.status.master = st.master;
      this.status.reductions = st.reductions;
      this.status.pads = keepPads(this.status, st.pads);
      this.status.returns = st.returns;
      this.status.masterReductions = st.masterReductions;
      this.status.loudness = st.loudness; // unmeasured: -Infinity
      this.status.counting = st.counting;
      this.status.session = st.session;
      this.status.returnSession = st.returnSession; // each return's envelope clips
      this.status.retimed = st.retimed; // scene tempos that landed on their frames
      this.status.cpu = st.cpu; // cpumeter.js
      for (const fn of this.listeners) fn(this.status);
    }
  }

  // The clock the playhead is smoothed with, in seconds: the audio clock.
  now() { return this.ctx?.currentTime || 0; }

  // Messages go together, as soon as the page's task (and the awaits a sync makes between its
  // tracks) is done, as one (a sync of a big song sends thousands; each postMessage costs more
  // than the message). Order is kept: one that carries buffers goes after those waiting.
  // Before the engine runs (start), messages are held for it: the song the app opens with is
  // synced long before a first Space or click makes the audio context.
  send(m, transfer) {
    if (!this.node) { (this.held ||= []).push([m, transfer]); return; }
    if (transfer?.length && !this.pdHold) {
      this.flush();
      this.node.port.postMessage(m, transfer);
      return;
    }
    (this.outbox ||= []).push(m);
    if (this.outbox.length === 1) {
      // A task of its own (a message to ourselves), not a microtask: it comes after the
      // microtasks a sync awaits through, without setTimeout's wait.
      if (!this.flusher) { this.flusher = new MessageChannel(); this.flusher.port1.onmessage = () => this.flush(); }
      this.flusher.port2.postMessage(0);
    }
  }
  flush() {
    const q = this.outbox;
    if (!q?.length || this.pdHold) return; // held while Pd loads (sendPatches)
    this.outbox = [];
    if (q.length === 1) { this.node?.port.postMessage(q[0]); return; }
    // Runs of plain messages as one text each (cloning thousands of small objects costs ten
    // times more); those that carry typed arrays (text would not keep them) as they are.
    const list = [];
    let run = [];
    const end = () => { if (run.length) list.push(run.length === 1 ? run[0] : { type: 'batch', json: JSON.stringify(run) }); run = []; };
    for (const m of q) {
      if (Object.values(m).some((v) => ArrayBuffer.isView(v) || (v && typeof v === 'object' && !Array.isArray(v) && Object.values(v).some((x) => ArrayBuffer.isView(x))))) { end(); list.push(m); } else run.push(m);
    }
    end();
    this.node?.port.postMessage(list.length === 1 ? list[0] : { type: 'batch', list });
  }

  // The playhead in frames, smoothed between status messages using the audio clock.
  position() {
    const s = this.status;
    if (!s.playing || !this.ctx || s.counting > 0) return s.position;
    const p = s.position + Math.max(0, this.now() - s.at) * RATE;
    const l = this.loopRange;
    if (l && s.position < l[1] && p >= l[1]) return l[0] + ((p - l[0]) % (l[1] - l[0]));
    return p;
  }

  async decode(bytes) {
    await this.start();
    return this.ctx.decodeAudioData(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength));
  }

  // An AudioBuffer holding two channels of audio at the standard rate.
  async bufferOf(left, right) {
    await this.start();
    const b = this.ctx.createBuffer(2, left.length, RATE);
    b.copyToChannel(left, 0);
    b.copyToChannel(right, 1);
    return b;
  }

  // Time-stretched audio (same pitch), `factor` times as long; and the tempo of some audio
  // (bpm, or null without a clear beat). Both run in a worker.
  async stretch(left, right, factor) { await this.start(); return this.warper().stretch(left, right, factor); }
  async detectTempo(left, right) { await this.start(); return this.warper().detect(left, right); }
  // A warped clip's audio: output frames from..to of recording `id` through a warp map
  // (points [[out, src] frames]) in a mode, with its hits (marks, frames); and the hits in a
  // recording (frames). In the worker, which keeps each recording it was given.
  async warpRender(id, left, right, opts) { await this.start(); return this.warper().render(id, left, right, opts); }
  async transients(id, left, right) { await this.start(); return this.warper().transients(id, left, right); }
  // Auto-warp markers for a long recording (warp.js autoWarpWith): [{ s, b }].
  async autoWarp(id, left, right, opts) { await this.start(); return this.warper().autoWarp(id, left, right, opts); }
  warper() { this.warp ||= createWarper(this.wasm); return this.warp; }
  // Lets the engine free a sample nothing plays any more.
  freeSample(sample) { this.send({ type: 'free', sample }); }

  // Hands decoded audio to the engine; resolves with its sample id.
  addSample(buffer) {
    const left = buffer.getChannelData(0).slice();
    const right = (buffer.numberOfChannels > 1 ? buffer.getChannelData(1) : buffer.getChannelData(0)).slice();
    const ref = ++this.refs;
    return new Promise((resolve) => {
      this.waiting.set(ref, resolve);
      // A running context copies it in a slice per block; otherwise there's no audio to spare.
      this.send({ type: 'sample', ref, left, right, now: this.ctx?.state !== 'running' }, [left.buffer, right.buffer]);
    });
  }

  // powerIn/powerOut: equal-power fades (a crossfade); gainEnv, panEnv: clip envelopes,
  // [[frame from the clip's start, value]] (gain linear, pan -1..1).
  // warp: a warped clip's warp (mixwasm.js clipWarp, song.js warpOf): { mode, beat0, from, to,
  // points, marks?, envelope?, transpose?, formants? }.
  addClip(track, clip, sample, { start, offset, len, gain = 1, fadeIn = 0, fadeOut = 0, warp = null, ...shape }) {
    const m = { type: 'clip', track, clip, sample, start, offset, len, gain, fadeIn, fadeOut, ...clipShapeOf(shape) };
    if (warp) m.warp = warp;
    this.send(m);
  }
  removeClip(track, clip) { this.send({ type: 'remove', track, clip }); }
  // notes: [[start, len (frames from the clip's start), pitch, velocity 0..1], ...]; controls:
  // the controller lanes' steps, [[frame, kind (0 CC, 1 bend, 2 pressure), number, value]].
  addMidi(track, clip, start, len, notes, controls = []) { this.send({ type: 'midi', track, clip, start, len, notes, controls }); }
  removeMidi(track, clip) { this.send({ type: 'midiremove', track, clip }); }
  moveMidi(track, clip, start) { this.send({ type: 'midimove', track, clip, start }); }
  // param: 0 the fader, 1 pan, 2.. the sends; points: [[frame, value], ...], none to stop.
  // (An envelope changed: the track's own settings are sent again at the next sync, so one let
  // go of puts the fader back where it was.)
  automation(track, param, points) { this.trackSent.delete(track); this.sendsSent.delete(track); this.send({ type: 'automation', track, param, points }); }
  // The track's synth settings (core/lite.js synthOf), or null for an audio track, and which
  // built-in instrument plays its notes ('synth', 'sampler', 'drums').
  instrument(track, synth, kind = 'synth') {
    const key = JSON.stringify([synth, kind]);
    this.instruments ||= new Map();
    if (this.instruments.get(track) === key) return;
    this.instruments.set(track, key);
    this.send({ type: 'instrument', track, synth, kind });
    // A rack chain's instrument let go of is made anew next time: what it was sent goes too.
    if (!synth && track >= CHAIN_LANE) {
      for (const k of [...(this.sampled?.keys() || [])]) if (/^[a-z]+(\d+)/.exec(k)?.[1] === String(track)) this.sampled.delete(k);
      this.wavetables?.delete(track);
      this.synth2s?.delete(track);
      this.synth3s?.delete(track);
      this.instSamples?.delete(track);
    }
  }
  // A track's Sampler: its sample (an id from addSample, or null) and settings (samplerOf).
  // Only what changed is sent.
  sampler(track, sample, settings) { this.sendSampled('sampler', `${track}`, { track }, sample, settings); }
  // A track's Wavetable synth: its settings (wavetableOf) and, per oscillator, the engine's
  // sample of its user table's cycles (or null). Only what changed is sent.
  wavetable(track, settings, ids = []) {
    this.wavetables ||= new Map();
    const was = this.wavetables.get(track) || {};
    const floats = wavetableFloats(settings), tables = wavetableTables(settings, ids);
    const fk = JSON.stringify(floats), tk = JSON.stringify(tables);
    const m = { type: 'wavetable', track };
    if (was.floats !== fk) m.floats = floats;
    if (was.tables !== tk) m.tables = tables;
    if (!m.floats && !m.tables) return;
    this.wavetables.set(track, { floats: fk, tables: tk });
    this.send(m);
  }
  // A track's Drift ('drift', settings driftOf) or FM ('fm', fmOf) synth; sent when it changes.
  synth2(track, kind, settings) {
    const floats = kind === 'fm' ? fmFloats(settings) : driftFloats(settings);
    const key = `${kind}:${floats.join(',')}`;
    this.synth2s ||= new Map();
    if (this.synth2s.get(track) === key) return;
    this.synth2s.set(track, key);
    this.send({ type: 'synth2', track, kind, floats });
  }
  // A registered instrument's settings (core/devices/registry.js INSTRUMENTS: Analog, Electric,
  // the Drum Synth, Tension, ...: `kind` its key), or its Sampler's Simpler mode ('simpler',
  // samplerOf, at the song's tempo `bpm`); sent when they change.
  synth3(track, kind, settings, bpm = 120) {
    const code = kind === 'simpler' ? 1 : INSTRUMENTS[kind]?.floats ? INSTRUMENTS[kind].code : null;
    if (!code) return;
    if (kind === 'pdInstrument') this.sendPatches([patchSource(INSTRUMENTS.pdInstrument.of(settings).patch)]);
    const floats = kind === 'simpler' ? simplerFloats(settings, bpm) : instrumentFloats(kind, settings);
    const key = `${kind}:${floats.join(',')}`;
    this.synth3s ||= new Map();
    if (this.synth3s.get(track) === key) return;
    this.synth3s.set(track, key);
    this.send({ type: 'synth3', track, kind: code, floats });
  }
  // A registered instrument's sample (the Granulator's: `kind` 'granulator'): an id from
  // addSample, or null for none; sent when it changes.
  instrumentSample(track, kind, sample) {
    const code = INSTRUMENTS[kind]?.media ? INSTRUMENTS[kind].code : null;
    if (!code) return;
    this.instSamples ||= new Map();
    const key = `${code}:${sample ?? -1}`;
    if (this.instSamples.get(track) === key) return;
    this.instSamples.set(track, key);
    this.send({ type: 'instsample', track, code, sample: sample ?? -1 });
  }
  // Hybrid Reverbs' own impulse responses on one owner (a track, a return or MASTER_LANE):
  // `irs` maps a device's slot to the engine's sample for it. A response is sent when it is new
  // for its slot; slots left out are forgotten (so one switched back to 'user' gets its
  // response again).
  deviceIrs(track, irs) {
    this.irs ||= new Map();
    const was = this.irs.get(track) || new Map();
    for (const [slot, sample] of irs) if (was.get(slot) !== sample) this.send({ type: 'deviceir', track, slot, sample });
    this.irs.set(track, irs);
  }
  // What a CV device or MIDI Monitor put on its board slot (1..BOARD_SLOTS, cv-card.js):
  // BOARD_WORDS numbers, or null. One at a time.
  cvBoard(slot) {
    if (!this.ctx || !this.node || !(slot > 0)) return Promise.resolve(null);
    this.cvChain = (this.cvChain || Promise.resolve()).then(() => new Promise((resolve) => {
      this.cvWait = resolve;
      const buf = new Float32Array(256);
      this.node.port.postMessage({ type: 'cvboard', slot: slot - 1, buf }, [buf.buffer]);
    }), () => null);
    return this.cvChain;
  }
  // What a Spectrum or Tuner (its probe, 1..PROBES) hears: { bands (BANDS levels in dB, as
  // spectrum()), pitch: [Hz (0: none), clarity 0..1] }, or null. One at a time.
  probe(p) {
    if (!this.ctx || !this.wasm || !(p > 0)) return Promise.resolve(null);
    this.probeChain = (this.probeChain || Promise.resolve()).then(() => this.readProbe(p), () => null);
    return this.probeChain;
  }
  async readProbe(p) {
    const buf = this.probeBuf || new Float32Array(SCOPE);
    this.probeBuf = null;
    const frames = await new Promise((resolve) => {
      this.probeWait = resolve;
      this.node.port.postMessage({ type: 'probe', probe: p - 1, buf }, [buf.buffer]);
    });
    this.probeBuf = frames;
    // An analyser of its own, so the output's spectrum keeps its smoothing.
    this.probeAnalyser ||= new WebAssembly.Instance(new WebAssembly.Module(this.wasm), WASM_ENV).exports;
    const a = this.probeAnalyser;
    // Each pointer first: making the analyser's room may grow its memory.
    const at = a.rl_spectrum_in_ptr();
    new Float32Array(a.memory.buffer, at, SCOPE).set(frames);
    const bandsAt = a.rl_spectrum();
    const bands = new Float32Array(a.memory.buffer, bandsAt, BANDS).slice();
    const pitchAt = a.rl_pitch ? a.rl_pitch() : 0;
    const pitch = pitchAt ? Array.from(new Float32Array(a.memory.buffer, pitchAt, 2)) : [0, 0];
    return { bands, pitch };
  }
  // One Sampler zone (0..31): its sample and settings (zoneOf), or null for none.
  zone(track, zone, sample, settings) { this.sendSampled('zone', `${track}:${zone}`, { track, zone }, sample, settings); }
  // One Drum Rack pad (0..15): its sample and settings (padOf).
  pad(track, pad, sample, settings) { this.sendSampled('pad', `${track}:${pad}`, { track, pad }, sample, settings); }
  sendSampled(type, at, base, sample, settings) {
    this.sampled ||= new Map();
    const was = this.sampled.get(`${type}${at}`) || {};
    const key = JSON.stringify(settings);
    const m = { type, ...base };
    if (was.key !== key) m.settings = settings;
    if (was.sample !== (sample ?? -1)) m.sample = sample ?? -1;
    if (!m.settings && m.sample === undefined) return;
    this.sampled.set(`${type}${at}`, { key, sample: sample ?? -1 });
    this.send(m);
  }
  // Plays a note on a track's instrument now, armed or not (a click on a pad); velocity 0
  // lets it go.
  async audition(track, pitch, velocity) {
    if (velocity > 0) { await this.start(); await this.ctx.resume?.(); }
    this.send({ type: 'audition', track, pitch, velocity });
  }
  // `channel`: an MPE note's channel plus one (0: none), so two fingers on one pitch are two
  // notes (Command::Played).
  noteOn(track, pitch, velocity, channel = 0) { this.send({ type: 'note', track, pitch, velocity, ...(channel ? { channel } : {}) }); }
  noteOff(track, pitch, channel = 0) { this.send({ type: 'note', track, pitch, velocity: 0, ...(channel ? { channel } : {}) }); }
  // A controller played live: kind 0 a CC (`number`), 1 pitch bend, 2 channel pressure; value
  // 0..1 (a bend's -1..1). Heard on a track that is listening, as notes are.
  control(track, kind, number, value, channel = 0) { this.send({ type: 'control', track, kind, number, value, ...(channel ? { channel } : {}) }); }
  // The notes and CCs mapped to the page's controls (the desktop app doesn't play them).
  midiMapped() {}
  // Session view: plays `clip` on a loop on a track from timeline frame `at`, or stops it there
  // (null). clip = { len (the loop, frames), audio?: { sample, offset, len, gain, fadeIn,
  // fadeOut }, midi?: { len, notes: [[start, len, pitch, velocity 0..1]], controls? } } (frames). The track
  // leaves the arrangement until backToArrangement().
  launch(track, clip, at) { this.send({ type: 'launch', track, at: Math.max(0, Math.round(at)), clip: clip || null }); }
  // Session view, the engine's own clock: slot `scene` (a row) of a track's table holds `clip`
  // (as launch takes it; null empties it) with its settings (mixwasm.js setSlot's `info`). The
  // engine launches from the table by itself: follow actions, Repeat, an edited slot taking
  // over at its next loop.
  slot(track, scene, clip, info) { this.send({ type: 'slot', track, scene, clip: clip || null, info: info || {} }); }
  // Plays slot `scene` of a track's table from frame `at`, its loop counted from `origin`
  // (legato) if given.
  launchSlot(track, scene, at, origin = null) { this.send({ type: 'launchslot', track, scene, at: Math.max(0, Math.round(at)), origin: origin == null ? null : Math.max(0, Math.round(origin)) }); }
  // Repeat held on slot `scene` of a track (null: let go), on lines of quant [kind (0 none, 1
  // bars, 2 beats), value].
  repeat(track, scene, quant = [0, 0]) { this.send({ type: 'repeat', track, scene, quant }); }
  // Seeds the follow actions' dice.
  seedSession(seed) { this.send({ type: 'sessionseed', seed }); }
  // The song's tempo all at once: { bpm, beats, offset, points, meters } (song.js
  // timingMessage). With `keep` the engine moves the playhead to the same beat under the new
  // tempo (Live's transport), now, or at frame `at` (a scene's tempo); `predict` is where the
  // page expects the playhead then (statuses from before are skipped, as after a seek).
  timing(t, { keep = false, at = null, predict = null } = {}) {
    const m = { type: 'timing', ...t, keep, at: at == null ? null : Math.max(0, Math.round(at)) };
    if (at == null && predict != null) {
      this.status.position = Math.max(0, predict);
      this.status.at = this.now();
      this.seq = (this.seq || 0) + 1;
      m.seq = this.seq;
    }
    this.send(m);
  }
  backToArrangement() { this.send({ type: 'arrangement' }); }
  moveClip(track, clip, start) { this.send({ type: 'move', track, clip, start }); }
  clear() { this.returnKeys = []; this.send({ type: 'clear' }); }

  async play() {
    await this.start();
    await this.ctx.resume();
    this.status.at = this.now();
    this.status.playing = true;
    this.send({ type: 'play' });
  }
  stop() {
    this.status.position = this.position();
    this.status.playing = false;
    this.send({ type: 'stop' });
  }
  // Stop all sound (panic): the transport stops and every held note is released (a seek to
  // where it stands). The desktop app's engine also clears the effects' tails (NativeLink).
  stopAllSound() {
    this.stop();
    this.seek(this.position());
    return Promise.resolve({});
  }
  seek(frame) {
    this.status.position = Math.max(0, frame);
    this.status.at = this.now();
    this.seq = (this.seq || 0) + 1;
    this.send({ type: 'seek', frame: Math.max(0, frame), seq: this.seq });
  }
  // A track's fader, pan, mute and solo: only what changed since last sent (a sync of a
  // 500-track song would otherwise post 2000 messages to say nothing).
  // `active` false: the engine skips the track whole (deactivated; core/lite.js restingLanes).
  // An engine starts with every track on, so only a change from that is sent.
  // A frozen group's track with its own recording (`frozen.sends`, core/lite.js sendsOnly) is
  // heard only through its sends: the group's recording holds what it gave the bus.
  track(lane, t) {
    const { gain, pan, mute, solo, active } = t;
    const was = this.ready() ? this.trackSent.get(lane) : null;
    const on = active !== false;
    const only = sendsOnly(t);
    if (was?.gain !== gain) this.send({ type: 'gain', track: lane, gain });
    if (was?.pan !== pan) this.send({ type: 'pan', track: lane, pan });
    if (was?.mute !== mute) this.send({ type: 'mute', track: lane, on: mute });
    if (was?.solo !== solo) this.send({ type: 'solo', track: lane, on: solo });
    if ((was ? was.on : true) !== on) this.send({ type: 'active', track: lane, on });
    if (!!was?.only !== only) this.send({ type: 'sendsOnly', track: lane, on: only });
    // Track Delay (M29 W1), in frames: later in the track's own line, earlier through delay
    // compensation (ripple_engine::trackdelay).
    const delay = trackDelayFrames(t);
    if ((was?.delay || 0) !== delay) this.send({ type: 'trackDelay', track: lane, frames: delay });
    if (this.ready()) this.trackSent.set(lane, { gain, pan, mute, solo, on, only, delay });
  }
  // Whether what is sent reaches an engine: always (before the worklet is made, send holds it).
  ready() { return true; }
  get trackSent() { return (this.trackSentMap ||= new Map()); }
  get sendsSent() { return (this.sendsSentMap ||= new Map()); }
  get devicesMemo() { return (this.devicesMemoMap ||= new Map()); }
  // A track's sends and devices (devices[], as the free chain: core/lite.js devicesMessage);
  // a return's (lane RETURN_LANE + r) the same. t.devCtx: { clipScale, automated } where the
  // page worked them out (song.js withMidiFx).
  fx(lane, t) {
    const { sends, sendsPre } = t;
    // The very lists sent last (a normalised track's are shared and frozen while unchanged):
    // nothing to work out (a 500-track renumbering sync asks for every lane).
    const was = this.ready() && this.sendsSent.has(lane) ? this.sendsRefs?.get(lane) : null;
    if ((sends || sendsPre) && !(was && was[0] === sends && was[1] === sendsPre)) {
      const key = JSON.stringify([sends, sendsPre]);
      if (!this.ready() || this.sendsSent.get(lane) !== key) this.send({ type: 'fx', track: lane, sends, sendsPre });
      if (this.ready()) {
        this.sendsSent.set(lane, key);
        (this.sendsRefs ||= new Map()).set(lane, [sends, sendsPre]);
      }
    }
    if (t.devices) this.devices(lane, t.devices, t.devCtx);
  }
  // Renumbers the tracks in the engine in one message (ripple_engine::Command::Relane, M25
  // referee): lane i (i < to.length) becomes lane to[i], with everything the engine holds for
  // it, and what this side remembers sending each lane moves with it, so the next sync sends
  // only what really changed. False (nothing done) where the engine can't.
  relane(to) {
    if (!this.ready() || !this.canRelane(to)) return false;
    const lane = (l) => relaneLane(to, l);
    const moveKeys = (m) => { if (!m) return m; const out = new Map(); for (const [k, v] of m) out.set(lane(k), v); return out; };
    for (const k of ['trackSentMap', 'sendsSentMap', 'sendsRefs', 'devicesMemoMap', 'deviceSlots', 'devicesKey', 'instruments', 'wavetables', 'synth2s', 'synth3s', 'instSamples', 'irs']) this[k] = moveKeys(this[k]);
    if (this.sampled) {
      const out = new Map();
      for (const [k, v] of this.sampled) { const m = /^([a-z]+)(\d+)(.*)$/.exec(k); out.set(m ? `${m[1]}${lane(Number(m[2]))}${m[3]}` : k, v); }
      this.sampled = out;
    }
    this.cpuWatched = undefined; // sent again for the lane the page watches now
    this.send({ type: 'relane', to: Array.from(to) });
    return true;
  }
  // Whether a renumbering of `to.length` lanes can go to the engine in one message.
  canRelane(to) { return to.length <= this.tracks; }

  // Which lane's devices the CPU meters read (status.cpu.row; null: none): the device view's.
  cpuWatch(lane) {
    lane = lane ?? null;
    if (this.cpuWatched === lane || !this.node) return;
    this.cpuWatched = lane;
    this.send({ type: 'cpuwatch', lane });
  }
  // The engine slots of an owner's devices (kept per device while it lives).
  slotsOf(lane) {
    this.deviceSlots ||= new Map();
    let s = this.deviceSlots.get(lane);
    if (!s) this.deviceSlots.set(lane, (s = new DeviceSlots()));
    return s;
  }
  // An owner's free device chain, sent when it changed.
  // The same devices (the same list: a track's normalised devices are kept while it is
  // unchanged, core/lite.js tracksOf) with the same context aren't worked out again.
  devices(lane, devices, ctx = {}) {
    const sig = `${JSON.stringify(ctx.clipScale ?? null)}|${[...(ctx.automated || [])].map(([id, f]) => `${id}:${[...f].join(',')}`).join(';')}`;
    const memo = this.devicesMemo.get(lane);
    if (memo && memo.devices === devices && memo.sig === sig) return;
    if (this.ready()) this.devicesMemo.set(lane, { devices, sig });
    const m = devicesMessage(devices, this.slotsOf(lane), ctx);
    const key = JSON.stringify(m);
    this.devicesKey ||= new Map();
    if (this.devicesKey.get(lane) === key) return;
    this.devicesKey.set(lane, key);
    this.sendPatches(patchTexts(devices));
    this.sendDevices(lane, m, key);
  }
  // As its text (made above to compare anyway): a string crosses to the worklet far cheaper
  // than the same nested arrays do, and a renumbering sync sends hundreds.
  sendDevices(lane, m, json) { this.send({ type: 'devices', track: lane, json }); }
  // Empties every chain sent so far (another song is opening).
  clearDevices() {
    for (const lane of [...(this.devicesKey?.keys() || [])]) this.devices(lane, []);
  }
  // The automation code of a device's parameter (null while it has no slot).
  unitParam(lane, id, field) {
    return unitParam(this.slotsOf(lane).slot(id), kindOfId(id), field);
  }
  // Where a track's sound goes (a group's lane, or null: the master), and `more` (core/lite.js
  // routeOf): Audio From, MIDI From and To, the crossfader side and its sidechains' sources;
  // none clears them.
  route(lane, output, more = null) {
    this.send({ type: 'fx', track: lane, output: output ?? -1 });
    const none = Array.from({ length: SIDECHAINS }, () => Array(KEY_SOURCES).fill(-1));
    const r = more || { from: -1, tap: 2, midiFrom: -1, midiTo: -1, side: 0, keys: none, keyTaps: none.map(() => 2) };
    this.send({ type: 'route', track: lane, ...r });
  }
  // A return's side of the crossfader (0 none, 1 A, 2 B).
  returnSide(lane, side) { this.send({ type: 'route', track: lane, side }); }
  // The crossfader, -1 (A) to 1 (B).
  crossfader(pos) { this.send({ type: 'crossfader', pos }); }
  // The punch-in and punch-out locators, frames (-1: off).
  punch(start, end) { this.send({ type: 'punch', start, end }); }
  // The return tracks: returnsOf(room), each as the track it is (lane RETURN_LANE + r). Sent
  // only when a return changed.
  returns(list) {
    this.returnKeys ||= [];
    list.forEach((r, i) => {
      const key = JSON.stringify(r);
      if (this.returnKeys[i] === key) return;
      this.returnKeys[i] = key;
      this.track(r.lane, r);
      this.fx(r.lane, r);
      this.returnSide(r.lane, r.xfade === 'A' ? 1 : r.xfade === 'B' ? 2 : 0);
    });
    // A return taken away stays in the engine with nothing sent to it: silent, and not soloed.
    for (let i = list.length; i < this.returnKeys.length; i++) this.track(0x1000 + i, { gain: 1, pan: 0, mute: true, solo: false });
    this.returnKeys.length = list.length;
  }
  // Opens the audio input (the interface, or the computer's mic) and feeds it to the engine.
  // Browsers ask the person once. Processing that would change the sound is turned off.
  async openInput() {
    await this.start();
    if (this.input) return this.input;
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: { ideal: 2 }, latency: { ideal: 0 } },
    });
    const source = this.ctx.createMediaStreamSource(stream);
    source.connect(this.node);
    const settings = stream.getAudioTracks()[0]?.getSettings() || {};
    // Round trip: what the input adds plus what the output adds, so takes line up.
    const seconds = (settings.latency || 0) + (this.ctx.baseLatency || 0) + (this.ctx.outputLatency || 0);
    this.send({ type: 'offset', frames: Math.round(seconds * RATE) });
    this.input = { stream, channels: settings.channelCount || 1, latency: seconds };
    return this.input;
  }
  // Loop playback between two frames; equal frames turn it off.
  loop(start, end) {
    this.loopRange = end > start ? [start, end] : null;
    this.send({ type: 'loop', start, end });
  }
  tempo(bpm, beats, offset, unit = 4) { this.send({ type: 'tempo', bpm, beats, unit, offset }); }
  // The tempo map: points [[beat, bpm, ramp 0|1], ...] (the first on beat 0), meters [[bar
  // (0 is bar one), beats], ...], bar one at `offset` frames; no points takes it off. Sent only
  // when it changes.
  tempoMap(points, meters, offset) {
    const key = JSON.stringify([points, meters, offset]);
    if (key === this.tempoMapKey) return;
    this.tempoMapKey = key;
    this.send({ type: 'tempomap', points, meters, offset });
  }
  metronome(on) { this.send({ type: 'metronome', on }); }
  countIn(frames) { this.send({ type: 'countin', frames }); }
  // Moves the playing transport by `frames` to bring its beat in phase with MIDI clock in.
  nudgePhase(frames) { if (Number.isFinite(frames) && frames) this.send({ type: 'nudge', frames: Math.round(frames) }); }
  master(gain) { this.send({ type: 'master', gain }); }
  // The master chain (masterOf(room)); sent only when it changes.
  // ctx: as devices takes it (which of its devices' parameters are automated).
  masterFx(m, ctx = {}) {
    const { eq, comp, limiter } = m;
    const key = JSON.stringify([eq, comp, limiter]);
    if (key !== this.masterKey) {
      this.masterKey = key;
      this.send({ type: 'masterfx', eq, comp, limiter });
    }
    // The master's devices, its free chain (the fixed chain's settings on their first devices).
    this.devices(MASTER_TRACK, masterDevices(m), ctx);
  }
  resetLoudness() { this.send({ type: 'loudreset' }); }
  trackInput(lane, channel, stereo = false) { this.send({ type: 'input', track: lane, channel, stereo }); }
  arm(lane, on) { this.send({ type: 'arm', track: lane, on }); }
  monitor(lane, mode) { this.send({ type: 'monitor', track: lane, mode }); }
  record(on) { this.send({ type: 'record', on }); }
  // The finished recordings: [{ track, start (frames), left, right }].
  takes() {
    const ref = ++this.refs;
    return new Promise((resolve) => {
      this.waiting.set(`t${ref}`, resolve);
      this.send({ type: 'takes', ref });
    });
  }

  // What the browser adds between the engine and the speakers, in ms (no buffer to choose:
  // the browser and the system set it).
  latency() {
    const c = this.ctx;
    const outMs = c && c.state === 'running' ? ((c.baseLatency || 0) + (c.outputLatency || 0)) * 1000 : null;
    return { outMs, inMs: this.input ? this.input.latency * 1000 - (outMs || 0) : null, buffer: null, buffers: [] };
  }

  // The output's spectrum: BANDS levels in dB, log-spaced from 20 Hz to 20 kHz, or null. The
  // engine hands over its last frames; this page's own copy of the engine analyses them, off
  // the audio thread.
  spectrum() {
    if (!this.ctx || !this.wasm) return Promise.resolve(null);
    this.scopePending ||= this.readSpectrum().finally(() => { this.scopePending = null; });
    return this.scopePending;
  }
  async readSpectrum() {
    this.scopeBuf ||= new Float32Array(SCOPE);
    const buf = this.scopeBuf;
    this.scopeBuf = null;
    const frames = await new Promise((resolve) => {
      this.scopeWait = resolve;
      this.node.port.postMessage({ type: 'scope', buf }, [buf.buffer]);
    });
    this.analyser ||= new WebAssembly.Instance(new WebAssembly.Module(this.wasm), WASM_ENV).exports;
    const a = this.analyser;
    new Float32Array(a.memory.buffer, a.rl_spectrum_in_ptr(), SCOPE).set(frames);
    return new Float32Array(a.memory.buffer, a.rl_spectrum(), BANDS).slice();
  }
  showSpectrum() {}

  onStatus(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }
}

// Unpacks the worklet's status (see postStatus in engine-worklet.js). Copies out of `s`, which
// goes back to the worklet.
// The pads that played since the panel last looked (statuses can come faster than frames):
// they add up until it reads them and sets padsRead.
export function keepPads(status, pads) {
  if (!status.padsRead && status.pads) for (let i = 0; i < pads.length; i++) pads[i] |= status.pads[i] || 0;
  status.padsRead = false;
  status.padsAt = (status.padsAt || 0) + 1;
  return pads;
}

export function readStatus(s) {
  const t = (s.length - HEAD - RETURNS - 2 - CPU_ROW - RETURNS * SESSION_FIELDS) / (5 + SESSION_FIELDS);
  const rs = s.length - RETURNS * SESSION_FIELDS; // the returns' sessions (envelope clips)
  const ses = HEAD + 3 * t;
  const c = ses + SESSION_FIELDS * t;
  return {
    cpu: {
      load: s[6],
      tracks: Float32Array.from(s.subarray(c, c + t)),
      inst: Float32Array.from(s.subarray(c + t, c + 2 * t)),
      returns: Float32Array.from(s.subarray(c + 2 * t, c + 2 * t + RETURNS)),
      master: s[c + 2 * t + RETURNS],
      row: Float32Array.from(s.subarray(c + 2 * t + RETURNS + 1, c + 2 * t + RETURNS + 1 + CPU_ROW)),
      watch: s[c + 2 * t + RETURNS + 1 + CPU_ROW] >= 0 ? s[c + 2 * t + RETURNS + 1 + CPU_ROW] : null,
    },
    session: Array.from({ length: t }, (_, i) => sessionView(s, ses + i * SESSION_FIELDS)),
    returnSession: Array.from({ length: RETURNS }, (_, r) => sessionView(s, rs + r * SESSION_FIELDS)),
    position: s[0], master: [s[1], s[2]], counting: s[3], seq: s[4], retimed: s[5],
    masterReductions: [s[7], s[8]], loudness: [s[9], s[10], s[11]],
    returns: Float32Array.from(s.subarray(12, HEAD)),
    peaks: Float32Array.from(s.subarray(HEAD, HEAD + t)),
    reductions: Float32Array.from(s.subarray(HEAD + t, HEAD + 2 * t)),
    pads: Uint32Array.from(s.subarray(HEAD + 2 * t, HEAD + 3 * t)),
  };
}

// Only what a clip's shape has, so a plain clip's message stays as it was.
export function clipShapeOf({ powerIn, powerOut, gainEnv, panEnv } = {}) {
  const m = {};
  if (powerIn) m.powerIn = true;
  if (powerOut) m.powerOut = true;
  if (gainEnv?.length) m.gainEnv = gainEnv;
  if (panEnv?.length) m.panEnv = panEnv;
  return m;
}

// Patch devices (Pure Data): loading the Pd module when a song first needs it, the patches'
// texts ahead of the devices that name them, and their consoles (pd-web.js).
installPd(EngineLink);

// A lane's number after a renumbering `to` (lane i < to.length becomes to[i]): a rack chain's
// lane follows its track (core/lite.js chainLane); returns, the master and lanes past `to`
// stay (ripple_engine::relane::Relane::lane).
export function relaneLane(to, l) {
  if (!Number.isInteger(l) || l < 0) return l;
  if (l < to.length) return to[l];
  if (l >= CHAIN_LANE) {
    const x = l - CHAIN_LANE, t = Math.floor(x / CHAINS_PER_TRACK);
    if (t < to.length && t < 512) return CHAIN_LANE + to[t] * CHAINS_PER_TRACK + (x % CHAINS_PER_TRACK);
  }
  return l;
}
