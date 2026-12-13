// Synth (kind synthParams): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  cutoff: [20, 20000],
  resonance: [0, 0.98],
  filterEnv: [-8, 8],
  mix: [0, 1],
  sub: [0, 1],
  cents: [-100, 100],
  'amp.attack': [0.1, 10000],
  'amp.decay': [1, 20000],
  'amp.sustain': [0, 1],
  'amp.release': [1, 20000],
  'filter.attack': [0.1, 10000],
  'filter.decay': [1, 20000],
  gain: [-48, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  cutoff: clamp(num(x?.cutoff, 2400), 20, 20000),
  resonance: clamp(num(x?.resonance, 0.2), 0, 0.98),
  filterEnv: clamp(num(x?.filterEnv, 2), -8, 8),
  mix: clamp(num(x?.mix, 0.5), 0, 1),
  sub: clamp(num(x?.sub, 0), 0, 1),
  cents: clamp(num(x?.cents, 7), -100, 100),
  amp: {
    attack: clamp(num(x?.amp?.attack, 3), 0.1, 10000),
    decay: clamp(num(x?.amp?.decay, 300), 1, 20000),
    sustain: clamp(num(x?.amp?.sustain, 0.7), 0, 1),
    release: clamp(num(x?.amp?.release, 250), 1, 20000),
  },
  filter: {
    attack: clamp(num(x?.filter?.attack, 2), 0.1, 10000),
    decay: clamp(num(x?.filter?.decay, 400), 1, 20000),
  },
  gain: clamp(num(x?.gain, -12), -48, 12),
  on: x?.on !== false,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'cutoff',
  'resonance',
  'filterEnv',
  'mix',
  'sub',
  'cents',
  'amp.attack',
  'amp.decay',
  'amp.sustain',
  'amp.release',
  'filter.attack',
  'filter.decay',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('cutoff', 'Synth cutoff', 20, 20000, 'Hz', true),
  kp('resonance', 'Synth resonance', 0, 0.98, '', false),
  kp('filterEnv', 'Synth filter envelope', -8, 8, 'oct', false),
  kp('mix', 'Synth osc 2', 0, 1, '', false),
  kp('sub', 'Synth sub', 0, 1, '', false),
  kp('cents', 'Synth detune', -100, 100, 'ct', false),
  kp('amp.attack', 'Synth amp attack', 0.1, 10000, 'ms', true),
  kp('amp.decay', 'Synth amp decay', 1, 20000, 'ms', true),
  kp('amp.sustain', 'Synth amp sustain', 0, 1, '', false),
  kp('amp.release', 'Synth amp release', 1, 20000, 'ms', true),
  kp('filter.attack', 'Synth filter attack', 0.1, 10000, 'ms', true),
  kp('filter.decay', 'Synth filter decay', 1, 20000, 'ms', true),
  kp('gain', 'Synth volume', -48, 12, 'dB', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'synthParams',
  about: 'The built-in synth: two band-limited oscillators and a sub, a resonant low pass with its own envelope, and sixteen voices. Its presets cover basses, pads, leads, plucks and keys.',
  kind: {
    code: 96, name: 'Synth', role: 'instrument', settings: (x) => settingsOf(x),
    layout, params,
  },
};
