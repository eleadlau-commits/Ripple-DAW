// Auto Shift (kind autoShift): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  scale: ['chromatic', 'major', 'minor', 'harmonicMinor', 'melodicMinor', 'dorian', 'phrygian', 'lydian', 'mixolydian', 'majorPentatonic', 'minorPentatonic', 'blues'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  root: [0, 11],
  retune: [0, 500],
  amount: [0, 1],
  semis: [-12, 12],
  cents: [-50, 50],
  vibrato: [0, 1],
  vibratoRate: [0.5, 12],
  low: [50, 500],
  high: [105, 1500],
  mix: [0, 1],
  formant: [-12, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  root: clamp(Math.round(num(x?.root, 0)), 0, 11),
  scale: pick(LISTS.scale, x?.scale, 'chromatic'),
  retune: clamp(num(x?.retune, 20), 0, 500),
  amount: clamp(num(x?.amount, 1), 0, 1),
  semis: clamp(Math.round(num(x?.semis, 0)), -12, 12),
  cents: clamp(num(x?.cents, 0), -50, 50),
  vibrato: clamp(num(x?.vibrato, 0), 0, 1),
  vibratoRate: clamp(num(x?.vibratoRate, 5.5), 0.5, 12),
  low: clamp(num(x?.low, 70), 50, 500),
  high: clamp(num(x?.high, 1000), 105, 1500),
  mix: clamp(num(x?.mix, 1), 0, 1),
  midi: !!x?.midi,
  formant: clamp(num(x?.formant, 0), -12, 12),
  keep: !!x?.keep,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'root',
  ['scale', LISTS.scale],
  'retune',
  'amount',
  'semis',
  'cents',
  'vibrato',
  'vibratoRate',
  'low',
  'high',
  'mix',
  'midi',
  'formant',
  'keep',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('amount', 'Auto Shift amount', 0, 1, '', false),
  kp('retune', 'Auto Shift retune', 0, 500, 'ms', false),
  kp('semis', 'Auto Shift transpose', -12, 12, 'st', false),
  kp('vibrato', 'Auto Shift vibrato', 0, 1, 'st', false),
  kp('mix', 'Auto Shift dry/wet', 0, 1, '', false),
  kp('formant', 'Auto Shift formant', -12, 12, 'st', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Hard Tune', { retune: 0, scale: 'major' }],
  ['Natural Correction', { retune: 80, amount: 0.8, scale: 'chromatic' }],
  ['Minor Robot', { retune: 0, scale: 'minorPentatonic', root: 9 }],
  ['Octave Down Voice', { semis: -12, amount: 0.5 }],
  ['Wide Vibrato', { retune: 40, vibrato: 0.5, vibratoRate: 5 }],
  ['Natural Octave Down', { semis: -12, keep: true }],
  ['Played Harmony', { midi: true, retune: 0 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'auto-shift' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'autoShift',
  about: 'Pitch correction for voices and lead lines. It follows the pitch, finds the nearest note of a scale and moves the sound there, at once for the hard stepped effect or over a retune time. It can follow the notes held on another track instead of a scale, and Formant keeps the voice’s character when it moves.',
  kind: {
    code: 90, name: 'Auto Shift', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
