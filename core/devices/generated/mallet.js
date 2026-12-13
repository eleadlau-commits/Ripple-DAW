// Mallet (instrument mallet): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  body: ['string', 'beam', 'marimba', 'membrane', 'plate', 'pipe'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  inharmonicity: [-1, 1],
  material: [0, 1],
  brightness: [0, 1],
  decay: [0, 1],
  position: [0, 1],
  spread: [0, 1],
  modes: [4, 64],
  mallet: [0, 1],
  stiffness: [0, 1],
  malletNoise: [0, 1],
  noise: [0, 1],
  noiseColor: [0, 1],
  noiseAttack: [0, 1],
  noiseDecay: [0, 1],
  release: [0, 1],
  sympathetic: [0, 1],
  tune: [-48, 48],
  gain: [-60, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  body: pick(LISTS.body, x?.body, 'marimba'),
  inharmonicity: clamp(num(x?.inharmonicity, 0), -1, 1),
  material: clamp(num(x?.material, 0.3), 0, 1),
  brightness: clamp(num(x?.brightness, 0.6), 0, 1),
  decay: clamp(num(x?.decay, 0.5), 0, 1),
  position: clamp(num(x?.position, 0.3), 0, 1),
  spread: clamp(num(x?.spread, 0.4), 0, 1),
  modes: clamp(Math.round(num(x?.modes, 32)), 4, 64),
  mallet: clamp(num(x?.mallet, 1), 0, 1),
  stiffness: clamp(num(x?.stiffness, 0.5), 0, 1),
  malletNoise: clamp(num(x?.malletNoise, 0.1), 0, 1),
  noise: clamp(num(x?.noise, 0), 0, 1),
  noiseColor: clamp(num(x?.noiseColor, 0.5), 0, 1),
  noiseAttack: clamp(num(x?.noiseAttack, 0.1), 0, 1),
  noiseDecay: clamp(num(x?.noiseDecay, 0.3), 0, 1),
  release: clamp(num(x?.release, 0.6), 0, 1),
  sympathetic: clamp(num(x?.sympathetic, 0), 0, 1),
  tune: clamp(num(x?.tune, 0), -48, 48),
  gain: clamp(num(x?.gain, -6), -60, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  ['body', LISTS.body],
  'inharmonicity',
  'material',
  'brightness',
  'decay',
  'position',
  'spread',
  'modes',
  'mallet',
  'stiffness',
  'malletNoise',
  'noise',
  'noiseColor',
  'noiseAttack',
  'noiseDecay',
  'release',
  'sympathetic',
  'tune',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('inharmonicity', 'Mallet inharmonicity', -1, 1, '', false),
  kp('material', 'Mallet material', 0, 1, '', false),
  kp('brightness', 'Mallet brightness', 0, 1, '', false),
  kp('decay', 'Mallet decay', 0, 1, '', false),
  kp('position', 'Mallet position', 0, 1, '', false),
  kp('spread', 'Mallet spread', 0, 1, '', false),
  kp('mallet', 'Mallet mallet level', 0, 1, '', false),
  kp('stiffness', 'Mallet stiffness', 0, 1, '', false),
  kp('malletNoise', 'Mallet mallet noise', 0, 1, '', false),
  kp('noise', 'Mallet noise level', 0, 1, '', false),
  kp('noiseColor', 'Mallet noise color', 0, 1, '', false),
  kp('noiseAttack', 'Mallet noise attack', 0, 1, '', false),
  kp('noiseDecay', 'Mallet noise decay', 0, 1, '', false),
  kp('release', 'Mallet release', 0, 1, '', false),
  kp('sympathetic', 'Mallet sympathetic', 0, 1, '', false),
  kp('tune', 'Mallet tune', -48, 48, 'st', false),
  kp('gain', 'Mallet volume', -60, 12, 'dB', false),
];

// Settings as the engine's numbers, in layout order.
export const floatsOf = (s) => [
  LISTS.body.indexOf(s.body),
  s.inharmonicity,
  s.material,
  s.brightness,
  s.decay,
  s.position,
  s.spread,
  s.modes,
  s.mallet,
  s.stiffness,
  s.malletNoise,
  s.noise,
  s.noiseColor,
  s.noiseAttack,
  s.noiseDecay,
  s.release,
  s.sympathetic,
  s.tune,
  s.gain,
];

// Its entry for registerInstrument (core/devices/registry.js), but for its card.
export default {
  key: 'mallet', name: 'Mallet', code: 13,
  about: 'A mallet and a burst of noise strike a bank of resonating modes: a string, a beam, a marimba bar, a membrane, a plate or a pipe. Material and Brightness shape the tone, Decay how long it rings. Good for bells, marimbas and tuned percussion.',
  tags: 'instrument mallet modal physical model marimba vibraphone bell',
  of: (x) => settingsOf(x),
  floats: (s) => floatsOf(s),
  device: { code: 121, layout, params },
};
