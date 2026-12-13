// CV Clock Out (kind cvClockOut): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  ppqn: [1, 2, 4, 8, 12, 16, 24, 48],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  out: [0, 32],
  width: [0.01, 0.99],
  level: [0, 10],
  reset: [0, 32],
  run: [0, 32],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  out: clamp(Math.round(num(x?.out, 0)), 0, 32),
  ppqn: pick(LISTS.ppqn, num(x?.ppqn, 24), 24),
  width: clamp(num(x?.width, 0.5), 0.01, 0.99),
  level: clamp(num(x?.level, 5), 0, 10),
  reset: clamp(Math.round(num(x?.reset, 0)), 0, 32),
  run: clamp(Math.round(num(x?.run, 0)), 0, 32),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'out',
  ['ppqn', LISTS.ppqn],
  'width',
  'level',
  'reset',
  'run',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('width', 'CV Clock Out width', 0.01, 0.99, '', false),
  kp('level', 'CV Clock Out level', 0, 10, 'V', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['24 PPQN Clock', { out: 3, ppqn: 24 }],
  ['Sixteenths, Reset and Run', { out: 3, ppqn: 4, reset: 4, run: 5 }],
  ['Quarter Note Triggers', { out: 3, ppqn: 1, width: 0.05 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'cv-clock-out' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'cvClockOut',
  about: 'Sends the song’s beat to a modular as clock pulses on an interface output, with a reset pulse when playback starts and a run gate while it plays. Set the pulses per quarter note and their width. Desktop app only.',
  kind: {
    code: 119, name: 'CV Clock Out', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
