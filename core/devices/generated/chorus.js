// Chorus (kind chorus): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  rate: [0.01, 20],
  depth: [0, 1],
  feedback: [-0.9, 0.9],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  ensemble: !!x?.ensemble,
  rate: clamp(num(x?.rate, 0.8), 0.01, 20),
  depth: clamp(num(x?.depth, 0.5), 0, 1),
  feedback: clamp(num(x?.feedback, 0), -0.9, 0.9),
  mix: clamp(num(x?.mix, 0.5), 0, 1),
  vibrato: !!x?.vibrato,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'ensemble',
  'rate',
  'depth',
  'feedback',
  'mix',
  'vibrato',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('rate', 'Chorus rate', 0.01, 20, 'Hz', true),
  kp('depth', 'Chorus depth', 0, 1, '', false),
  kp('feedback', 'Chorus feedback', -0.9, 0.9, '', false),
  kp('mix', 'Chorus dry/wet', 0, 1, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'chorus',
  about: 'Thickens the sound with short, moving delays. Rate and Depth set the movement, Feedback adds a metallic edge, and Ensemble gives a richer three-voice chorus. Vibrato plays only the moving copy.',
  kind: {
    code: 9, name: 'Chorus', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
