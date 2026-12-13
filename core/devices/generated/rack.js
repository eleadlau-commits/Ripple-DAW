// Audio Effect Rack (kind rack): generated from its manifest (ripple_engine::kinds) by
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
  key: 'rack',
  about: 'Holds up to eight chains of effects side by side, mixed together, each with its volume, pan, mute and solo. Macros (up to 32) control many parameters inside with one knob, and variations store their settings. It can also split the sound by frequency band or mid/side.',
  kind: {
    code: 64, name: 'Audio Effect Rack', role: 'rack', settings: (x) => settingsOf(x),
    layout, params,
  },
};
