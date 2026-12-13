// Pitch Hack (kind pitchHack): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  beats: [0.03125, 4],
  ms: [10, 2000],
  transpose: [-36, 36],
  interval: [-24, 24],
  random: [0, 1],
  reverse: [0, 1],
  feedback: [0, 0.95],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  sync: x?.sync !== false,
  beats: clamp(num(x?.beats, 0.5), 0.03125, 4),
  ms: clamp(num(x?.ms, 250), 10, 2000),
  transpose: clamp(num(x?.transpose, 0), -36, 36),
  interval: clamp(num(x?.interval, 12), -24, 24),
  random: clamp(num(x?.random, 0), 0, 1),
  reverse: clamp(num(x?.reverse, 0), 0, 1),
  feedback: clamp(num(x?.feedback, 0.3), 0, 0.95),
  mix: clamp(num(x?.mix, 0.5), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'sync',
  'beats',
  'ms',
  'transpose',
  'interval',
  'random',
  'reverse',
  'feedback',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('transpose', 'Pitch Hack transpose', -36, 36, 'st', false),
  kp('interval', 'Pitch Hack interval', -24, 24, 'st', false),
  kp('random', 'Pitch Hack random', 0, 1, '', false),
  kp('reverse', 'Pitch Hack reverse', 0, 1, '', false),
  kp('feedback', 'Pitch Hack feedback', 0, 0.95, '', false),
  kp('mix', 'Pitch Hack dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Octave Scatter', { random: 0.5, interval: 12, feedback: 0.5 }],
  ['Backwards Echo', { reverse: 1, beats: 0.75 }],
  ['Fifth Climb', { transpose: 7, feedback: 0.6 }],
  ['Glitch Grains', { sync: true, beats: 0.125, random: 0.7, reverse: 0.4, interval: -12 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'pitch-hack', heard: { mix: 1, sync: false, ms: 2000 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'pitchHack',
  about: 'A delay whose echoes are cut into grains and transposed. Random sometimes jumps an echo by an interval, and Reverse sometimes plays one backwards. Feedback turns a single note into a rising or falling trail.',
  kind: {
    code: 73, name: 'Pitch Hack', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
