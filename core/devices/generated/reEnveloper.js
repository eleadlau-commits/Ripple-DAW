// Re-Enveloper (kind reEnveloper): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  low: [30, 2000],
  high: [375, 16000],
  attack: [0.1, 200],
  release: [5, 2000],
  sensitivity: [20, 2000],
  lowAmount: [-1, 1],
  midAmount: [-1, 1],
  highAmount: [-1, 1],
  lowGain: [-24, 24],
  midGain: [-24, 24],
  highGain: [-24, 24],
  output: [-24, 24],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  low: clamp(num(x?.low, 250), 30, 2000),
  high: clamp(num(x?.high, 2500), 375, 16000),
  attack: clamp(num(x?.attack, 2), 0.1, 200),
  release: clamp(num(x?.release, 60), 5, 2000),
  sensitivity: clamp(num(x?.sensitivity, 300), 20, 2000),
  lowAmount: clamp(num(x?.lowAmount, 0), -1, 1),
  midAmount: clamp(num(x?.midAmount, 0), -1, 1),
  highAmount: clamp(num(x?.highAmount, 0), -1, 1),
  lowGain: clamp(num(x?.lowGain, 0), -24, 24),
  midGain: clamp(num(x?.midGain, 0), -24, 24),
  highGain: clamp(num(x?.highGain, 0), -24, 24),
  output: clamp(num(x?.output, 0), -24, 24),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'low',
  'high',
  'attack',
  'release',
  'sensitivity',
  'lowAmount',
  'midAmount',
  'highAmount',
  'lowGain',
  'midGain',
  'highGain',
  'output',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('lowAmount', 'Re-Enveloper low E/C', -1, 1, '', false),
  kp('midAmount', 'Re-Enveloper mid E/C', -1, 1, '', false),
  kp('highAmount', 'Re-Enveloper high E/C', -1, 1, '', false),
  kp('lowGain', 'Re-Enveloper low gain', -24, 24, 'dB', false),
  kp('midGain', 'Re-Enveloper mid gain', -24, 24, 'dB', false),
  kp('highGain', 'Re-Enveloper high gain', -24, 24, 'dB', false),
  kp('output', 'Re-Enveloper output', -24, 24, 'dB', false),
  kp('mix', 'Re-Enveloper dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Punchy Drums', { lowAmount: 0.6, midAmount: 0.4, highAmount: 0.2 }],
  ['Tame Room', { lowAmount: 0.3, midAmount: 0.5, highAmount: 0.6, release: 40 }],
  ['Long Sustain', { lowAmount: -0.5, midAmount: -0.6, highAmount: -0.4 }],
  ['Click Kill', { highAmount: -0.8, highGain: -2 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 're-enveloper', heard: { output: -24 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'reEnveloper',
  about: 'Reshapes the envelopes of three frequency bands on their own. Turn a band’s E/C above 0 to sharpen its attacks and shorten its tails; below 0 softens them and lets them ring longer. Attack, Release and Sensitivity set how it follows the sound.',
  kind: {
    code: 72, name: 'Re-Enveloper', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
