// The Granulator instrument (engine src/kinds/granulator.rs, instrument code 10; after Mutable
// Instruments Clouds, MIT, see THIRD_PARTY.md): its saved settings, every value held to its
// range, the engine's numbers in GranulatorSettings::from_floats order, its window for the
// picture, and its factory presets. A leaf module (it imports nothing), as core/sound4.js.
//
//   granulator  { media, name (the sample: the project's 48 kHz float WAV, as the Sampler's),
//               mode: GRAIN_MODES, position 0..1, spray ms, size ms, density /s, pitch st,
//               variation st, shape 0..1, scan -4..4, freeze, spread 0..1, root,
//               amp ({ attack, decay, sustain, release } ms), velocity 0..1, reverse 0..1,
//               gain dB }
//
// The effects written alongside it (Clipper, Transient Shaper, Tape) are device modules of
// their own: core/devices/clipper.js, transient-shaper.js, tape.js.

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const num = (v, d) => (Number.isFinite(Number(v)) ? Number(v) : d);
const pick = (list, v, d) => (list.includes(v) ? v : d);
const flag = (v, d) => (v == null ? d : !!v);
const str = (v) => (typeof v === 'string' ? v : null);
const bit = (b) => (b ? 1 : 0);

// ---- Granulator ----

export const GRAIN_MODES = ['classic', 'cloud'];
export const GRANULATOR_FLOATS = 19;

export function granulatorOf(x) {
  const a = x?.amp;
  return {
    media: str(x?.media),
    name: typeof x?.name === 'string' ? x.name.slice(0, 200) : '',
    mode: pick(GRAIN_MODES, x?.mode, 'classic'),
    position: clamp(num(x?.position, 0.25), 0, 1),
    spray: clamp(num(x?.spray, 20), 0, 2000),
    size: clamp(num(x?.size, 80), 5, 1000),
    density: clamp(num(x?.density, 30), 1, 200),
    pitch: clamp(num(x?.pitch, 0), -48, 48),
    variation: clamp(num(x?.variation, 0), 0, 24),
    shape: clamp(num(x?.shape, 0.75), 0, 1),
    scan: clamp(num(x?.scan, 0), -4, 4),
    freeze: flag(x?.freeze, false),
    spread: clamp(num(x?.spread, 0.3), 0, 1),
    root: clamp(Math.round(num(x?.root, 60)), 0, 127),
    amp: {
      attack: clamp(num(a?.attack, 10), 0, 20000),
      decay: clamp(num(a?.decay, 300), 1, 20000),
      sustain: clamp(num(a?.sustain, 1), 0, 1),
      release: clamp(num(a?.release, 400), 1, 20000),
    },
    velocity: clamp(num(x?.velocity, 0.5), 0, 1),
    reverse: clamp(num(x?.reverse, 0), 0, 1),
    gain: clamp(num(x?.gain, -6), -60, 12),
  };
}

// The engine's numbers (granulator.rs GranulatorSettings::from_floats).
export const granulatorFloats = (s) => [
  GRAIN_MODES.indexOf(s.mode), s.position, s.spray, s.size, s.density, s.pitch, s.variation,
  s.shape, s.scan, bit(s.freeze), s.spread, s.root,
  s.amp.attack, s.amp.decay, s.amp.sustain, s.amp.release, s.velocity, s.reverse, s.gain,
];

// The same numbers as its device kind's layout (its parameters' holder, code 104), and what
// automation, macros, clip envelopes and knob surfaces move: [field, name, min, max, unit, log].
export const GRANULATOR_LAYOUT = [
  ['mode', GRAIN_MODES], 'position', 'spray', 'size', 'density', 'pitch', 'variation', 'shape', 'scan', 'freeze', 'spread', 'root',
  'amp.attack', 'amp.decay', 'amp.sustain', 'amp.release', 'velocity', 'reverse', 'gain',
];
export const GRANULATOR_PARAMS = [
  ['position', 'Granulator position', 0, 1], ['spray', 'Granulator spray', 0, 2000, 'ms'], ['size', 'Granulator grain size', 5, 1000, 'ms', true],
  ['density', 'Granulator density', 1, 200, '/s', true], ['pitch', 'Granulator pitch', -48, 48, 'st'], ['variation', 'Granulator pitch variation', 0, 24, 'st'],
  ['shape', 'Granulator grain shape', 0, 1], ['scan', 'Granulator scan', -4, 4], ['spread', 'Granulator spread', 0, 1],
  ['amp.attack', 'Granulator attack', 0, 20000, 'ms'], ['amp.decay', 'Granulator decay', 1, 20000, 'ms', true],
  ['amp.sustain', 'Granulator sustain', 0, 1], ['amp.release', 'Granulator release', 1, 20000, 'ms', true],
  ['velocity', 'Granulator velocity', 0, 1], ['reverse', 'Granulator reverse', 0, 1], ['gain', 'Granulator volume', -60, 12, 'dB'],
];

// The grain window at its folded phase `tri` (0..1 up, then back) for a shape (granulator.rs
// window and window_params, after Mutable Instruments Clouds).
export function grainWindow(shape, tri) {
  const sh = clamp(shape, 0, 1), t = clamp(tri, 0, 1);
  if (sh >= 0.5) {
    const smooth = (sh - 0.5) * 2;
    return t + smooth * (0.5 - 0.5 * Math.cos(Math.PI * t) - t);
  }
  return Math.min(1, t * (0.5 / (sh + 0.01)));
}

// ---- Presets (each kind's changes from its defaults) ----

export const GRANULATOR_PRESETS = [
  ['Init', {}],
  ['Soft Cloud', { mode: 'cloud', size: 250, density: 40, spray: 300, shape: 1, spread: 0.8, amp: { attack: 600, release: 1500 } }],
  ['Frozen Pad', { size: 400, density: 25, spray: 120, shape: 1, freeze: true, spread: 0.6, amp: { attack: 900, release: 2500 } }],
  ['Slow Scan', { size: 150, density: 30, scan: 0.25, spray: 40, spread: 0.5 }],
  ['Shimmer', { mode: 'cloud', pitch: 12, variation: 0.1, size: 120, density: 60, spread: 1, shape: 0.9 }],
  ['Glitch', { mode: 'cloud', size: 25, density: 18, shape: 0.1, spray: 800, reverse: 0.4, amp: { attack: 1, release: 80 } }],
  ['Reverse Haze', { reverse: 1, size: 300, density: 20, spray: 500, shape: 1, spread: 0.7 }],
  ['Stutter', { size: 60, density: 12, shape: 0.2, spray: 0 }],
];

// A preset's settings: its changes laid over the defaults (nested `amp` too), or null.
export function granulatorPreset(name) {
  const p = GRANULATOR_PRESETS.find(([n]) => n === name);
  if (!p) return null;
  const base = granulatorOf({});
  const ch = p[1];
  return granulatorOf({ ...base, ...ch, ...(ch.amp ? { amp: { ...base.amp, ...ch.amp } } : {}) });
}
