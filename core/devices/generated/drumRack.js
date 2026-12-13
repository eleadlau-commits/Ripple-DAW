// Drum Rack (kind drumRack): generated from its manifest (ripple_engine::kinds) by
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
  key: 'drumRack',
  about: 'A pad for each note (up to 128), each with its own instrument, effects and choke group, plus return chains inside the rack. Drop samples on its pads, or load the Drum Sampler or Drum Synth on them.',
  kind: {
    code: 66, name: 'Drum Rack', role: 'instrument', settings: (x) => settingsOf(x),
    layout, params,
  },
};
