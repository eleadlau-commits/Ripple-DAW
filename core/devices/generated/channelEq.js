// Channel EQ (kind channelEq): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  low: [-15, 15],
  mid: [-12, 12],
  midFreq: [120, 7500],
  high: [-15, 15],
  output: [-12, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  highPass: !!x?.highPass,
  low: clamp(num(x?.low, 0), -15, 15),
  mid: clamp(num(x?.mid, 0), -12, 12),
  midFreq: clamp(num(x?.midFreq, 1000), 120, 7500),
  high: clamp(num(x?.high, 0), -15, 15),
  output: clamp(num(x?.output, 0), -12, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'highPass',
  'low',
  'mid',
  'midFreq',
  'high',
  'output',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('low', 'Channel EQ low', -15, 15, 'dB', false),
  kp('mid', 'Channel EQ mid', -12, 12, 'dB', false),
  kp('midFreq', 'Channel EQ mid freq', 120, 7500, 'Hz', true),
  kp('high', 'Channel EQ high', -15, 15, 'dB', false),
  kp('output', 'Channel EQ output', -12, 12, 'dB', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Vocal Clean', { highPass: true, low: -2, mid: -3, midFreq: 350, high: 3 }],
  ['Kick Weight', { low: 6, mid: -4, midFreq: 400 }],
  ['Bright Guitar', { highPass: true, mid: 2, midFreq: 2500, high: 4 }],
  ['Dark Pad', { high: -10 }],
  ['Telephone', { highPass: true, low: -15, mid: 9, midFreq: 1500, high: -15 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'channel-eq', heard: { output: -12 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'channelEq',
  about: 'A quick console-style EQ: an 80 Hz high pass, a low shelf at 100 Hz, a sweepable mid bell and a high shelf at 8 kHz, then an output gain. The mid narrows as you boost it. Use it for fast tone fixes on a track.',
  kind: {
    code: 87, name: 'Channel EQ', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
