// Envelope Follower (kind envFollower): generated from its manifest (ripple_engine::kinds) by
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
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  gain: clamp(num(x?.gain, 0), -24, 24),
  rise: clamp(num(x?.rise, 10), 0.1, 1000),
  fall: clamp(num(x?.fall, 200), 1, 5000),
  amount: clamp(num(x?.amount, 1), 0, 1),
  invert: !!x?.invert,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'gain',
  'rise',
  'fall',
  'amount',
  'invert',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('gain', 'Envelope Follower gain', -24, 24, 'dB', false),
  kp('rise', 'Envelope Follower rise', 0.1, 1000, 'ms', true),
  kp('fall', 'Envelope Follower fall', 1, 5000, 'ms', true),
  kp('amount', 'Envelope Follower amount', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Fast Follow', { rise: 3, fall: 80, gain: 6 }],
  ['Ducking Follow', { rise: 5, fall: 250, invert: true }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'envFollower',
  about: 'Follows how loud the sound is and uses that to move other controls, such as opening a filter as a part gets louder. Rise and Fall set how quickly it follows. The sound passes through unchanged.',
  kind: {
    code: 85, name: 'Envelope Follower', role: 'audio', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  presets,
};
