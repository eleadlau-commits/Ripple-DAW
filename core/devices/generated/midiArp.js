// Arpeggiator (kind midiArp): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  style: ['up', 'down', 'updown', 'random', 'played'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  rate: [0.03125, 4],
  gate: [0.05, 1],
  octaves: [1, 4],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  style: pick(LISTS.style, x?.style, 'up'),
  rate: clamp(num(x?.rate, 0.25), 0.03125, 4),
  gate: clamp(num(x?.gate, 0.5), 0.05, 1),
  octaves: clamp(Math.round(num(x?.octaves, 1)), 1, 4),
  hold: !!x?.hold,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['style', LISTS.style],
  'rate',
  'gate',
  'octaves',
  'hold',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('rate', 'Arpeggiator rate', 0.03125, 4, 'beats', true),
  kp('gate', 'Arpeggiator gate', 0.05, 1, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'midiArp',
  about: 'Plays held notes one at a time as a pattern: up, down, up and down, random or in the order you played them. Rate is on the song’s beat, Gate sets the note length, Octaves spreads it, and Hold keeps it going after you let go.',
  kind: {
    code: 32, name: 'Arpeggiator', role: 'midi', settings: (x) => settingsOf(x),
    layout, params,
  },
};
