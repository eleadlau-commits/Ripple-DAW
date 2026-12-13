// Electric (instrument electric): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  stiffness: [0, 1],
  force: [0, 1],
  noise: [0, 1],
  decay: [0, 1],
  color: [0, 1],
  bar: [0, 1],
  barDecay: [0, 1],
  damper: [0, 1],
  damperNoise: [0, 1],
  symmetry: [-1, 1],
  distance: [0, 1],
  gain: [-60, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  stiffness: clamp(num(x?.stiffness, 0.4), 0, 1),
  force: clamp(num(x?.force, 0.6), 0, 1),
  noise: clamp(num(x?.noise, 0.2), 0, 1),
  decay: clamp(num(x?.decay, 0.5), 0, 1),
  color: clamp(num(x?.color, 0.4), 0, 1),
  bar: clamp(num(x?.bar, 0.5), 0, 1),
  barDecay: clamp(num(x?.barDecay, 0.6), 0, 1),
  damper: clamp(num(x?.damper, 0.5), 0, 1),
  damperNoise: clamp(num(x?.damperNoise, 0.2), 0, 1),
  symmetry: clamp(num(x?.symmetry, 0.35), -1, 1),
  distance: clamp(num(x?.distance, 0.4), 0, 1),
  gain: clamp(num(x?.gain, -6), -60, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'stiffness',
  'force',
  'noise',
  'decay',
  'color',
  'bar',
  'barDecay',
  'damper',
  'damperNoise',
  'symmetry',
  'distance',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('stiffness', 'Electric hammer stiffness', 0, 1, '', false),
  kp('force', 'Electric hammer force', 0, 1, '', false),
  kp('noise', 'Electric hammer noise', 0, 1, '', false),
  kp('decay', 'Electric tine decay', 0, 1, '', false),
  kp('color', 'Electric tine color', 0, 1, '', false),
  kp('bar', 'Electric tone bar', 0, 1, '', false),
  kp('barDecay', 'Electric tone bar decay', 0, 1, '', false),
  kp('damper', 'Electric damper', 0, 1, '', false),
  kp('damperNoise', 'Electric damper noise', 0, 1, '', false),
  kp('symmetry', 'Electric pickup symmetry', -1, 1, '', false),
  kp('distance', 'Electric pickup distance', 0, 1, '', false),
  kp('gain', 'Electric volume', -60, 12, 'dB', false),
];

// Settings as the engine's numbers, in layout order.
export const floatsOf = (s) => [
  s.stiffness,
  s.force,
  s.noise,
  s.decay,
  s.color,
  s.bar,
  s.barDecay,
  s.damper,
  s.damperNoise,
  s.symmetry,
  s.distance,
  s.gain,
];

// Its entry for registerInstrument (core/devices/registry.js), but for its card.
export default {
  key: 'electric', name: 'Electric', code: 7,
  about: 'A modelled electric piano. A hammer strikes a tine beside a tone bar, and a pickup hears them, as in the real instrument. Stiffness and Force shape the hammer, the pickup’s symmetry and distance shape its tone, and the damper sets how notes stop.',
  tags: 'instrument electric piano tines physical model',
  of: (x) => settingsOf(x),
  floats: (s) => floatsOf(s),
  device: { code: 103, layout, params },
};
