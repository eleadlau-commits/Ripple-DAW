// MIDI Monitor (kind midiMonitor): generated from its manifest (ripple_engine::kinds) by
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

// What scripts/check-lite.cjs looks for.
export const check = { card: 'midi-monitor' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'midiMonitor',
  about: 'Shows the MIDI that reaches it, newest first, with the time and bar.beat: notes, controllers, pitch bend and pressure, and MPE’s per-note messages by channel. Everything passes through unchanged. Freeze holds the list and Clear empties it.',
  kind: {
    code: 46, name: 'MIDI Monitor', role: 'midi', settings: (x) => settingsOf(x),
    layout, params,
  },
  check,
};
