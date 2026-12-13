// Roar (kind roar): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  routing: ['single', 'serial', 'parallel', 'midSide', 'multiband'],
  oversample: [1, 2, 4],
  shape1: ['soft', 'tube', 'diode', 'hard', 'fold', 'triFold', 'rectify', 'fractal', 'crush'],
  filter1: ['off', 'lowpass', 'bandpass', 'highpass', 'notch'],
  shape2: ['soft', 'tube', 'diode', 'hard', 'fold', 'triFold', 'rectify', 'fractal', 'crush'],
  filter2: ['off', 'lowpass', 'bandpass', 'highpass', 'notch'],
  shape3: ['soft', 'tube', 'diode', 'hard', 'fold', 'triFold', 'rectify', 'fractal', 'crush'],
  filter3: ['off', 'lowpass', 'bandpass', 'highpass', 'notch'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  input: [-24, 24],
  oversample: [1, 4],
  drive1: [-12, 48],
  bias1: [-1, 1],
  freq1: [20, 20000],
  res1: [0, 1],
  level1: [-36, 12],
  drive2: [-12, 48],
  bias2: [-1, 1],
  freq2: [20, 20000],
  res2: [0, 1],
  level2: [-36, 12],
  drive3: [-12, 48],
  bias3: [-1, 1],
  freq3: [20, 20000],
  res3: [0, 1],
  level3: [-36, 12],
  feedback: [0, 1],
  fbTime: [2, 1000],
  fbBeats: [0.015625, 2],
  fbFreq: [20, 20000],
  lowFreq: [30, 2000],
  highFreq: [400, 16000],
  comp: [0, 1],
  output: [-36, 12],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  routing: pick(LISTS.routing, x?.routing, 'single'),
  input: clamp(num(x?.input, 0), -24, 24),
  oversample: pick(LISTS.oversample, num(x?.oversample, 2), 2),
  on1: x?.on1 !== false,
  shape1: pick(LISTS.shape1, x?.shape1, 'soft'),
  drive1: clamp(num(x?.drive1, 12), -12, 48),
  bias1: clamp(num(x?.bias1, 0), -1, 1),
  filter1: pick(LISTS.filter1, x?.filter1, 'off'),
  freq1: clamp(num(x?.freq1, 2000), 20, 20000),
  res1: clamp(num(x?.res1, 0.3), 0, 1),
  level1: clamp(num(x?.level1, 0), -36, 12),
  on2: x?.on2 !== false,
  shape2: pick(LISTS.shape2, x?.shape2, 'tube'),
  drive2: clamp(num(x?.drive2, 6), -12, 48),
  bias2: clamp(num(x?.bias2, 0), -1, 1),
  filter2: pick(LISTS.filter2, x?.filter2, 'off'),
  freq2: clamp(num(x?.freq2, 2000), 20, 20000),
  res2: clamp(num(x?.res2, 0.3), 0, 1),
  level2: clamp(num(x?.level2, 0), -36, 12),
  on3: x?.on3 !== false,
  shape3: pick(LISTS.shape3, x?.shape3, 'fold'),
  drive3: clamp(num(x?.drive3, 3), -12, 48),
  bias3: clamp(num(x?.bias3, 0), -1, 1),
  filter3: pick(LISTS.filter3, x?.filter3, 'off'),
  freq3: clamp(num(x?.freq3, 2000), 20, 20000),
  res3: clamp(num(x?.res3, 0.3), 0, 1),
  level3: clamp(num(x?.level3, 0), -36, 12),
  feedback: clamp(num(x?.feedback, 0), 0, 1),
  fbTime: clamp(num(x?.fbTime, 50), 2, 1000),
  fbSync: !!x?.fbSync,
  fbBeats: clamp(num(x?.fbBeats, 0.25), 0.015625, 2),
  fbFreq: clamp(num(x?.fbFreq, 1000), 20, 20000),
  lowFreq: clamp(num(x?.lowFreq, 200), 30, 2000),
  highFreq: clamp(num(x?.highFreq, 2500), 400, 16000),
  comp: clamp(num(x?.comp, 0), 0, 1),
  output: clamp(num(x?.output, 0), -36, 12),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['routing', LISTS.routing],
  'input',
  'oversample',
  'on1',
  ['shape1', LISTS.shape1],
  'drive1',
  'bias1',
  ['filter1', LISTS.filter1],
  'freq1',
  'res1',
  'level1',
  'on2',
  ['shape2', LISTS.shape2],
  'drive2',
  'bias2',
  ['filter2', LISTS.filter2],
  'freq2',
  'res2',
  'level2',
  'on3',
  ['shape3', LISTS.shape3],
  'drive3',
  'bias3',
  ['filter3', LISTS.filter3],
  'freq3',
  'res3',
  'level3',
  'feedback',
  'fbTime',
  'fbSync',
  'fbBeats',
  'fbFreq',
  'lowFreq',
  'highFreq',
  'comp',
  'output',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('input', 'Roar input', -24, 24, 'dB', false),
  kp('drive1', 'Roar drive', -12, 48, 'dB', false),
  kp('freq1', 'Roar filter', 20, 20000, 'Hz', true),
  kp('feedback', 'Roar feedback', 0, 1, '', false),
  kp('mix', 'Roar dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Warm Saturation', { routing: 'single', shape1: 'tube', drive1: 9, mix: 0.8 }],
  ['Fold Growl', { routing: 'serial', shape1: 'fold', drive1: 18, filter1: 'bandpass', freq1: 900, res1: 0.5, shape2: 'soft', drive2: 6 }],
  ['Multiband Grit', { routing: 'multiband', shape1: 'soft', drive1: 6, shape2: 'tube', drive2: 12, shape3: 'crush', drive3: 4, level3: -6, comp: 0.3 }],
  ['Screaming Feedback', { routing: 'single', shape1: 'diode', drive1: 20, feedback: 0.6, fbTime: 12, fbFreq: 1800, mix: 0.6 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'roar',
  about: 'Saturation in up to three stages, each with one of nine curves, a bias and a filter. The stages run single, in series, in parallel, mid/side or by frequency band, oversampled, with feedback for screaming tones.',
  kind: {
    code: 18, name: 'Roar', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
