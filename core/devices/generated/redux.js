// Redux (kind redux): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  bits: [1, 16],
  rate: [100, 48000],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  bits: clamp(num(x?.bits, 8), 1, 16),
  rate: clamp(num(x?.rate, 8000), 100, 48000),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'bits',
  'rate',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'redux',
  about: 'Lo-fi by numbers: fewer bits and a lower sample rate. Bits goes from 16 down to 1, and Rate sets how often the sound is sampled. Dry/Wet blends in the clean sound.',
  kind: {
    code: 15, name: 'Redux', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
