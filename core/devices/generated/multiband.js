// Multiband (kind multiband): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  lowFreq: [30, 2000],
  highFreq: [400, 16000],
  amount: [0, 1],
  output: [-24, 24],
  lowAbove: [-60, 0],
  lowRatio: [1, 100],
  lowBelow: [-80, 0],
  lowUp: [1, 10],
  lowAttack: [0.1, 300],
  lowRelease: [5, 3000],
  lowGain: [-24, 24],
  midAbove: [-60, 0],
  midRatio: [1, 100],
  midBelow: [-80, 0],
  midUp: [1, 10],
  midAttack: [0.1, 300],
  midRelease: [5, 3000],
  midGain: [-24, 24],
  highAbove: [-60, 0],
  highRatio: [1, 100],
  highBelow: [-80, 0],
  highUp: [1, 10],
  highAttack: [0.1, 300],
  highRelease: [5, 3000],
  highGain: [-24, 24],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  lowFreq: clamp(num(x?.lowFreq, 200), 30, 2000),
  highFreq: clamp(num(x?.highFreq, 2500), 400, 16000),
  amount: clamp(num(x?.amount, 1), 0, 1),
  output: clamp(num(x?.output, 0), -24, 24),
  lowAbove: clamp(num(x?.lowAbove, -18), -60, 0),
  lowRatio: clamp(num(x?.lowRatio, 3), 1, 100),
  lowBelow: clamp(num(x?.lowBelow, -40), -80, 0),
  lowUp: clamp(num(x?.lowUp, 1), 1, 10),
  lowAttack: clamp(num(x?.lowAttack, 20), 0.1, 300),
  lowRelease: clamp(num(x?.lowRelease, 150), 5, 3000),
  lowGain: clamp(num(x?.lowGain, 0), -24, 24),
  midAbove: clamp(num(x?.midAbove, -18), -60, 0),
  midRatio: clamp(num(x?.midRatio, 3), 1, 100),
  midBelow: clamp(num(x?.midBelow, -40), -80, 0),
  midUp: clamp(num(x?.midUp, 1), 1, 10),
  midAttack: clamp(num(x?.midAttack, 10), 0.1, 300),
  midRelease: clamp(num(x?.midRelease, 100), 5, 3000),
  midGain: clamp(num(x?.midGain, 0), -24, 24),
  highAbove: clamp(num(x?.highAbove, -18), -60, 0),
  highRatio: clamp(num(x?.highRatio, 3), 1, 100),
  highBelow: clamp(num(x?.highBelow, -40), -80, 0),
  highUp: clamp(num(x?.highUp, 1), 1, 10),
  highAttack: clamp(num(x?.highAttack, 5), 0.1, 300),
  highRelease: clamp(num(x?.highRelease, 80), 5, 3000),
  highGain: clamp(num(x?.highGain, 0), -24, 24),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'lowFreq',
  'highFreq',
  'amount',
  'output',
  'lowAbove',
  'lowRatio',
  'lowBelow',
  'lowUp',
  'lowAttack',
  'lowRelease',
  'lowGain',
  'midAbove',
  'midRatio',
  'midBelow',
  'midUp',
  'midAttack',
  'midRelease',
  'midGain',
  'highAbove',
  'highRatio',
  'highBelow',
  'highUp',
  'highAttack',
  'highRelease',
  'highGain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('lowFreq', 'Multiband low crossover', 30, 2000, 'Hz', true),
  kp('highFreq', 'Multiband high crossover', 400, 16000, 'Hz', true),
  kp('amount', 'Multiband amount', 0, 1, '', false),
  kp('lowGain', 'Multiband low gain', -24, 24, 'dB', false),
  kp('midGain', 'Multiband mid gain', -24, 24, 'dB', false),
  kp('highGain', 'Multiband high gain', -24, 24, 'dB', false),
  kp('output', 'Multiband output', -24, 24, 'dB', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'multiband',
  about: 'Multiband dynamics: three bands, each turned down above one threshold and brought up below another. Amount scales it all, from subtle to the heavy squashed sound often used on electronic music. Set where the bands split.',
  kind: {
    code: 11, name: 'Multiband', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
