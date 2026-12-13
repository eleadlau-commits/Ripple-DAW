// Tape (kind tape): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  slam: [-12, 12],
  bump: [0, 1],
  output: [-24, 12],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  slam: clamp(num(x?.slam, 0), -12, 12),
  bump: clamp(num(x?.bump, 0.5), 0, 1),
  output: clamp(num(x?.output, 0), -24, 12),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'slam',
  'bump',
  'output',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('slam', 'Tape slam', -12, 12, 'dB', false),
  kp('bump', 'Tape head bump', 0, 1, '', false),
  kp('output', 'Tape output', -24, 12, 'dB', false),
  kp('mix', 'Tape dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Gentle Glue', { slam: 2, bump: 0.3 }],
  ['Slammed', { slam: 9, bump: 0.6, output: -4 }],
  ['Low Bump', { bump: 1 }],
  ['Parallel Tape', { slam: 8, mix: 0.5 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'tape', heard: { output: -12 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'tape',
  about: 'Tape saturation, ported from Airwindows Tape. Slam drives the sound into a gentle tape curve with a low-end head bump and a soft clip at the top. Output sets the level and Dry/Wet blends in the clean sound.',
  kind: {
    code: 93, name: 'Tape', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
