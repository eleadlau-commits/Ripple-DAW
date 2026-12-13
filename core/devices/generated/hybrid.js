// Hybrid Reverb (kind hybrid): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  space: ['hall', 'room', 'plate', 'chamber', 'cathedral', 'gated', 'user'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  decay: [0.2, 6],
  size: [0, 1],
  damp: [0, 1],
  predelay: [0, 300],
  width: [0, 1.5],
  lowCut: [20, 2000],
  highCut: [1000, 20000],
  blend: [0, 1],
  mix: [0, 1],
  output: [-36, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  space: pick(LISTS.space, x?.space, 'hall'),
  decay: clamp(num(x?.decay, 2.5), 0.2, 6),
  size: clamp(num(x?.size, 0.6), 0, 1),
  damp: clamp(num(x?.damp, 0.4), 0, 1),
  predelay: clamp(num(x?.predelay, 10), 0, 300),
  width: clamp(num(x?.width, 1), 0, 1.5),
  lowCut: clamp(num(x?.lowCut, 80), 20, 2000),
  highCut: clamp(num(x?.highCut, 16000), 1000, 20000),
  blend: clamp(num(x?.blend, 0), 0, 1),
  mix: clamp(num(x?.mix, 0.3), 0, 1),
  output: clamp(num(x?.output, 0), -36, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['space', LISTS.space],
  'decay',
  'size',
  'damp',
  'predelay',
  'width',
  'lowCut',
  'highCut',
  'blend',
  'mix',
  'output',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('predelay', 'Hybrid pre-delay', 0, 300, 'ms', false),
  kp('blend', 'Hybrid blend', 0, 1, '', false),
  kp('mix', 'Hybrid dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Concert Hall', { space: 'hall', decay: 2.8, size: 0.75, predelay: 25, mix: 0.3 }],
  ['Small Room', { space: 'room', decay: 0.7, size: 0.3, damp: 0.5, mix: 0.25 }],
  ['Bright Plate', { space: 'plate', decay: 1.8, damp: 0.15, mix: 0.3 }],
  ['Cathedral', { space: 'cathedral', decay: 5.5, size: 1, predelay: 60, blend: 0.3, mix: 0.35 }],
  ['Gated Drums', { space: 'gated', decay: 1, size: 0.5, mix: 0.4 }],
  ['Your Own Space', { space: 'user', decay: 2, mix: 0.3 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'hybrid',
  about: 'A convolution reverb blended with the algorithmic one. Pick a space (hall, room, plate, chamber, cathedral or gated) and its decay, size and damping, or load your own impulse response. Blend sets the mix of the two.',
  kind: {
    code: 21, name: 'Hybrid Reverb', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
