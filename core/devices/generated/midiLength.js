// Note Length (kind midiLength): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  beats: [0.015625, 16],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  beats: clamp(num(x?.beats, 0.25), 0.015625, 16),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'beats',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('beats', 'Note Length', 0.015625, 16, 'beats', true),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'midiLength',
  about: 'Sets every note to the same length, in beats, whatever you played.',
  kind: {
    code: 35, name: 'Note Length', role: 'midi', settings: (x) => settingsOf(x),
    layout, params,
  },
};
