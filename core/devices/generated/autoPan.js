// Auto Pan (kind autoPan): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  shape: ['sine', 'triangle', 'sawUp', 'sawDown', 'square', 'random'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  amount: [0, 1],
  rate: [0.01, 40],
  beats: [0.03125, 16],
  phase: [0, 360],
  offset: [0, 360],
  push: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  amount: clamp(num(x?.amount, 0.5), 0, 1),
  shape: pick(LISTS.shape, x?.shape, 'sine'),
  sync: x?.sync !== false,
  rate: clamp(num(x?.rate, 1), 0.01, 40),
  beats: clamp(num(x?.beats, 1), 0.03125, 16),
  phase: clamp(num(x?.phase, 180), 0, 360),
  offset: clamp(num(x?.offset, 0), 0, 360),
  push: clamp(num(x?.push, 0), 0, 1),
  invert: !!x?.invert,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'amount',
  ['shape', LISTS.shape],
  'sync',
  'rate',
  'beats',
  'phase',
  'offset',
  'push',
  'invert',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('amount', 'Auto Pan amount', 0, 1, '', false),
  kp('rate', 'Auto Pan rate', 0.01, 40, 'Hz', true),
  kp('phase', 'Auto Pan phase', 0, 360, '°', false),
  kp('offset', 'Auto Pan offset', 0, 360, '°', false),
  kp('push', 'Auto Pan shape', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Eighth Note Pan', { beats: 0.5, amount: 0.8 }],
  ['Slow Wide Pan', { sync: false, rate: 0.25, amount: 1 }],
  ['Tremolo Sixteenths', { beats: 0.25, phase: 0, shape: 'square', push: 0.3, amount: 0.7 }],
  ['Random Pan', { beats: 0.25, shape: 'random', amount: 0.6 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'autopan', heard: { amount: 1, sync: false, rate: 0.01, offset: 270, phase: 0 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'autoPan',
  about: 'Moves the sound between left and right with two LFOs, one for each side. Amount sets how deep it goes, and Sync puts the rate on the song’s beat. Phase sets how far apart the two sides move: at 0 both move together, which makes a tremolo. Push squares the wave off for a harder switch.',
  kind: {
    code: 22, name: 'Auto Pan', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
