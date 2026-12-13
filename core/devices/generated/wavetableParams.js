// Wavetable (kind wavetableParams): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  'osc.0.position': [0, 1],
  'osc.1.position': [0, 1],
  'osc.0.level': [0, 1],
  'osc.1.level': [0, 1],
  'osc.0.detune': [0, 1],
  sub: [0, 1],
  noise: [0, 1],
  'filter.0.cutoff': [20, 20000],
  'filter.0.resonance': [0, 1],
  'filter.0.env': [-8, 8],
  'filter.0.drive': [0, 24],
  'filter.1.cutoff': [20, 20000],
  'filter.1.resonance': [0, 1],
  'env.0.attack': [0.1, 10000],
  'env.0.decay': [1, 20000],
  'env.0.sustain': [0, 1],
  'env.0.release': [1, 20000],
  'lfo.0.rate': [0.01, 40],
  'lfo.1.rate': [0.01, 40],
  'mods.0.amount': [-1, 1],
  'mods.1.amount': [-1, 1],
  gain: [-48, 12],
};

// Entry i of a saved list (nothing when it isn't one).
const at = (list, i) => (Array.isArray(list) ? list[i] : undefined);

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  osc: [
    {
      position: clamp(num(at(x?.osc, 0)?.position, 0), 0, 1),
      level: clamp(num(at(x?.osc, 0)?.level, 0.8), 0, 1),
      detune: clamp(num(at(x?.osc, 0)?.detune, 0.25), 0, 1),
    },
    {
      position: clamp(num(at(x?.osc, 1)?.position, 0.5), 0, 1),
      level: clamp(num(at(x?.osc, 1)?.level, 0.8), 0, 1),
    },
  ],
  sub: clamp(num(x?.sub, 0), 0, 1),
  noise: clamp(num(x?.noise, 0), 0, 1),
  filter: [
    {
      cutoff: clamp(num(at(x?.filter, 0)?.cutoff, 4000), 20, 20000),
      resonance: clamp(num(at(x?.filter, 0)?.resonance, 0.2), 0, 1),
      env: clamp(num(at(x?.filter, 0)?.env, 2), -8, 8),
      drive: clamp(num(at(x?.filter, 0)?.drive, 0), 0, 24),
    },
    {
      cutoff: clamp(num(at(x?.filter, 1)?.cutoff, 200), 20, 20000),
      resonance: clamp(num(at(x?.filter, 1)?.resonance, 0.2), 0, 1),
    },
  ],
  env: [
    {
      attack: clamp(num(at(x?.env, 0)?.attack, 2), 0.1, 10000),
      decay: clamp(num(at(x?.env, 0)?.decay, 400), 1, 20000),
      sustain: clamp(num(at(x?.env, 0)?.sustain, 0.8), 0, 1),
      release: clamp(num(at(x?.env, 0)?.release, 300), 1, 20000),
    },
  ],
  lfo: [
    {
      rate: clamp(num(at(x?.lfo, 0)?.rate, 2), 0.01, 40),
    },
    {
      rate: clamp(num(at(x?.lfo, 1)?.rate, 0.3), 0.01, 40),
    },
  ],
  mods: [
    {
      amount: clamp(num(at(x?.mods, 0)?.amount, 0), -1, 1),
    },
    {
      amount: clamp(num(at(x?.mods, 1)?.amount, 0), -1, 1),
    },
  ],
  gain: clamp(num(x?.gain, -12), -48, 12),
  on: x?.on !== false,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'osc.0.position',
  'osc.1.position',
  'osc.0.level',
  'osc.1.level',
  'osc.0.detune',
  'sub',
  'noise',
  'filter.0.cutoff',
  'filter.0.resonance',
  'filter.0.env',
  'filter.0.drive',
  'filter.1.cutoff',
  'filter.1.resonance',
  'env.0.attack',
  'env.0.decay',
  'env.0.sustain',
  'env.0.release',
  'lfo.0.rate',
  'lfo.1.rate',
  'mods.0.amount',
  'mods.1.amount',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('osc.0.position', 'Wavetable osc 1 position', 0, 1, '', false),
  kp('osc.1.position', 'Wavetable osc 2 position', 0, 1, '', false),
  kp('osc.0.level', 'Wavetable osc 1 level', 0, 1, '', false),
  kp('osc.1.level', 'Wavetable osc 2 level', 0, 1, '', false),
  kp('osc.0.detune', 'Wavetable unison detune', 0, 1, '', false),
  kp('sub', 'Wavetable sub', 0, 1, '', false),
  kp('noise', 'Wavetable noise', 0, 1, '', false),
  kp('filter.0.cutoff', 'Wavetable filter 1 cutoff', 20, 20000, 'Hz', true),
  kp('filter.0.resonance', 'Wavetable filter 1 resonance', 0, 1, '', false),
  kp('filter.0.env', 'Wavetable filter 1 envelope', -8, 8, 'oct', false),
  kp('filter.0.drive', 'Wavetable filter 1 drive', 0, 24, 'dB', false),
  kp('filter.1.cutoff', 'Wavetable filter 2 cutoff', 20, 20000, 'Hz', true),
  kp('filter.1.resonance', 'Wavetable filter 2 resonance', 0, 1, '', false),
  kp('env.0.attack', 'Wavetable amp attack', 0.1, 10000, 'ms', true),
  kp('env.0.decay', 'Wavetable amp decay', 1, 20000, 'ms', true),
  kp('env.0.sustain', 'Wavetable amp sustain', 0, 1, '', false),
  kp('env.0.release', 'Wavetable amp release', 1, 20000, 'ms', true),
  kp('lfo.0.rate', 'Wavetable LFO 1 rate', 0.01, 40, 'Hz', true),
  kp('lfo.1.rate', 'Wavetable LFO 2 rate', 0.01, 40, 'Hz', true),
  kp('mods.0.amount', 'Wavetable mod 1 amount', -1, 1, '', false),
  kp('mods.1.amount', 'Wavetable mod 2 amount', -1, 1, '', false),
  kp('gain', 'Wavetable volume', -48, 12, 'dB', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'wavetableParams',
  about: 'Two wavetable oscillators (built-in tables or a sample of your own), a sub and noise, with unison for width, into two filters. Moving the position through a table changes the tone over time.',
  kind: {
    code: 98, name: 'Wavetable', role: 'instrument', settings: (x) => settingsOf(x),
    layout, params,
  },
};
