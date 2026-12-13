// Tuner (kind tuner): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Tuner', {  }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'tuner',
  about: 'Shows the pitch of the sound at this point in the chain, the note and how many cents off it is. It changes nothing in the sound.',
  kind: {
    code: 83, name: 'Tuner', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
