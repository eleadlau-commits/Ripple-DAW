// Dynamic Tube (kind dynamicTube): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  tube: ['a', 'b', 'c'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  drive: [-12, 36],
  bias: [0, 1],
  envelope: [-3, 3],
  attack: [0.1, 1000],
  release: [1, 3000],
  tone: [-1, 1],
  output: [-36, 12],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  drive: clamp(num(x?.drive, 6), -12, 36),
  tube: pick(LISTS.tube, x?.tube, 'a'),
  bias: clamp(num(x?.bias, 0.3), 0, 1),
  envelope: clamp(num(x?.envelope, 0), -3, 3),
  attack: clamp(num(x?.attack, 10), 0.1, 1000),
  release: clamp(num(x?.release, 200), 1, 3000),
  tone: clamp(num(x?.tone, 0), -1, 1),
  output: clamp(num(x?.output, 0), -36, 12),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'drive',
  ['tube', LISTS.tube],
  'bias',
  'envelope',
  'attack',
  'release',
  'tone',
  'output',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('drive', 'Dynamic Tube drive', -12, 36, 'dB', false),
  kp('bias', 'Dynamic Tube bias', 0, 1, '', false),
  kp('envelope', 'Dynamic Tube envelope', -3, 3, '', false),
  kp('tone', 'Dynamic Tube tone', -1, 1, '', false),
  kp('output', 'Dynamic Tube output', -36, 12, 'dB', false),
  kp('mix', 'Dynamic Tube dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Warm Glow', { tube: 'a', drive: 9, bias: 0.4, tone: -0.2 }],
  ['Breathing Drums', { tube: 'b', drive: 12, bias: 0.1, envelope: 2, attack: 5, release: 120 }],
  ['Rattle', { tube: 'c', drive: 18, bias: 0.7, output: -6 }],
  ['Clean Until Loud', { tube: 'a', drive: 4, bias: 0, envelope: 1.5 }],
  ['Parallel Grit', { tube: 'c', drive: 24, mix: 0.35, output: -6 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'dynamic-tube', heard: { drive: 36, tube: 'c', output: -24 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'dynamicTube',
  about: 'Tube-style saturation whose bias moves with the input level. Tube A stays clean until it is pushed hard, B bends sooner, C is rough. Bias pushes the curve off centre, Envelope makes the level move the bias, and Tone tilts the result brighter or darker.',
  kind: {
    code: 89, name: 'Dynamic Tube', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
