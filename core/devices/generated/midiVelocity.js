// Velocity (kind midiVelocity): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  drive: [-1, 1],
  low: [0, 1],
  high: [0, 1],
  random: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  drive: clamp(num(x?.drive, 0), -1, 1),
  low: clamp(num(x?.low, 0), 0, 1),
  high: clamp(num(x?.high, 1), 0, 1),
  random: clamp(num(x?.random, 0), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'drive',
  'low',
  'high',
  'random',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('drive', 'Velocity drive', -1, 1, '', false),
  kp('low', 'Velocity out low', 0, 1, '', false),
  kp('high', 'Velocity out high', 0, 1, '', false),
  kp('random', 'Velocity random', 0, 1, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'midiVelocity',
  about: 'Reshapes how hard notes are played. Drive pushes velocities up or down, Low and High set the range they end up in, and Random adds variation.',
  kind: {
    code: 37, name: 'Velocity', role: 'midi', settings: (x) => settingsOf(x),
    layout, params,
  },
};
