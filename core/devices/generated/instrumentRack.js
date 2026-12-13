// Instrument Rack (kind instrumentRack): generated from its manifest (ripple_engine::kinds) by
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
  key: 'instrumentRack',
  about: 'Holds up to 16 chains, each an instrument and its effects, to layer or split sounds. Key, velocity and chain-select zones decide which chains play a note. Macros, variations and Round Robin work as in other racks.',
  kind: {
    code: 65, name: 'Instrument Rack', role: 'instrument', settings: (x) => settingsOf(x),
    layout, params,
  },
};
