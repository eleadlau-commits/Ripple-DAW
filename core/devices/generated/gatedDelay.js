// Gated Delay (kind gatedDelay): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  beats: [0.015625, 8],
  ms: [1, 2500],
  feedback: [0, 0.95],
  mix: [0, 1],
  steps: [1, 16],
  rate: [0.03125, 4],
  pattern: [0, 65535],
  fade: [0.5, 50],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  sync: x?.sync !== false,
  beats: clamp(num(x?.beats, 0.75), 0.015625, 8),
  ms: clamp(num(x?.ms, 300), 1, 2500),
  feedback: clamp(num(x?.feedback, 0.5), 0, 0.95),
  mix: clamp(num(x?.mix, 0.5), 0, 1),
  steps: clamp(Math.round(num(x?.steps, 16)), 1, 16),
  rate: clamp(num(x?.rate, 0.25), 0.03125, 4),
  pattern: clamp(Math.round(num(x?.pattern, 5193)), 0, 65535),
  fade: clamp(num(x?.fade, 3), 0.5, 50),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'sync',
  'beats',
  'ms',
  'feedback',
  'mix',
  'steps',
  'rate',
  'pattern',
  'fade',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('feedback', 'Gated Delay feedback', 0, 0.95, '', false),
  kp('mix', 'Gated Delay dry/wet', 0, 1, '', false),
  kp('fade', 'Gated Delay fade', 0.5, 50, 'ms', true),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Off-Beat Throws', { pattern: 17476, beats: 0.75, feedback: 0.55 }],
  ['Snare Catcher', { pattern: 4112, beats: 0.5, feedback: 0.4 }],
  ['Stutter Trail', { pattern: 65535, rate: 0.125, steps: 8, beats: 0.25, feedback: 0.7 }],
  ['Sparse Dub', { pattern: 32896, beats: 1.5, feedback: 0.75, mix: 0.35 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'gated-delay', heard: { mix: 1, sync: false, ms: 2000 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'gatedDelay',
  about: 'A delay fed through a step gate. Each lit step lets the sound into the delay for that step, and the echoes then ring on through feedback. Use it for rhythmic echoes that follow a pattern you set.',
  kind: {
    code: 74, name: 'Gated Delay', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
