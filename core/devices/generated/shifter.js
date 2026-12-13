// Shifter (kind shifter): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  mode: ['pitch', 'frequency', 'ring'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  pitch: [-24, 24],
  fine: [-50, 50],
  window: [10, 100],
  freq: [-5000, 5000],
  feedback: [0, 0.95],
  lfoAmount: [0, 1],
  lfoRate: [0.01, 20],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  mode: pick(LISTS.mode, x?.mode, 'pitch'),
  pitch: clamp(num(x?.pitch, 7), -24, 24),
  fine: clamp(num(x?.fine, 0), -50, 50),
  window: clamp(num(x?.window, 50), 10, 100),
  freq: clamp(num(x?.freq, 100), -5000, 5000),
  wide: !!x?.wide,
  feedback: clamp(num(x?.feedback, 0), 0, 0.95),
  lfoAmount: clamp(num(x?.lfoAmount, 0), 0, 1),
  lfoRate: clamp(num(x?.lfoRate, 0.5), 0.01, 20),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['mode', LISTS.mode],
  'pitch',
  'fine',
  'window',
  'freq',
  'wide',
  'feedback',
  'lfoAmount',
  'lfoRate',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('pitch', 'Shifter pitch', -24, 24, 'st', false),
  kp('freq', 'Shifter frequency', -5000, 5000, 'Hz', false),
  kp('mix', 'Shifter dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Octave Up', { mode: 'pitch', pitch: 12, mix: 0.5 }],
  ['Fifth Below', { mode: 'pitch', pitch: -7, mix: 0.4 }],
  ['Barber Pole', { mode: 'frequency', freq: 2, feedback: 0.6, mix: 0.5 }],
  ['Ring Bells', { mode: 'ring', freq: 440, lfoAmount: 0.2, lfoRate: 0.3, mix: 0.6 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'shifter',
  about: 'Shifts pitch, frequency or ring modulates. Pitch mode transposes up to two octaves; Frequency mode moves every partial by the same hertz, for metallic sounds. Feedback and an LFO add motion.',
  kind: {
    code: 19, name: 'Shifter', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
