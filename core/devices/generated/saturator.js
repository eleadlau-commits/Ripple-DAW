// Saturator (kind saturator): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  curve: ['warm', 'soft', 'hard', 'tape', 'fold'],
  oversample: [1, 2, 4],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  drive: [0, 36],
  tone: [-12, 12],
  mix: [0, 1],
  output: [-24, 12],
  oversample: [1, 4],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  curve: pick(LISTS.curve, x?.curve, 'warm'),
  drive: clamp(num(x?.drive, 6), 0, 36),
  tone: clamp(num(x?.tone, 0), -12, 12),
  mix: clamp(num(x?.mix, 1), 0, 1),
  output: clamp(num(x?.output, 0), -24, 12),
  oversample: pick(LISTS.oversample, x?.oversample, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['curve', LISTS.curve],
  'drive',
  'tone',
  'mix',
  'output',
  'oversample',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('drive', 'Saturator drive', 0, 36, 'dB', false),
  kp('tone', 'Saturator tone', -12, 12, 'dB', false),
  kp('mix', 'Saturator dry/wet', 0, 1, '', false),
  kp('output', 'Saturator output', -24, 12, 'dB', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'saturator',
  about: 'Adds warmth and grit by bending the wave. Pick a curve (warm, soft, hard, tape or fold), set Drive, and Tone to tilt it brighter or darker. Oversampling keeps it clean at high drive; Dry/Wet blends in the original.',
  kind: {
    code: 3, name: 'Saturator', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
