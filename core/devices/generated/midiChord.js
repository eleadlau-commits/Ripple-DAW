// Chord (kind midiChord): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  'shifts.0': [-36, 36],
  'shifts.1': [-36, 36],
  'shifts.2': [-36, 36],
  'shifts.3': [-36, 36],
  'shifts.4': [-36, 36],
  'shifts.5': [-36, 36],
};

// Entry i of a saved list (nothing when it isn't one).
const at = (list, i) => (Array.isArray(list) ? list[i] : undefined);

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  shifts: [
    clamp(Math.round(num(at(x?.shifts, 0), 4)), -36, 36),
    clamp(Math.round(num(at(x?.shifts, 1), 7)), -36, 36),
    clamp(Math.round(num(at(x?.shifts, 2), 0)), -36, 36),
    clamp(Math.round(num(at(x?.shifts, 3), 0)), -36, 36),
    clamp(Math.round(num(at(x?.shifts, 4), 0)), -36, 36),
    clamp(Math.round(num(at(x?.shifts, 5), 0)), -36, 36),
  ],
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'shifts.0',
  'shifts.1',
  'shifts.2',
  'shifts.3',
  'shifts.4',
  'shifts.5',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'midiChord',
  about: 'Adds up to six notes at set intervals to every note you play, so one key plays a whole chord.',
  kind: {
    code: 33, name: 'Chord', role: 'midi', settings: (x) => settingsOf(x),
    layout, params,
  },
};
