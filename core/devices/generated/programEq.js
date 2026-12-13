// Program EQ (kind programEq): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  lowFreq: [20, 30, 60, 100],
  highFreq: [3000, 4000, 5000, 8000, 10000, 12000, 16000],
  cutFreq: [5000, 10000, 20000],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  lowBoost: [0, 10],
  lowCut: [0, 10],
  highBoost: [0, 10],
  highWidth: [0, 1],
  highCut: [0, 10],
  drive: [0, 1],
  output: [-18, 18],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  lowFreq: pick(LISTS.lowFreq, num(x?.lowFreq, 60), 60),
  lowBoost: clamp(num(x?.lowBoost, 0), 0, 10),
  lowCut: clamp(num(x?.lowCut, 0), 0, 10),
  highFreq: pick(LISTS.highFreq, num(x?.highFreq, 8000), 8000),
  highBoost: clamp(num(x?.highBoost, 0), 0, 10),
  highWidth: clamp(num(x?.highWidth, 0.5), 0, 1),
  cutFreq: pick(LISTS.cutFreq, num(x?.cutFreq, 10000), 10000),
  highCut: clamp(num(x?.highCut, 0), 0, 10),
  drive: clamp(num(x?.drive, 0), 0, 1),
  output: clamp(num(x?.output, 0), -18, 18),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['lowFreq', LISTS.lowFreq],
  'lowBoost',
  'lowCut',
  ['highFreq', LISTS.highFreq],
  'highBoost',
  'highWidth',
  ['cutFreq', LISTS.cutFreq],
  'highCut',
  'drive',
  'output',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('lowBoost', 'Program EQ low boost', 0, 10, '', false),
  kp('lowCut', 'Program EQ low cut', 0, 10, '', false),
  kp('highBoost', 'Program EQ high boost', 0, 10, '', false),
  kp('highWidth', 'Program EQ high width', 0, 1, '', false),
  kp('highCut', 'Program EQ high cut', 0, 10, '', false),
  kp('drive', 'Program EQ warmth', 0, 1, '', false),
  kp('output', 'Program EQ output', -18, 18, 'dB', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Low End Trick', { lowFreq: 60, lowBoost: 5, lowCut: 4 }],
  ['Kick Thump', { lowFreq: 30, lowBoost: 6, highFreq: 4000, highBoost: 2 }],
  ['Vocal Air', { highFreq: 12000, highBoost: 4, highWidth: 0.8, drive: 0.2 }],
  ['Silky Top', { highFreq: 10000, highBoost: 3, highWidth: 1, cutFreq: 20000, highCut: 2 }],
  ['Warm Master', { lowFreq: 30, lowBoost: 2, highFreq: 16000, highBoost: 2, highWidth: 1, drive: 0.35 }],
  ['Vintage Dull', { cutFreq: 5000, highCut: 6, drive: 0.6 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'program-eq', heard: { output: -18 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'programEq',
  about: 'A broad, gentle EQ of the passive kind. Boost and cut the lows at the same frequency to lift the deep end and scoop just above it. A high bell with a width, a high cut and a warm output stage finish it.',
  kind: {
    code: 123, name: 'Program EQ', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
