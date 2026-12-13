// Shaper (kind shaper): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  rate: [0.01, 40],
  beats: [0.0625, 64],
  amount: [0, 1],
  offset: [0, 1],
  smooth: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  sync: x?.sync == null ? true : !!x?.sync,
  rate: clamp(num(x?.rate, 1), 0.01, 40),
  beats: clamp(num(x?.beats, 4), 0.0625, 64),
  amount: clamp(num(x?.amount, 1), 0, 1),
  offset: clamp(num(x?.offset, 0), 0, 1),
  smooth: clamp(num(x?.smooth, 0), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'sync',
  'rate',
  'beats',
  'amount',
  'offset',
  'count',
  'smooth',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('rate', 'Shaper rate', 0.01, 40, 'Hz', true),
  kp('amount', 'Shaper amount', 0, 1, '', false),
  kp('offset', 'Shaper offset', 0, 1, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'shaper',
  about: 'Draws a shape over time, with up to 16 points, and uses it to move other controls. It runs free or on the beat. Map it to any parameter on the track.',
  kind: {
    code: 86, name: 'Shaper', role: 'audio', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
};
