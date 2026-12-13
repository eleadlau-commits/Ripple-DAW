// CV Utility (kind cvUtility): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  mode: ['mix', 'add', 'multiply', 'min', 'max', 'difference'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  inA: [0, 32],
  inB: [0, 32],
  gainA: [-2, 2],
  offsetA: [-10, 10],
  gainB: [-2, 2],
  offsetB: [-10, 10],
  mix: [0, 1],
  rise: [0, 5000],
  fall: [0, 5000],
  outA: [0, 32],
  outB: [0, 32],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  inA: clamp(Math.round(num(x?.inA, 0)), 0, 32),
  inB: clamp(Math.round(num(x?.inB, 0)), 0, 32),
  gainA: clamp(num(x?.gainA, 1), -2, 2),
  offsetA: clamp(num(x?.offsetA, 0), -10, 10),
  gainB: clamp(num(x?.gainB, 1), -2, 2),
  offsetB: clamp(num(x?.offsetB, 0), -10, 10),
  mode: pick(LISTS.mode, x?.mode, 'mix'),
  mix: clamp(num(x?.mix, 0), 0, 1),
  rise: clamp(num(x?.rise, 0), 0, 5000),
  fall: clamp(num(x?.fall, 0), 0, 5000),
  outA: clamp(Math.round(num(x?.outA, 0)), 0, 32),
  outB: clamp(Math.round(num(x?.outB, 0)), 0, 32),
  quantize: !!x?.quantize,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'inA',
  'inB',
  'gainA',
  'offsetA',
  'gainB',
  'offsetB',
  ['mode', LISTS.mode],
  'mix',
  'rise',
  'fall',
  'outA',
  'outB',
  'quantize',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('gainA', 'CV Utility gain A', -2, 2, '', false),
  kp('offsetA', 'CV Utility offset A', -10, 10, 'V', false),
  kp('gainB', 'CV Utility gain B', -2, 2, '', false),
  kp('offsetB', 'CV Utility offset B', -10, 10, 'V', false),
  kp('mix', 'CV Utility mix', 0, 1, '', false),
  kp('rise', 'CV Utility rise', 0, 5000, 'ms', false),
  kp('fall', 'CV Utility fall', 0, 5000, 'ms', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Automation to CV', { offsetA: 0, outA: 3 }],
  ['VCA (A × B)', { mode: 'multiply', inA: 1, inB: 2, outA: 3 }],
  ['Slew Limiter', { inA: 1, rise: 200, fall: 200, outA: 3 }],
  ['Pitch Quantizer', { inA: 1, quantize: true, outA: 3 }],
  ['Crossfade A to B', { mode: 'mix', inA: 1, inB: 2, mix: 0.5, outA: 3 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'cv-utility' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'cvUtility',
  about: 'Takes two control voltages from interface inputs (or just their offsets), scales and offsets them, and combines them: mix, add, multiply, min, max or A minus B. It can slew and quantise the result to semitones. The result goes to interface outputs and can move mapped controls. Desktop app only.',
  kind: {
    code: 113, name: 'CV Utility', role: 'audio', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  presets,
  check,
};
