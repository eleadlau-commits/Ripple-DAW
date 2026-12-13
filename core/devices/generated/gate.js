// Gate (kind gate): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  threshold: [-80, 0],
  return: [0, 24],
  range: [-80, 0],
  attack: [0.02, 100],
  hold: [0, 1000],
  release: [1, 3000],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  threshold: clamp(num(x?.threshold, -40), -80, 0),
  return: clamp(num(x?.return, 3), 0, 24),
  range: clamp(num(x?.range, -80), -80, 0),
  attack: clamp(num(x?.attack, 0.5), 0.02, 100),
  hold: clamp(num(x?.hold, 20), 0, 1000),
  release: clamp(num(x?.release, 100), 1, 3000),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'threshold',
  'return',
  'range',
  'attack',
  'hold',
  'release',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('threshold', 'Gate threshold', -80, 0, 'dB', false),
  kp('range', 'Gate range', -80, 0, 'dB', false),
  kp('release', 'Gate release', 1, 3000, 'ms', true),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'gate',
  about: 'Silences the sound when it falls below the threshold, to cut noise and bleed between hits. Return sets how far below it reopens, Range how far it closes, and Attack, Hold and Release how it moves. A sidechain lets another track open it.',
  kind: {
    code: 4, name: 'Gate', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
