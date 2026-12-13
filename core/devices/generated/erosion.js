// Erosion (kind erosion): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  mode: ['noise', 'sine', 'wide'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  freq: [800, 18000],
  width: [0.01, 1],
  amount: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  mode: pick(LISTS.mode, x?.mode, 'noise'),
  freq: clamp(num(x?.freq, 6000), 800, 18000),
  width: clamp(num(x?.width, 0.5), 0.01, 1),
  amount: clamp(num(x?.amount, 0.3), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['mode', LISTS.mode],
  'freq',
  'width',
  'amount',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('freq', 'Erosion frequency', 800, 18000, 'Hz', true),
  kp('width', 'Erosion width', 0.01, 1, '', false),
  kp('amount', 'Erosion amount', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Digital Grit', { mode: 'noise', freq: 9000, width: 0.3, amount: 0.4 }],
  ['Ring Fizz', { mode: 'sine', freq: 3200, amount: 0.5 }],
  ['Wide Hiss', { mode: 'wide', freq: 12000, width: 0.8, amount: 0.25 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'erosion',
  about: 'Roughens the sound with a very short delay that noise or a sine moves, spreading each tone into hissy or ringing sidebands. Frequency and Width set where, Amount how much.',
  kind: {
    code: 79, name: 'Erosion', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
