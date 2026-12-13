// Transient Shaper (kind transientShaper): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  attack: [-1, 1],
  sustain: [-1, 1],
  speed: [1, 100],
  length: [20, 2000],
  output: [-24, 24],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  attack: clamp(num(x?.attack, 0), -1, 1),
  sustain: clamp(num(x?.sustain, 0), -1, 1),
  speed: clamp(num(x?.speed, 20), 1, 100),
  length: clamp(num(x?.length, 300), 20, 2000),
  lookahead: !!x?.lookahead,
  output: clamp(num(x?.output, 0), -24, 24),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'attack',
  'sustain',
  'speed',
  'length',
  'lookahead',
  'output',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('attack', 'Transient attack', -1, 1, '', false),
  kp('sustain', 'Transient sustain', -1, 1, '', false),
  kp('speed', 'Transient speed', 1, 100, 'ms', true),
  kp('length', 'Transient length', 20, 2000, 'ms', true),
  kp('output', 'Transient output', -24, 24, 'dB', false),
  kp('mix', 'Transient dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Punchy Drums', { attack: 0.6, sustain: -0.2 }],
  ['Tight Room', { sustain: -0.7, length: 200 }],
  ['Soft Attack', { attack: -0.6, speed: 30 }],
  ['Long Sustain', { sustain: 0.6, length: 800 }],
  ['Snap (lookahead)', { attack: 0.8, speed: 10, lookahead: true }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'transient', heard: { attack: -1, sustain: -1, output: -12 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'transientShaper',
  about: 'Makes attacks sharper or softer, and the sustain after them longer or shorter, whatever the level. A 2 ms lookahead lets it catch the very start of a hit. With a sidechain it listens to other tracks and shapes this one by their hits.',
  kind: {
    code: 92, name: 'Transient Shaper', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
