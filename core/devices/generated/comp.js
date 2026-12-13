// Compressor (kind comp): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  threshold: [-60, 0],
  ratio: [1, 100],
  attack: [0.1, 300],
  release: [5, 3000],
  knee: [0, 24],
  makeup: [-12, 36],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  threshold: clamp(num(x?.threshold, -18), -60, 0),
  ratio: clamp(num(x?.ratio, 4), 1, 100),
  attack: clamp(num(x?.attack, 10), 0.1, 300),
  release: clamp(num(x?.release, 120), 5, 3000),
  knee: clamp(num(x?.knee, 6), 0, 24),
  makeup: clamp(num(x?.makeup, 0), -12, 36),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'threshold',
  'ratio',
  'attack',
  'release',
  'knee',
  'makeup',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('threshold', 'Compressor threshold', -60, 0, 'dB', false),
  kp('ratio', 'Compressor ratio', 1, 100, ':1', true),
  kp('attack', 'Compressor attack', 0.1, 300, 'ms', true),
  kp('release', 'Compressor release', 5, 3000, 'ms', true),
  kp('makeup', 'Compressor makeup', -12, 36, 'dB', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'comp',
  about: 'A compressor: above the threshold it turns the sound down by the ratio, with attack, release, knee and makeup gain. Its meter shows the gain reduction. With a sidechain it listens to another track, for ducking.',
  kind: {
    code: 2, name: 'Compressor', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
