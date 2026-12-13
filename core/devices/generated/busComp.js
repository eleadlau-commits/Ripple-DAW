// Bus Compressor (kind busComp): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  ratio: [2, 4, 10],
  attack: [0.1, 0.3, 1, 3, 10, 30],
  release: [0.1, 0.3, 0.6, 1.2, 'auto'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  threshold: [-40, 0],
  makeup: [0, 24],
  scHpf: [20, 500],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  threshold: clamp(num(x?.threshold, -10), -40, 0),
  ratio: pick(LISTS.ratio, num(x?.ratio, 2), 2),
  attack: pick(LISTS.attack, num(x?.attack, 3), 3),
  release: pick(LISTS.release, num(x?.release, 'auto'), 'auto'),
  makeup: clamp(num(x?.makeup, 0), 0, 24),
  scHpf: clamp(num(x?.scHpf, 20), 20, 500),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'threshold',
  ['ratio', LISTS.ratio],
  ['attack', LISTS.attack],
  ['release', LISTS.release],
  'makeup',
  'scHpf',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('threshold', 'Bus threshold', -40, 0, 'dB', false),
  kp('makeup', 'Bus makeup', 0, 24, 'dB', false),
  kp('scHpf', 'Bus SC high pass', 20, 500, 'Hz', true),
  kp('mix', 'Bus dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Mix Glue', { threshold: -18, ratio: 2, attack: 10, release: 'auto', makeup: 2 }],
  ['Drum Bus Snap', { threshold: -22, ratio: 4, attack: 3, release: 0.1, makeup: 4, scHpf: 90 }],
  ['Gentle Master', { threshold: -12, ratio: 2, attack: 30, release: 'auto', makeup: 1, scHpf: 60 }],
  ['Pumping', { threshold: -30, ratio: 10, attack: 0.1, release: 0.3, makeup: 8 }],
  ['Parallel Squash', { threshold: -35, ratio: 10, attack: 1, release: 0.1, makeup: 10, mix: 0.35 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'bus-comp', heard: { threshold: -40, ratio: 10, attack: 0.1 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'busComp',
  about: 'A clean compressor for gluing a mix or a group together. Ratio is 2, 4 or 10, attack 0.1 to 30 ms, and release 0.1 to 1.2 s or Auto. A high pass keeps the low end from pumping it, and Dry/Wet blends in the uncompressed sound.',
  kind: {
    code: 126, name: 'Bus Compressor', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
