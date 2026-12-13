// Corpus (kind corpus): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  body: ['beam', 'marimba', 'string', 'membrane', 'plate', 'pipe', 'tube'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  freq: [20, 4000],
  fine: [-50, 50],
  decay: [0, 1],
  material: [0, 1],
  inharmonic: [-1, 1],
  ratio: [0, 1],
  hit: [0, 1],
  listenL: [0, 1],
  listenR: [0, 1],
  brightness: [-1, 1],
  bleed: [0, 1],
  filterFreq: [50, 16000],
  filterWidth: [0.5, 10],
  gain: [-36, 24],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  body: pick(LISTS.body, x?.body, 'beam'),
  freq: clamp(num(x?.freq, 220), 20, 4000),
  fine: clamp(num(x?.fine, 0), -50, 50),
  decay: clamp(num(x?.decay, 0.5), 0, 1),
  material: clamp(num(x?.material, 0.3), 0, 1),
  inharmonic: clamp(num(x?.inharmonic, 0), -1, 1),
  ratio: clamp(num(x?.ratio, 0.5), 0, 1),
  hit: clamp(num(x?.hit, 0.3), 0, 1),
  listenL: clamp(num(x?.listenL, 0.2), 0, 1),
  listenR: clamp(num(x?.listenR, 0.7), 0, 1),
  brightness: clamp(num(x?.brightness, 0), -1, 1),
  bleed: clamp(num(x?.bleed, 0), 0, 1),
  filterFreq: clamp(num(x?.filterFreq, 1000), 50, 16000),
  filterWidth: clamp(num(x?.filterWidth, 10), 0.5, 10),
  gain: clamp(num(x?.gain, -15), -36, 24),
  mix: clamp(num(x?.mix, 0.5), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['body', LISTS.body],
  'freq',
  'fine',
  'decay',
  'material',
  'inharmonic',
  'ratio',
  'hit',
  'listenL',
  'listenR',
  'brightness',
  'bleed',
  'filterFreq',
  'filterWidth',
  'gain',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('freq', 'Corpus tune', 20, 4000, 'Hz', true),
  kp('decay', 'Corpus decay', 0, 1, '', false),
  kp('material', 'Corpus material', 0, 1, '', false),
  kp('hit', 'Corpus hit', 0, 1, '', false),
  kp('brightness', 'Corpus brightness', -1, 1, '', false),
  kp('inharmonic', 'Corpus inharmonics', -1, 1, '', false),
  kp('mix', 'Corpus dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Marimba Body', { body: 'marimba', freq: 440, decay: 0.45, material: 0.7, mix: 0.6 }],
  ['Steel Plate', { body: 'plate', freq: 180, decay: 0.7, material: 0.05 }],
  ['Tuned String', { body: 'string', freq: 110, decay: 0.6, hit: 0.15 }],
  ['Drum Membrane', { body: 'membrane', freq: 90, decay: 0.35, mix: 0.7 }],
  ['Hollow Tube', { body: 'tube', freq: 330, decay: 0.5 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'corpus',
  about: 'Makes the sound ring like a physical body: a beam, a marimba bar, a string, a membrane, a plate, a pipe or a tube. Tune it to a note, then set its decay, material and where it is struck.',
  kind: {
    code: 27, name: 'Corpus', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
