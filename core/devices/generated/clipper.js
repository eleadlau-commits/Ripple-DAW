// Clipper (kind clipper): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  curve: ['hard', 'soft', 'analog'],
  oversample: [1, 2, 4],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  softness: [0, 1],
  input: [-24, 36],
  ceiling: [-36, 0],
  output: [-36, 12],
  oversample: [1, 4],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  curve: pick(LISTS.curve, x?.curve, 'soft'),
  softness: clamp(num(x?.softness, 0.3), 0, 1),
  input: clamp(num(x?.input, 0), -24, 36),
  ceiling: clamp(num(x?.ceiling, -0.3), -36, 0),
  output: clamp(num(x?.output, 0), -36, 12),
  oversample: pick(LISTS.oversample, num(x?.oversample, 2), 2),
  mix: clamp(num(x?.mix, 1), 0, 1),
  delta: !!x?.delta,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['curve', LISTS.curve],
  'softness',
  'input',
  'ceiling',
  'output',
  'oversample',
  'mix',
  'delta',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('input', 'Clipper input', -24, 36, 'dB', false),
  kp('ceiling', 'Clipper ceiling', -36, 0, 'dB', false),
  kp('output', 'Clipper output', -36, 12, 'dB', false),
  kp('softness', 'Clipper softness', 0, 1, '', false),
  kp('mix', 'Clipper dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Hard Ceiling', { curve: 'hard', ceiling: -1, oversample: 4 }],
  ['Gentle Round', { curve: 'soft', softness: 0.7, input: 3 }],
  ['Drum Smash', { curve: 'hard', input: 9, ceiling: -0.5, output: -3, oversample: 4 }],
  ['Warm Analog', { curve: 'analog', softness: 0.8, input: 6, output: -2 }],
  ['Parallel Bite', { curve: 'hard', input: 12, mix: 0.4 }],
  ['Delta Listen', { curve: 'hard', input: 6, ceiling: -6, delta: true }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'clipper', heard: { ceiling: -24, curve: 'hard' } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'clipper',
  about: 'Holds peaks under a ceiling. Hard cuts them flat, Soft rounds them off, and Analog adds a slightly uneven curve. Oversampling keeps the clipping from adding harsh, unrelated tones. Input and Output set the levels, and Dry/Wet blends in the untouched sound.',
  kind: {
    code: 91, name: 'Clipper', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
