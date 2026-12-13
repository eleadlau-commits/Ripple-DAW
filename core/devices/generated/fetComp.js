// FET Compressor (kind fetComp): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  ratio: ['4', '8', '12', '20', 'crush'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  input: [-24, 36],
  output: [-24, 24],
  attack: [0, 1],
  release: [0, 1],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  input: clamp(num(x?.input, 0), -24, 36),
  output: clamp(num(x?.output, 0), -24, 24),
  attack: clamp(num(x?.attack, 0.3), 0, 1),
  release: clamp(num(x?.release, 0.4), 0, 1),
  ratio: pick(LISTS.ratio, String(x?.ratio ?? '4'), '4'),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'input',
  'output',
  'attack',
  'release',
  ['ratio', LISTS.ratio],
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('input', 'FET input', -24, 36, 'dB', false),
  kp('output', 'FET output', -24, 24, 'dB', false),
  kp('attack', 'FET attack', 0, 1, '', false),
  kp('release', 'FET release', 0, 1, '', false),
  kp('mix', 'FET dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Vocal Grab', { input: 14, output: -6, attack: 0.4, release: 0.35, ratio: '4' }],
  ['Bass Even', { input: 16, output: -8, attack: 0.6, release: 0.5, ratio: '8' }],
  ['Drum Room Crush', { input: 26, output: -12, attack: 0.1, release: 0.15, ratio: 'crush' }],
  ['Parallel Drums', { input: 24, output: -6, attack: 0.2, release: 0.3, ratio: 'crush', mix: 0.4 }],
  ['Peak Catcher', { input: 8, attack: 0, release: 0.5, ratio: '20' }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'fet-comp', heard: { input: 30, ratio: '20' } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'fetComp',
  about: 'A fast, aggressive peak compressor. Input drives into a fixed threshold, and Output sets the level. Attack goes from 20 µs to 0.8 ms and release follows the music. Ratios run from 4 to 20, and Crush gives a steep curve that overshoots.',
  kind: {
    code: 124, name: 'FET Compressor', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
