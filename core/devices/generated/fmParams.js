// FM (kind fmParams): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  'ops.0.level': [0, 1],
  'ops.1.level': [0, 1],
  'ops.2.level': [0, 1],
  'ops.3.level': [0, 1],
  'ops.1.ratio': [0.5, 48],
  'ops.2.ratio': [0.5, 48],
  'ops.3.ratio': [0.5, 48],
  feedback: [0, 1],
  cutoff: [20, 20000],
  resonance: [0, 1],
  filterEnv: [-1, 1],
  lfoRate: [0.01, 40],
  vibrato: [0, 2],
  glide: [0, 5000],
  gain: [-60, 12],
};

// Entry i of a saved list (nothing when it isn't one).
const at = (list, i) => (Array.isArray(list) ? list[i] : undefined);

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  ops: [
    {
      level: clamp(num(at(x?.ops, 0)?.level, 1), 0, 1),
    },
    {
      level: clamp(num(at(x?.ops, 1)?.level, 0.35), 0, 1),
      ratio: clamp(num(at(x?.ops, 1)?.ratio, 1), 0.5, 48),
    },
    {
      level: clamp(num(at(x?.ops, 2)?.level, 0), 0, 1),
      ratio: clamp(num(at(x?.ops, 2)?.ratio, 2), 0.5, 48),
    },
    {
      level: clamp(num(at(x?.ops, 3)?.level, 0), 0, 1),
      ratio: clamp(num(at(x?.ops, 3)?.ratio, 3), 0.5, 48),
    },
  ],
  feedback: clamp(num(x?.feedback, 0), 0, 1),
  cutoff: clamp(num(x?.cutoff, 8000), 20, 20000),
  resonance: clamp(num(x?.resonance, 0.1), 0, 1),
  filterEnv: clamp(num(x?.filterEnv, 0), -1, 1),
  lfoRate: clamp(num(x?.lfoRate, 5), 0.01, 40),
  vibrato: clamp(num(x?.vibrato, 0), 0, 2),
  glide: clamp(num(x?.glide, 0), 0, 5000),
  gain: clamp(num(x?.gain, -12), -60, 12),
  on: x?.on !== false,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'ops.0.level',
  'ops.1.level',
  'ops.2.level',
  'ops.3.level',
  'ops.1.ratio',
  'ops.2.ratio',
  'ops.3.ratio',
  'feedback',
  'cutoff',
  'resonance',
  'filterEnv',
  'lfoRate',
  'vibrato',
  'glide',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('ops.0.level', 'FM operator 1 level', 0, 1, '', false),
  kp('ops.1.level', 'FM operator 2 level', 0, 1, '', false),
  kp('ops.2.level', 'FM operator 3 level', 0, 1, '', false),
  kp('ops.3.level', 'FM operator 4 level', 0, 1, '', false),
  kp('ops.1.ratio', 'FM operator 2 ratio', 0.5, 48, '', true),
  kp('ops.2.ratio', 'FM operator 3 ratio', 0.5, 48, '', true),
  kp('ops.3.ratio', 'FM operator 4 ratio', 0.5, 48, '', true),
  kp('feedback', 'FM feedback', 0, 1, '', false),
  kp('cutoff', 'FM cutoff', 20, 20000, 'Hz', true),
  kp('resonance', 'FM resonance', 0, 1, '', false),
  kp('filterEnv', 'FM filter envelope', -1, 1, '', false),
  kp('lfoRate', 'FM vibrato rate', 0.01, 40, 'Hz', true),
  kp('vibrato', 'FM vibrato', 0, 2, 'st', false),
  kp('glide', 'FM glide', 0, 5000, 'ms', false),
  kp('gain', 'FM volume', -60, 12, 'dB', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'fmParams',
  about: 'An FM synth: four operators in eleven algorithms, with feedback and a filter with its own envelope. Good for bells, electric pianos and sharp basses.',
  kind: {
    code: 100, name: 'FM', role: 'instrument', settings: (x) => settingsOf(x),
    layout, params,
  },
};
