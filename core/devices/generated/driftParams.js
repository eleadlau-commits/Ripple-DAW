// Drift (kind driftParams): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  shape: [0, 1],
  detune: [-12, 12],
  level1: [0, 1],
  level2: [0, 1],
  noise: [0, 1],
  cutoff: [20, 20000],
  resonance: [0, 1],
  hp: [10, 2000],
  envAmount: [-1, 1],
  drift: [0, 1],
  lfoRate: [0.01, 40],
  lfoAmount: [0, 1],
  modAmount: [-1, 1],
  'amp.attack': [0.1, 10000],
  'amp.decay': [1, 20000],
  'amp.sustain': [0, 1],
  'amp.release': [1, 20000],
  glide: [0, 5000],
  spread: [0, 1],
  gain: [-60, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  shape: clamp(num(x?.shape, 0), 0, 1),
  detune: clamp(num(x?.detune, 0.07), -12, 12),
  level1: clamp(num(x?.level1, 0.8), 0, 1),
  level2: clamp(num(x?.level2, 0.5), 0, 1),
  noise: clamp(num(x?.noise, 0), 0, 1),
  cutoff: clamp(num(x?.cutoff, 2400), 20, 20000),
  resonance: clamp(num(x?.resonance, 0.2), 0, 1),
  hp: clamp(num(x?.hp, 10), 10, 2000),
  envAmount: clamp(num(x?.envAmount, 0.3), -1, 1),
  drift: clamp(num(x?.drift, 0.3), 0, 1),
  lfoRate: clamp(num(x?.lfoRate, 2), 0.01, 40),
  lfoAmount: clamp(num(x?.lfoAmount, 0), 0, 1),
  modAmount: clamp(num(x?.modAmount, 0), -1, 1),
  amp: {
    attack: clamp(num(x?.amp?.attack, 2), 0.1, 10000),
    decay: clamp(num(x?.amp?.decay, 600), 1, 20000),
    sustain: clamp(num(x?.amp?.sustain, 0.7), 0, 1),
    release: clamp(num(x?.amp?.release, 250), 1, 20000),
  },
  glide: clamp(num(x?.glide, 0), 0, 5000),
  spread: clamp(num(x?.spread, 0.5), 0, 1),
  gain: clamp(num(x?.gain, -12), -60, 12),
  on: x?.on !== false,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'shape',
  'detune',
  'level1',
  'level2',
  'noise',
  'cutoff',
  'resonance',
  'hp',
  'envAmount',
  'drift',
  'lfoRate',
  'lfoAmount',
  'modAmount',
  'amp.attack',
  'amp.decay',
  'amp.sustain',
  'amp.release',
  'glide',
  'spread',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('shape', 'Drift shape', 0, 1, '', false),
  kp('detune', 'Drift osc 2 detune', -12, 12, 'st', false),
  kp('level1', 'Drift osc 1 level', 0, 1, '', false),
  kp('level2', 'Drift osc 2 level', 0, 1, '', false),
  kp('noise', 'Drift noise', 0, 1, '', false),
  kp('cutoff', 'Drift cutoff', 20, 20000, 'Hz', true),
  kp('resonance', 'Drift resonance', 0, 1, '', false),
  kp('hp', 'Drift high pass', 10, 2000, 'Hz', true),
  kp('envAmount', 'Drift filter envelope', -1, 1, '', false),
  kp('drift', 'Drift drift', 0, 1, '', false),
  kp('lfoRate', 'Drift LFO rate', 0.01, 40, 'Hz', true),
  kp('lfoAmount', 'Drift LFO amount', 0, 1, '', false),
  kp('modAmount', 'Drift mod amount', -1, 1, '', false),
  kp('amp.attack', 'Drift amp attack', 0.1, 10000, 'ms', true),
  kp('amp.decay', 'Drift amp decay', 1, 20000, 'ms', true),
  kp('amp.sustain', 'Drift amp sustain', 0, 1, '', false),
  kp('amp.release', 'Drift amp release', 1, 20000, 'ms', true),
  kp('glide', 'Drift glide', 0, 5000, 'ms', false),
  kp('spread', 'Drift spread', 0, 1, '', false),
  kp('gain', 'Drift volume', -60, 12, 'dB', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'driftParams',
  about: 'An analogue-style synth: a shaped oscillator, a second one and noise into a 12 or 24 dB filter that drifts a little per voice. Two envelopes, an LFO and a modulation slot. It plays poly, mono with glide or stereo.',
  kind: {
    code: 99, name: 'Drift', role: 'instrument', settings: (x) => settingsOf(x),
    layout, params,
  },
};
