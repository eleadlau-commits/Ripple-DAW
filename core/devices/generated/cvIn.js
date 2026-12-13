// CV In (kind cvIn): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  input: [0, 32],
  gain: [-2, 2],
  offset: [-10, 10],
  smooth: [0, 2000],
  range: [0.1, 10],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  input: clamp(Math.round(num(x?.input, 0)), 0, 32),
  gain: clamp(num(x?.gain, 1), -2, 2),
  offset: clamp(num(x?.offset, 0), -10, 10),
  smooth: clamp(num(x?.smooth, 0), 0, 2000),
  bipolar: !!x?.bipolar,
  range: clamp(num(x?.range, 5), 0.1, 10),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'input',
  'gain',
  'offset',
  'smooth',
  'bipolar',
  'range',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('gain', 'CV In gain', -2, 2, '', false),
  kp('offset', 'CV In offset', -10, 10, 'V', false),
  kp('smooth', 'CV In smooth', 0, 2000, 'ms', false),
  kp('range', 'CV In range', 0.1, 10, 'V', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Unipolar 0 to 5 V', { input: 1, range: 5 }],
  ['Bipolar ±5 V', { input: 1, range: 5, bipolar: true }],
  ['Smoothed 0 to 10 V', { input: 1, range: 10, smooth: 50 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'cv-in' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'cvIn',
  about: 'Reads a control voltage from an interface input and uses it to move Ripple’s controls. Scale, offset and smoothing shape it, and its mappings carry it to any parameter on the track. The sound passes on untouched. Desktop app only.',
  kind: {
    code: 117, name: 'CV In', role: 'audio', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  presets,
  check,
};
