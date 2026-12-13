// Limiter (kind limiter): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  gain: [0, 24],
  ceiling: [-24, 0],
  release: [1, 1000],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  gain: clamp(num(x?.gain, 0), 0, 24),
  ceiling: clamp(num(x?.ceiling, -0.3), -24, 0),
  release: clamp(num(x?.release, 100), 1, 1000),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'gain',
  'ceiling',
  'release',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'limiter',
  about: 'Holds peaks under a ceiling with look-ahead, so nothing goes over. Gain pushes the level up into it, and Release sets how quickly it lets go.',
  kind: {
    code: 13, name: 'Limiter', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
