// Looper (kind looper): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  state: ['stop', 'record', 'play', 'overdub'],
  bars: [0, 1, 2, 4, 8, 16],
  quantize: ['none', 'beat', 'bar'],
  monitor: ['always', 'never', 'recording'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  bars: [0, 16],
  feedback: [0, 1],
  speed: [-12, 12],
  output: [-36, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  state: pick(LISTS.state, x?.state, 'stop'),
  bars: pick(LISTS.bars, num(x?.bars, 0), 0),
  quantize: pick(LISTS.quantize, x?.quantize, 'bar'),
  feedback: clamp(num(x?.feedback, 1), 0, 1),
  speed: clamp(num(x?.speed, 0), -12, 12),
  reverse: !!x?.reverse,
  monitor: pick(LISTS.monitor, x?.monitor, 'always'),
  clear: Math.max(0, Math.round(num(x?.clear, 0))),
  double: Math.max(0, Math.round(num(x?.double, 0))),
  half: Math.max(0, Math.round(num(x?.half, 0))),
  output: clamp(num(x?.output, 0), -36, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['state', LISTS.state],
  'bars',
  ['quantize', LISTS.quantize],
  'feedback',
  'speed',
  'reverse',
  ['monitor', LISTS.monitor],
  'clear',
  'double',
  'half',
  'output',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('feedback', 'Looper feedback', 0, 1, '', false),
  kp('speed', 'Looper speed', -12, 12, 'st', false),
  kp('output', 'Looper output', -36, 12, 'dB', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Free Looper', { bars: 0, quantize: 'bar' }],
  ['Four Bar Phrase', { bars: 4, quantize: 'bar' }],
  ['One Bar Overdub', { bars: 1, quantize: 'bar', feedback: 0.9 }],
  ['Loop Only', { monitor: 'never' }],
  ['Half Speed Reverse', { speed: -12, reverse: true }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'looper', heard: { monitor: 'never' } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'looper',
  about: 'Records what passes through it into a loop and plays it back, adding layers on top, like a looper pedal. While the song plays, Record, Overdub, Play and Stop wait for the next beat or bar. Speed, Reverse, Double, Half and Clear change the loop. The loop is not saved with the song.',
  kind: {
    code: 31, name: 'Looper', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
