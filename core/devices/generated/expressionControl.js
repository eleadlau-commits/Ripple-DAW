// Expression Control (kind expressionControl): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  source: ['velocity', 'modwheel', 'bend', 'pressure', 'key', 'random', 'slide', 'expression', 'sustain'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  curve: [-1, 1],
  min: [0, 1],
  max: [0, 1],
  smooth: [0, 2000],
  cc: [0, 127],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  source: pick(LISTS.source, x?.source, 'velocity'),
  curve: clamp(num(x?.curve, 0), -1, 1),
  min: clamp(num(x?.min, 0), 0, 1),
  max: clamp(num(x?.max, 1), 0, 1),
  smooth: clamp(num(x?.smooth, 20), 0, 2000),
  cc: clamp(Math.round(num(x?.cc, 0)), 0, 127),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['source', LISTS.source],
  'curve',
  'min',
  'max',
  'smooth',
  'cc',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('curve', 'Expression Control curve', -1, 1, '', false),
  kp('min', 'Expression Control min', 0, 1, '', false),
  kp('max', 'Expression Control max', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Velocity to Brightness', { source: 'velocity', curve: 0.3 }],
  ['Mod Wheel Soft', { source: 'modwheel', curve: -0.4, smooth: 60 }],
  ['Random Per Note', { source: 'random', min: 0.2, max: 0.8 }],
  ['Key Tracking', { source: 'key' }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'expression-control' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'expressionControl',
  about: 'Turns what you play into a value that moves other controls: velocity, mod wheel, pitch bend, pressure, the key, a random value per note, slide, expression or sustain. A curve shapes it and Min and Max hold it in range. It can also send a CC; the notes pass through.',
  kind: {
    code: 44, name: 'Expression Control', role: 'midi', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  presets,
  check,
};
