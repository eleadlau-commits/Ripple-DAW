// EQ (kind eq): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  cut: [0, 1000],
  lowFreq: [20, 1000],
  low: [-24, 24],
  midFreq: [50, 18000],
  mid: [-24, 24],
  midQ: [0.1, 18],
  highFreq: [1000, 20000],
  high: [-24, 24],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  cut: clamp(num(x?.cut, 0), 0, 1000),
  lowFreq: clamp(num(x?.lowFreq, 120), 20, 1000),
  low: clamp(num(x?.low, 0), -24, 24),
  midFreq: clamp(num(x?.midFreq, 1000), 50, 18000),
  mid: clamp(num(x?.mid, 0), -24, 24),
  midQ: clamp(num(x?.midQ, 0.9), 0.1, 18),
  highFreq: clamp(num(x?.highFreq, 8000), 1000, 20000),
  high: clamp(num(x?.high, 0), -24, 24),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'cut',
  'lowFreq',
  'low',
  'midFreq',
  'mid',
  'midQ',
  'highFreq',
  'high',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('cut', 'EQ low cut', 0, 1000, 'Hz', true),
  kp('lowFreq', 'EQ low frequency', 20, 1000, 'Hz', true),
  kp('low', 'EQ low', -24, 24, 'dB', false),
  kp('midFreq', 'EQ mid frequency', 50, 18000, 'Hz', true),
  kp('mid', 'EQ mid', -24, 24, 'dB', false),
  kp('midQ', 'EQ mid Q', 0.1, 18, '', true),
  kp('highFreq', 'EQ high frequency', 1000, 20000, 'Hz', true),
  kp('high', 'EQ high', -24, 24, 'dB', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'eq',
  about: 'The track’s quick EQ: a low cut, a low shelf, a bell and a high shelf, drawn as a curve you can drag. Use it to clear mud, add air or tame a harsh band. Every track has one ready to switch on.',
  kind: {
    code: 1, name: 'EQ', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
