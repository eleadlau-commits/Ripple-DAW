// EQ Three (kind eqThree): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  slope: ['24', '48'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  low: [-70, 6],
  mid: [-70, 6],
  high: [-70, 6],
  freqLow: [50, 5000],
  freqHigh: [200, 18000],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  low: clamp(num(x?.low, 0), -70, 6),
  mid: clamp(num(x?.mid, 0), -70, 6),
  high: clamp(num(x?.high, 0), -70, 6),
  freqLow: clamp(num(x?.freqLow, 250), 50, 5000),
  freqHigh: clamp(num(x?.freqHigh, 2500), 200, 18000),
  lowOn: x?.lowOn !== false,
  midOn: x?.midOn !== false,
  highOn: x?.highOn !== false,
  slope: pick(LISTS.slope, String(x?.slope ?? '24'), '24'),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'low',
  'mid',
  'high',
  'freqLow',
  'freqHigh',
  'lowOn',
  'midOn',
  'highOn',
  ['slope', LISTS.slope],
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('low', 'EQ Three low', -70, 6, 'dB', false),
  kp('mid', 'EQ Three mid', -70, 6, 'dB', false),
  kp('high', 'EQ Three high', -70, 6, 'dB', false),
  kp('freqLow', 'EQ Three low freq', 50, 5000, 'Hz', true),
  kp('freqHigh', 'EQ Three high freq', 200, 18000, 'Hz', true),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Kill Lows', { low: -70, slope: '48' }],
  ['Kill Mids', { mid: -70 }],
  ['Kill Highs', { high: -70 }],
  ['Bass Only', { mid: -70, high: -70, slope: '48' }],
  ['Warm Lift', { low: 3, high: -2 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'eq-three', heard: { low: -70, mid: -70 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'eqThree',
  about: 'A DJ-style EQ with three bands: low, mid and high. Each band goes from fully off (a kill) to +6 dB and has its own switch. The crossovers set where the bands meet, at 24 or 48 dB per octave.',
  kind: {
    code: 88, name: 'EQ Three', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
