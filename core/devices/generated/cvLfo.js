// CV LFO (kind cvLfo): generated from its manifest (ripple_engine::kinds) by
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
  level: [0, 10],
  cvOffset: [-10, 10],
  out: [0, 32],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  wave: pick(LISTS.wave, x?.wave, 'sine'),
  sync: !!x?.sync,
  rate: clamp(num(x?.rate, 1), 0.01, 40),
  beats: clamp(num(x?.beats, 1), 0.0625, 64),
  amount: clamp(num(x?.amount, 1), 0, 1),
  offset: clamp(num(x?.offset, 0), 0, 1),
  jitter: clamp(num(x?.jitter, 0), 0, 1),
  smooth: clamp(num(x?.smooth, 0), 0, 1),
  invert: !!x?.invert,
  level: clamp(num(x?.level, 5), 0, 10),
  cvOffset: clamp(num(x?.cvOffset, 0), -10, 10),
  bipolar: x?.bipolar !== false,
  out: clamp(Math.round(num(x?.out, 0)), 0, 32),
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
  'level',
  'cvOffset',
  'bipolar',
  'out',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('rate', 'CV LFO rate', 0.01, 40, 'Hz', true),
  kp('amount', 'CV LFO amount', 0, 1, '', false),
  kp('offset', 'CV LFO phase', 0, 1, '', false),
  kp('jitter', 'CV LFO jitter', 0, 1, '', false),
  kp('smooth', 'CV LFO smooth', 0, 1, '', false),
  kp('level', 'CV LFO level', 0, 10, 'V', false),
  kp('cvOffset', 'CV LFO offset', -10, 10, 'V', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Slow Sine', { wave: 'sine', rate: 0.2, level: 5, out: 3 }],
  ['Synced Triangle', { wave: 'triangle', sync: true, beats: 4, level: 5, bipolar: false, out: 3 }],
  ['Sample and Hold', { wave: 'random', sync: true, beats: 0.25, level: 3, out: 3 }],
  ['Drifting Random', { wave: 'smooth', rate: 0.5, jitter: 0.5, smooth: 0.3, level: 2, out: 3 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'cv-lfo' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'cvLfo',
  about: 'An LFO sent to an interface output as a control voltage, to move a modular synth. It runs free in hertz or on the song’s beat, with seven waves, a level and an offset. Its value can also move mapped controls. Desktop app only.',
  kind: {
    code: 114, name: 'CV LFO', role: 'audio', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  presets,
  check,
};
