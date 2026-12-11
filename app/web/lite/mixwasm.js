// Track effects and returns, from the song's settings (core/lite.js) to the engine's exports.
// Shared by the AudioWorklet (what you hear) and the export worker (what you render).

// Return r is track RETURN_LANE + r in every engine export (core/lite.js RETURN_LANE).
export const RETURN_LANE = 0x1000;

// t: { sends, sendsPre, eq, comp, saturator, gate, utility, chain, output, sidechain } as
// tracksOf gives them, or a return's (returnsOf: with reverb and delay, on lane RETURN_LANE + r);
// any part left out is left as it is.
export function applyTrackFx(w, lane, t) {
  // A return sends only to the returns after it.
  const first = lane >= RETURN_LANE ? lane - RETURN_LANE + 1 : 0;
  if (t.sends) t.sends.forEach((amount, i) => { if (i >= first) w.rl_track_send(lane, i, amount); });
  if (t.sendsPre) t.sendsPre.forEach((pre, i) => { if (i >= first) w.rl_send_pre(lane, i, pre ? 1 : 0); });
  const rv = t.reverb, dl = t.delay;
  if (rv && lane >= RETURN_LANE) w.rl_track_reverb(lane, rv.size, rv.damp, rv.width, rv.predelay);
  if (dl && lane >= RETURN_LANE) w.rl_track_delay(lane, dl.beats, dl.feedback, dl.pingPong ? 1 : 0, dl.tone);
  const e = t.eq;
  if (e) w.rl_track_eq(lane, e.on ? 1 : 0, e.cut, e.lowFreq, e.low, e.midFreq, e.mid, e.midQ, e.highFreq, e.high);
  const c = t.comp;
  if (c) w.rl_track_comp(lane, c.on ? 1 : 0, c.threshold, c.ratio, c.attack, c.release, c.knee, c.makeup);
  const s = t.saturator;
  if (s) w.rl_track_saturator(lane, s.on ? 1 : 0, CURVE[s.curve] ?? 0, s.drive, s.tone, s.mix, s.output);
  const g = t.gate;
  if (g) w.rl_track_gate(lane, g.on ? 1 : 0, g.threshold, g.return, g.range, g.attack, g.hold, g.release);
  const u = t.utility;
  if (u) w.rl_track_utility(lane, u.on ? 1 : 0, u.gain, u.width, u.bassMono, (u.mono ? 1 : 0) | (u.invertLeft ? 2 : 0) | (u.invertRight ? 4 : 0));
  if (t.output !== undefined) w.rl_track_output(lane, t.output ?? -1);
  if (t.sidechain) {
    w.rl_sidechain(lane, DEVICE_CODE.comp, t.sidechain.comp ?? -1, t.sidechain.compPre ? 1 : 0);
    w.rl_sidechain(lane, DEVICE_CODE.gate, t.sidechain.gate ?? -1, t.sidechain.gatePre ? 1 : 0);
  }
  if (t.chain) {
    const codes = t.chain.map((k) => DEVICE_CODE[k]).filter((x) => x != null);
    w.rl_track_chain(lane, packChain(codes), codes.length);
  }
}

const CURVE = { warm: 0, soft: 1, hard: 2 };
// The engine's device codes, in the order of core/lite.js RETURN_DEVICES (tracks have the first six).
const DEVICE_CODE = { plugins: 0, eq: 1, comp: 2, saturator: 3, gate: 4, utility: 5, reverb: 6, delay: 7 };
// Up to eight codes, four bits each from the lowest.
export const packChain = (codes) => codes.reduce((p, c, i) => p + c * 16 ** i, 0);

// list: returnsOf(room): each return as the track it is (gain, pan, mute, solo, sends, devices).
export function applyReturns(w, list) {
  list.forEach((r, i) => {
    const lane = RETURN_LANE + i;
    w.rl_track_gain(lane, r.gain);
    w.rl_track_pan(lane, r.pan);
    w.rl_track_mute(lane, r.mute ? 1 : 0);
    w.rl_track_solo(lane, r.solo ? 1 : 0);
    applyTrackFx(w, lane, r);
  });
}

// True if any track sends anything to a return: the export then keeps the effects' tail.
export const usesReturns = (tracks, returns) => tracks.some((t) => !t.mute && t.sends?.some((s, i) => s > 0 && returns[i] && !returns[i].mute));

