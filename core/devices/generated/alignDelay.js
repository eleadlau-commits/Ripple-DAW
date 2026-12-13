// Align Delay (kind alignDelay): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  mode: ['time', 'samples', 'distance'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  celsius: [-20, 50],
  leftMs: [0, 1000],
  rightMs: [0, 1000],
  leftSamples: [0, 48000],
  rightSamples: [0, 48000],
  leftDist: [0, 300],
  rightDist: [0, 300],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  mode: pick(LISTS.mode, x?.mode, 'time'),
  link: !!x?.link,
  celsius: clamp(num(x?.celsius, 20), -20, 50),
  leftMs: clamp(num(x?.leftMs, 0), 0, 1000),
  rightMs: clamp(num(x?.rightMs, 0), 0, 1000),
  leftSamples: clamp(Math.round(num(x?.leftSamples, 0)), 0, 48000),
  rightSamples: clamp(Math.round(num(x?.rightSamples, 0)), 0, 48000),
  leftDist: clamp(num(x?.leftDist, 0), 0, 300),
  rightDist: clamp(num(x?.rightDist, 0), 0, 300),
  feet: !!x?.feet,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['mode', LISTS.mode],
  'link',
  'celsius',
  'leftMs',
  'rightMs',
  'leftSamples',
  'rightSamples',
  'leftDist',
  'rightDist',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('leftMs', 'Align Delay left', 0, 1000, 'ms', false),
  kp('rightMs', 'Align Delay right', 0, 1000, 'ms', false),
  kp('leftDist', 'Align Delay left distance', 0, 300, 'm', false),
  kp('rightDist', 'Align Delay right distance', 0, 300, 'm', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Haas Widen', { leftMs: 0, rightMs: 15 }],
  ['Sub to Mains 3 m', { mode: 'distance', link: true, leftDist: 3, rightDist: 3 }],
  ['Delay Tower 25 m', { mode: 'distance', link: true, leftDist: 25, rightDist: 25 }],
  ['Mic Spill Fix', { mode: 'samples', leftSamples: 0, rightSamples: 42 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'align-delay', heard: { leftMs: 1000, rightMs: 1000 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'alignDelay',
  about: 'Delays the left and right channels apart to line up sources that arrive at different times. Set the delay in milliseconds, in samples, or as a distance in metres or feet. With a distance the speed of sound follows the temperature you set.',
  kind: {
    code: 70, name: 'Align Delay', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
