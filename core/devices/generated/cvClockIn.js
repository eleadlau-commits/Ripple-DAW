// CV Clock In (kind cvClockIn): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  ppqn: [1, 2, 4, 8, 12, 16, 24, 48],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  input: [0, 32],
  threshold: [0.1, 10],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  input: clamp(Math.round(num(x?.input, 0)), 0, 32),
  ppqn: pick(LISTS.ppqn, num(x?.ppqn, 24), 24),
  threshold: clamp(num(x?.threshold, 1), 0.1, 10),
  follow: x?.follow !== false,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'input',
  ['ppqn', LISTS.ppqn],
  'threshold',
  'follow',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('threshold', 'CV Clock In threshold', 0.1, 10, 'V', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['24 PPQN', { input: 1, ppqn: 24 }],
  ['Quarter Notes', { input: 1, ppqn: 1 }],
  ['Sixteenths', { input: 1, ppqn: 4 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'cv-clock-in' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'cvClockIn',
  about: 'Listens to a clock pulse from a modular on an interface input. When it follows, the song’s tempo follows the clock. A rising edge past the threshold counts as a pulse. Desktop app only.',
  kind: {
    code: 118, name: 'CV Clock In', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