const WAVE = { sine: 0, triangle: 1, saw: 2, square: 3 };

// A track's instrument: synthOf(...) settings, or null for an audio track; `kind` picks which
// built-in instrument plays its notes ('synth', 'sampler' or 'drums').
const KIND = { synth: 0, sampler: 1, drums: 2 };
export function applyInstrument(w, lane, x, kind = 'synth') {
  if (!x) return w.rl_instrument_off(lane);
  const p = new Float32Array(w.memory.buffer, w.rl_synth_ptr(), 20);
  p.set([
    WAVE[x.osc1] ?? 2, WAVE[x.osc2] ?? 2, x.semis, x.cents, x.mix, x.sub, x.cutoff, x.resonance, x.filterEnv, x.velocityFilter,
    x.amp.attack, x.amp.decay, x.amp.sustain, x.amp.release, x.filter.attack, x.filter.decay, x.filter.sustain, x.filter.release, x.gain, 0,
  ]);
  const r = w.rl_instrument(lane);
  w.rl_instrument_kind(lane, KIND[kind] ?? 0);
  return r;
}

const FILTER = { off: 0, lowpass: 1, highpass: 2 };
const adsr = (a) => [a.attack, a.decay, a.sustain, a.release];

// A track's Sampler: m = { settings?: samplerOf(...), sample?: the engine's sample id, or -1
// for none }; what's left out stays as it is.
export function applySampler(w, lane, m) {
  const x = m.settings;
  if (x) {
    new Float32Array(w.memory.buffer, w.rl_sampler_ptr(), 24).set([
      x.root, x.transpose, x.fine, x.start, x.end, x.loop ? 1 : 0, x.loopStart, x.loopEnd, x.oneShot ? 1 : 0,
      ...adsr(x.amp), x.velocity, FILTER[x.filter] ?? 0, x.cutoff, x.resonance, x.filterEnv, ...adsr(x.filterAmp), x.gain, x.pan,
    ]);
    w.rl_sampler(lane);
  }
  if (m.sample !== undefined) w.rl_sampler_sample(lane, m.sample ?? -1);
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

// A MIDI clip. notes: [[start, len, pitch, velocity 0..1], ...], frames from the clip's start.
export function addMidiClip(w, lane, id, start, len, notes) {
  const buf = new Float64Array(w.memory.buffer, w.rl_notes_ptr(notes.length), notes.length * 4);
  notes.forEach((n, i) => buf.set(n, i * 4));
  return w.rl_midi_clip_add(lane, id, start, len);
}

// Session view: a clip launched on a loop (engine.js launch), or a stop (no clip).
export function launchClip(w, lane, clip, at) {
  if (!clip) return w.rl_launch_stop(lane, at);
  const a = clip.audio;
  if (a) return w.rl_launch_audio(lane, a.sample, a.offset || 0, a.len, a.gain ?? 1, a.fadeIn || 0, a.fadeOut || 0, clip.len, at);
  const notes = clip.midi?.notes || [];
  const buf = new Float64Array(w.memory.buffer, w.rl_notes_ptr(notes.length), notes.length * 4);
  notes.forEach((n, i) => buf.set(n, i * 4));
  return w.rl_launch_midi(lane, clip.midi?.len ?? clip.len, clip.len, at);
}

// A track's automation. param: 0 the fader, 1 pan, 2.. the sends; points: [[frame, value], ...],
// none to take it off.
export function setAutomation(w, lane, param, points) {
  const buf = new Float64Array(w.memory.buffer, w.rl_points_ptr(points.length), points.length * 2);
  points.forEach((p, i) => buf.set(p, i * 2));
  return w.rl_automation(lane, param);
}

// The master chain (masterOf(room)): EQ and glue compressor by the MASTER track number, then the
// limiter. The fader is separate (rl_master_gain).
export const MASTER = 0xffff;
export function applyMaster(w, m) {
  const e = m.eq, c = m.comp, l = m.limiter;
  if (e) w.rl_track_eq(MASTER, e.on ? 1 : 0, e.cut, e.lowFreq, e.low, e.midFreq, e.mid, e.midQ, e.highFreq, e.high);
  if (c) w.rl_track_comp(MASTER, c.on ? 1 : 0, c.threshold, c.ratio, c.attack, c.release, c.knee, c.makeup);
  if (l) w.rl_limiter(l.on ? 1 : 0, l.gain, l.ceiling, l.release);
}
