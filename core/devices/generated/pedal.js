// Pedal (kind pedal): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  type: ['overdrive', 'distortion', 'fuzz'],
  midFreq: ['low', 'mid', 'high'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  gain: [0, 1],
  output: [-36, 12],
  bass: [-1, 1],
  mid: [-1, 1],
  treble: [-1, 1],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  type: pick(LISTS.type, x?.type, 'overdrive'),
  gain: clamp(num(x?.gain, 0.5), 0, 1),
  output: clamp(num(x?.output, 0), -36, 12),
  bass: clamp(num(x?.bass, 0), -1, 1),
  mid: clamp(num(x?.mid, 0), -1, 1),
  midFreq: pick(LISTS.midFreq, x?.midFreq, 'mid'),
  treble: clamp(num(x?.treble, 0), -1, 1),
  sub: !!x?.sub,
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['type', LISTS.type],
  'gain',
  'output',
  'bass',
  'mid',
  ['midFreq', LISTS.midFreq],
  'treble',
  'sub',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('gain', 'Pedal gain', 0, 1, '', false),
  kp('output', 'Pedal output', -36, 12, 'dB', false),
  kp('bass', 'Pedal bass', -1, 1, '', false),
  kp('mid', 'Pedal mid', -1, 1, '', false),
  kp('treble', 'Pedal treble', -1, 1, '', false),
  kp('mix', 'Pedal dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Warm Overdrive', { type: 'overdrive', gain: 0.4, mid: 0.3, treble: -0.1 }],
  ['Crunch Distortion', { type: 'distortion', gain: 0.6, bass: 0.2, treble: 0.2, output: -4 }],
  ['Fuzz Wall', { type: 'fuzz', gain: 0.85, mid: -0.4, sub: true, output: -6 }],
  ['Bass Drive', { type: 'overdrive', gain: 0.5, sub: true, midFreq: 'low', mix: 0.7 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'pedal',
  about: 'A guitar pedal: overdrive, distortion or fuzz. Gain sets how hard it breaks up, a three-band EQ with a choice of mid frequency shapes it, and Sub keeps the low end.',
  kind: {
    code: 78, name: 'Pedal', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
