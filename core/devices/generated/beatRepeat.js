// Beat Repeat (kind beatRepeat): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  mixMode: ['mix', 'insert', 'gate'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  interval: [0.125, 16],
  offset: [0, 15],
  grid: [0.125, 4],
  variation: [0, 10],
  chance: [0, 1],
  gate: [1, 64],
  pitch: [-48, 0],
  pitchDecay: [0, 1],
  freq: [50, 18000],
  width: [0.5, 9],
  volume: [-36, 6],
  decay: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  interval: clamp(num(x?.interval, 4), 0.125, 16),
  offset: clamp(Math.round(num(x?.offset, 8)), 0, 15),
  grid: clamp(num(x?.grid, 0.25), 0.125, 4),
  variation: clamp(num(x?.variation, 0), 0, 10),
  auto: !!x?.auto,
  chance: clamp(num(x?.chance, 1), 0, 1),
  gate: clamp(Math.round(num(x?.gate, 8)), 1, 64),
  pitch: clamp(num(x?.pitch, 0), -48, 0),
  pitchDecay: clamp(num(x?.pitchDecay, 0), 0, 1),
  filter: !!x?.filter,
  freq: clamp(num(x?.freq, 1000), 50, 18000),
  width: clamp(num(x?.width, 5), 0.5, 9),
  volume: clamp(num(x?.volume, 0), -36, 6),
  decay: clamp(num(x?.decay, 0), 0, 1),
  mixMode: pick(LISTS.mixMode, x?.mixMode, 'mix'),
  repeat: !!x?.repeat,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'interval',
  'offset',
  'grid',
  'variation',
  'auto',
  'chance',
  'gate',
  'pitch',
  'pitchDecay',
  'filter',
  'freq',
  'width',
  'volume',
  'decay',
  ['mixMode', LISTS.mixMode],
  'repeat',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('chance', 'Beat Repeat chance', 0, 1, '', false),
  kp('variation', 'Beat Repeat variation', 0, 10, '', false),
  kp('pitch', 'Beat Repeat pitch', -48, 0, 'st', false),
  kp('decay', 'Beat Repeat decay', 0, 1, '', false),
  kp('freq', 'Beat Repeat filter', 50, 18000, 'Hz', true),
  kp('volume', 'Beat Repeat volume', -36, 6, 'dB', false),
  kp('repeat', 'Beat Repeat repeat', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Stutter Fill', { interval: 4, offset: 12, grid: 0.125, gate: 4, mixMode: 'insert' }],
  ['Halftime Repeats', { grid: 0.5, pitch: -12, pitchDecay: 0.3, gate: 8, mixMode: 'insert' }],
  ['Glitch Variation', { interval: 1, offset: 2, chance: 0.4, variation: 6, auto: true, gate: 2, mixMode: 'insert' }],
  ['Filtered Roll', { grid: 0.25, decay: 0.3, filter: true, freq: 2000, width: 2, gate: 16 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'beatRepeat',
  about: 'Grabs a slice of the sound and repeats it, for stutters and fills. Interval and Offset set when it catches, Grid the slice length, and Chance how often it happens. Pitch and filter can drop with each repeat.',
  kind: {
    code: 23, name: 'Beat Repeat', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
