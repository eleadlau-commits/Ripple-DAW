// The Granulator instrument (engine src/kinds/granulator.rs, instrument code 10; after Mutable
// Instruments Clouds, MIT, see THIRD_PARTY.md): its saved settings, every value held to its
// range, the engine's numbers in GranulatorSettings::from_floats order, its window for the
// picture, and its factory presets. It imports only its generated module (its manifest's data).
//
//   granulator  { media, name (the sample: the project's 48 kHz float WAV, as the Sampler's),
//               mode: GRAIN_MODES, position 0..1, spray ms, size ms, density /s, pitch st,
//               variation st, shape 0..1, scan -4..4, freeze, spread 0..1, root,
//               amp ({ attack, decay, sustain, release } ms), velocity 0..1, reverse 0..1,
//               gain dB }
//
// The effects written alongside it (Clipper, Transient Shaper, Tape) are device modules of
// their own: core/devices/clipper.js, transient-shaper.js, tape.js.

import * as granulator from './devices/generated/granulator.js';

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const str = (v) => (typeof v === 'string' ? v : null);

// ---- Granulator ----

// Its settings, numbers, layout and parameters are its manifest's (engine src/kinds/granulator.rs);
// the sample it plays (a media id and its name) is the page's own.
export const GRAIN_MODES = granulator.LISTS.mode;
export const GRANULATOR_FLOATS = granulator.layout.length;

export const granulatorOf = (x) => ({
  media: str(x?.media),
  name: typeof x?.name === 'string' ? x.name.slice(0, 200) : '',
  ...granulator.settingsOf(x),
});

// The engine's numbers (granulator.rs GranulatorSettings::from_floats).
export const granulatorFloats = (s) => granulator.floatsOf(s);

// The same numbers as its device kind's layout (its parameters' holder, code 104), and what
// automation, macros, clip envelopes and knob surfaces move: [field, name, min, max, unit, log].
export const GRANULATOR_LAYOUT = granulator.layout;
export const GRANULATOR_PARAMS = granulator.params.map((p) => [p.field, p.name, p.min, p.max, p.unit, p.log]);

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
