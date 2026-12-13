// LFO (kind lfo): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  wave: ['sine', 'triangle', 'sawUp', 'sawDown', 'square', 'random', 'smooth'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  rate: [0.01, 40],
  beats: [0.0625, 64],
  amount: [0, 1],
  offset: [0, 1],
  jitter: [0, 1],
  smooth: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  wave: pick(LISTS.wave, x?.wave, 'sine'),
  sync: !!x?.sync,
  rate: clamp(num(x?.rate, 1), 0.01, 40),
  beats: clamp(num(x?.beats, 1), 0.0625, 64),
  amount: clamp(num(x?.amount, 1), 0, 1),
  offset: clamp(num(x?.offset, 0), 0, 1),
  jitter: clamp(num(x?.jitter, 0), 0, 1),
  smooth: clamp(num(x?.smooth, 0), 0, 1),
  invert: !!x?.invert,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['wave', LISTS.wave],
  'sync',
  'rate',
  'beats',
  'amount',
  'offset',
  'jitter',
  'smooth',
  'invert',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('rate', 'LFO rate', 0.01, 40, 'Hz', true),
  kp('amount', 'LFO amount', 0, 1, '', false),
  kp('offset', 'LFO offset', 0, 1, '', false),
  kp('jitter', 'LFO jitter', 0, 1, '', false),
  kp('smooth', 'LFO smooth', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Slow Sine', { wave: 'sine', rate: 0.25, amount: 1 }],
  ['Eighth Square', { wave: 'square', sync: true, beats: 0.5, amount: 0.8 }],
  ['Random Steps', { wave: 'random', sync: true, beats: 0.25, smooth: 0.2 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'lfo',
  about: 'An LFO that moves other controls. Pick a wave, a rate (free or on the beat) and an amount, then map it to any parameter on the track or a plug-in’s. Jitter and Smooth roughen or soften it.',
  kind: {
    code: 84, name: 'LFO', role: 'audio', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  presets,
};
