// Sampler (kind samplerParams): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  transpose: [-48, 48],
  fine: [-100, 100],
  start: [0, 1],
  cutoff: [20, 20000],
  resonance: [0, 0.98],
  filterEnv: [-8, 8],
  'amp.attack': [0.1, 10000],
  'amp.decay': [1, 20000],
  'amp.sustain': [0, 1],
  'amp.release': [1, 20000],
  gain: [-48, 12],
  pan: [-1, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  transpose: clamp(Math.round(num(x?.transpose, 0)), -48, 48),
  fine: clamp(num(x?.fine, 0), -100, 100),
  start: clamp(num(x?.start, 0), 0, 1),
  cutoff: clamp(num(x?.cutoff, 8000), 20, 20000),
  resonance: clamp(num(x?.resonance, 0.2), 0, 0.98),
  filterEnv: clamp(num(x?.filterEnv, 0), -8, 8),
  amp: {
    attack: clamp(num(x?.amp?.attack, 1), 0.1, 10000),
    decay: clamp(num(x?.amp?.decay, 500), 1, 20000),
    sustain: clamp(num(x?.amp?.sustain, 1), 0, 1),
    release: clamp(num(x?.amp?.release, 200), 1, 20000),
  },
  gain: clamp(num(x?.gain, 0), -48, 12),
  pan: clamp(num(x?.pan, 0), -1, 1),
  on: x?.on !== false,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'transpose',
  'fine',
  'start',
  'cutoff',
  'resonance',
  'filterEnv',
  'amp.attack',
  'amp.decay',
  'amp.sustain',
  'amp.release',
  'gain',
  'pan',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('transpose', 'Sampler transpose', -48, 48, 'st', false),
  kp('fine', 'Sampler fine', -100, 100, 'ct', false),
  kp('start', 'Sampler start', 0, 1, '', false),
  kp('cutoff', 'Sampler cutoff', 20, 20000, 'Hz', true),
  kp('resonance', 'Sampler resonance', 0, 0.98, '', false),
  kp('filterEnv', 'Sampler filter envelope', -8, 8, 'oct', false),
  kp('amp.attack', 'Sampler amp attack', 0.1, 10000, 'ms', true),
  kp('amp.decay', 'Sampler amp decay', 1, 20000, 'ms', true),
  kp('amp.sustain', 'Sampler amp sustain', 0, 1, '', false),
  kp('amp.release', 'Sampler amp release', 1, 20000, 'ms', true),
  kp('gain', 'Sampler volume', -48, 12, 'dB', false),
  kp('pan', 'Sampler pan', -1, 1, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'samplerParams',
  about: 'Plays a sample across the keyboard. Classic mode plays it as an instrument, One-Shot plays it to the end, and Slice cuts it into up to 128 slices on the keys. It has a filter, two envelopes, a loop and warp.',
  kind: {
    code: 97, name: 'Sampler', role: 'instrument', settings: (x) => settingsOf(x),
    layout, params,
  },
};
