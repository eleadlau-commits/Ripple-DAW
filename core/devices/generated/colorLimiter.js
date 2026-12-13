// Color Limiter (kind colorLimiter): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  gain: [0, 24],
  ceiling: [-24, 0],
  release: [1, 1000],
  lookahead: [0, 2],
  saturation: [0, 1],
  color: [-1, 1],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  gain: clamp(num(x?.gain, 0), 0, 24),
  ceiling: clamp(num(x?.ceiling, -0.3), -24, 0),
  release: clamp(num(x?.release, 80), 1, 1000),
  lookahead: clamp(Math.round(num(x?.lookahead, 1)), 0, 2),
  saturation: clamp(num(x?.saturation, 0.3), 0, 1),
  color: clamp(num(x?.color, 0), -1, 1),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'gain',
  'ceiling',
  'release',
  'lookahead',
  'saturation',
  'color',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('gain', 'Color Limiter gain', 0, 24, 'dB', false),
  kp('ceiling', 'Color Limiter ceiling', -24, 0, 'dB', false),
  kp('release', 'Color Limiter release', 1, 1000, 'ms', true),
  kp('saturation', 'Color Limiter saturation', 0, 1, '', false),
  kp('color', 'Color Limiter color', -1, 1, '', false),
  kp('mix', 'Color Limiter dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Loud and Warm', { gain: 6, saturation: 0.5, color: -0.3 }],
  ['Bright Squash', { gain: 10, saturation: 0.7, color: 0.5, release: 40 }],
  ['Clean Ceiling', { gain: 3, saturation: 0, lookahead: 2 }],
  ['Drum Smash', { gain: 14, release: 20, saturation: 0.6, mix: 0.6 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'color-limiter', heard: { ceiling: -24 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'colorLimiter',
  about: 'A look-ahead limiter with character. Gain pushes the sound into the Ceiling, Saturation rounds the peaks before the limiter catches them, and Color picks which end of the spectrum breaks up first.',
  kind: {
    code: 75, name: 'Color Limiter', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
