// Envelope MIDI (kind envelopeMidi): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  attack: [0, 20000],
  decay: [1, 20000],
  sustain: [0, 1],
  release: [1, 20000],
  velocity: [0, 1],
  cc: [0, 127],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  attack: clamp(num(x?.attack, 10), 0, 20000),
  decay: clamp(num(x?.decay, 300), 1, 20000),
  sustain: clamp(num(x?.sustain, 0.5), 0, 1),
  release: clamp(num(x?.release, 400), 1, 20000),
  velocity: clamp(num(x?.velocity, 0), 0, 1),
  retrigger: x?.retrigger !== false,
  cc: clamp(Math.round(num(x?.cc, 0)), 0, 127),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'attack',
  'decay',
  'sustain',
  'release',
  'velocity',
  'retrigger',
  'cc',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('attack', 'Envelope MIDI attack', 0, 20000, 'ms', true),
  kp('decay', 'Envelope MIDI decay', 1, 20000, 'ms', true),
  kp('sustain', 'Envelope MIDI sustain', 0, 1, '', false),
  kp('release', 'Envelope MIDI release', 1, 20000, 'ms', true),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Pluck', { attack: 1, decay: 200, sustain: 0, release: 150 }],
  ['Swell', { attack: 800, decay: 500, sustain: 1, release: 1200 }],
  ['Velocity Pluck', { attack: 1, decay: 350, sustain: 0.1, velocity: 1 }],
  ['Slow Fade', { attack: 2000, sustain: 1, release: 4000 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'envelope-midi' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'envelopeMidi',
  about: 'An ADSR envelope that the notes start and release, used to move other controls. Map it to any parameter on the track, or send it as a CC. Velocity scales it by how hard a note is played, and Retrigger starts it again on every note. The notes pass through.',
  kind: {
    code: 45, name: 'Envelope MIDI', role: 'midi', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  presets,
  check,
};
