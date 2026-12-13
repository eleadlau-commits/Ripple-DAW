// CV Envelope Follower (kind cvEnvFollower): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  gain: [-24, 24],
  rise: [0.1, 1000],
  fall: [1, 5000],
  amount: [0, 1],
  level: [0, 10],
  cvOffset: [-10, 10],
  out: [0, 32],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  gain: clamp(num(x?.gain, 0), -24, 24),
  rise: clamp(num(x?.rise, 10), 0.1, 1000),
  fall: clamp(num(x?.fall, 200), 1, 5000),
  amount: clamp(num(x?.amount, 1), 0, 1),
  invert: !!x?.invert,
  level: clamp(num(x?.level, 5), 0, 10),
  cvOffset: clamp(num(x?.cvOffset, 0), -10, 10),
  out: clamp(Math.round(num(x?.out, 0)), 0, 32),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'gain',
  'rise',
  'fall',
  'amount',
  'invert',
  'level',
  'cvOffset',
  'out',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('gain', 'CV Envelope Follower gain', -24, 24, 'dB', false),
  kp('rise', 'CV Envelope Follower rise', 0.1, 1000, 'ms', true),
  kp('fall', 'CV Envelope Follower fall', 1, 5000, 'ms', true),
  kp('level', 'CV Envelope Follower level', 0, 10, 'V', false),
  kp('cvOffset', 'CV Envelope Follower offset', -10, 10, 'V', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Drum Follower', { rise: 1, fall: 80, gain: 6, out: 3 }],
  ['Slow Swell', { rise: 300, fall: 1500, out: 3 }],
  ['Ducking CV', { invert: true, rise: 5, fall: 250, out: 3 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'cv-follower' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'cvEnvFollower',
  about: 'Follows how loud the track is and sends it to an interface output as a control voltage. Rise and Fall set how quickly it follows. The sound passes on untouched, and the value can also move mapped controls. Desktop app only.',
  kind: {
    code: 116, name: 'CV Envelope Follower', role: 'audio', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  presets,
  check,
};
