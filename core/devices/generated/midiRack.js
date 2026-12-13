// MIDI Effect Rack (kind midiRack): generated from its manifest (ripple_engine::kinds) by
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
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'midiRack',
  about: 'Holds up to 16 chains of MIDI effects, each played by the key and velocity zones you set. What the chains play is merged for the instrument. Macros control parameters inside.',
  kind: {
    code: 67, name: 'MIDI Effect Rack', role: 'midiRack', settings: (x) => settingsOf(x),
    layout, params,
  },
};
