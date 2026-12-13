// Note Echo (kind noteEcho): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  beats: [0.03125, 8],
  ms: [1, 4000],
  feedback: [0, 1],
  pitch: [-24, 24],
  repeats: [1, 16],
  floor: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  sync: x?.sync !== false,
  beats: clamp(num(x?.beats, 0.5), 0.03125, 8),
  ms: clamp(num(x?.ms, 250), 1, 4000),
  feedback: clamp(num(x?.feedback, 0.6), 0, 1),
  pitch: clamp(Math.round(num(x?.pitch, 0)), -24, 24),
  repeats: clamp(Math.round(num(x?.repeats, 4)), 1, 16),
  thru: x?.thru !== false,
  floor: clamp(num(x?.floor, 0.05), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'sync',
  'beats',
  'ms',
  'feedback',
  'pitch',
  'repeats',
  'thru',
  'floor',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('feedback', 'Note Echo feedback', 0, 1, '', false),
  kp('floor', 'Note Echo floor', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Eighth Echoes', { beats: 0.5, feedback: 0.7, repeats: 6 }],
  ['Dotted Bounce', { beats: 0.75, feedback: 0.6 }],
  ['Rising Octaves', { beats: 0.25, pitch: 12, repeats: 3, feedback: 0.8 }],
  ['Fifths Down', { beats: 0.5, pitch: -7, repeats: 4 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'note-echo' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'noteEcho',
  about: 'Repeats each note as MIDI, a set time apart (a note value when synced). Each repeat is quieter by Feedback and can move in pitch, until it falls below the floor or the repeats run out. Thru lets the note you played sound as well.',
  kind: {
    code: 42, name: 'Note Echo', role: 'midi', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
