// Random (kind midiRandom): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  chance: [0, 1],
  choices: [1, 24],
  interval: [1, 24],
  direction: [0, 2],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  chance: clamp(num(x?.chance, 0.5), 0, 1),
  choices: clamp(Math.round(num(x?.choices, 1)), 1, 24),
  interval: clamp(Math.round(num(x?.interval, 12)), 1, 24),
  direction: clamp(Math.round(num(x?.direction, 0)), 0, 2),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'chance',
  'choices',
  'interval',
  'direction',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('chance', 'Random chance', 0, 1, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'midiRandom',
  about: 'Moves notes to random pitches. Chance sets how often, Choices how many different pitches, Interval the step between them, and Direction whether they go up, down or both.',
  kind: {
    code: 36, name: 'Random', role: 'midi', settings: (x) => settingsOf(x),
    layout, params,
  },
};
