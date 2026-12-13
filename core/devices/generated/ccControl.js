// CC Control (kind ccControl): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  modwheel: [0, 1],
  bend: [-1, 1],
  pressure: [0, 1],
  expression: [0, 1],
  cc0: [0, 127],
  value0: [0, 1],
  cc1: [0, 127],
  value1: [0, 1],
  cc2: [0, 127],
  value2: [0, 1],
  cc3: [0, 127],
  value3: [0, 1],
  cc4: [0, 127],
  value4: [0, 1],
  cc5: [0, 127],
  value5: [0, 1],
  cc6: [0, 127],
  value6: [0, 1],
  cc7: [0, 127],
  value7: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  modwheel: clamp(num(x?.modwheel, 0), 0, 1),
  bend: clamp(num(x?.bend, 0), -1, 1),
  pressure: clamp(num(x?.pressure, 0), 0, 1),
  expression: clamp(num(x?.expression, 1), 0, 1),
  sustain: !!x?.sustain,
  cc0: clamp(Math.round(num(x?.cc0, 0)), 0, 127),
  value0: clamp(num(x?.value0, 0), 0, 1),
  cc1: clamp(Math.round(num(x?.cc1, 0)), 0, 127),
  value1: clamp(num(x?.value1, 0), 0, 1),
  cc2: clamp(Math.round(num(x?.cc2, 0)), 0, 127),
  value2: clamp(num(x?.value2, 0), 0, 1),
  cc3: clamp(Math.round(num(x?.cc3, 0)), 0, 127),
  value3: clamp(num(x?.value3, 0), 0, 1),
  cc4: clamp(Math.round(num(x?.cc4, 0)), 0, 127),
  value4: clamp(num(x?.value4, 0), 0, 1),
  cc5: clamp(Math.round(num(x?.cc5, 0)), 0, 127),
  value5: clamp(num(x?.value5, 0), 0, 1),
  cc6: clamp(Math.round(num(x?.cc6, 0)), 0, 127),
  value6: clamp(num(x?.value6, 0), 0, 1),
  cc7: clamp(Math.round(num(x?.cc7, 0)), 0, 127),
  value7: clamp(num(x?.value7, 0), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'modwheel',
  'bend',
  'pressure',
  'expression',
  'sustain',
  'cc0',
  'value0',
  'cc1',
  'value1',
  'cc2',
  'value2',
  'cc3',
  'value3',
  'cc4',
  'value4',
  'cc5',
  'value5',
  'cc6',
  'value6',
  'cc7',
  'value7',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('modwheel', 'CC Control mod wheel', 0, 1, '', false),
  kp('bend', 'CC Control pitch bend', -1, 1, '', false),
  kp('pressure', 'CC Control pressure', 0, 1, '', false),
  kp('expression', 'CC Control expression', 0, 1, '', false),
  kp('value0', 'CC Control custom 1', 0, 1, '', false),
  kp('value1', 'CC Control custom 2', 0, 1, '', false),
  kp('value2', 'CC Control custom 3', 0, 1, '', false),
  kp('value3', 'CC Control custom 4', 0, 1, '', false),
  kp('value4', 'CC Control custom 5', 0, 1, '', false),
  kp('value5', 'CC Control custom 6', 0, 1, '', false),
  kp('value6', 'CC Control custom 7', 0, 1, '', false),
  kp('value7', 'CC Control custom 8', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Mod Wheel Half', { modwheel: 0.5 }],
  ['Brightness and Resonance', { cc0: 74, value0: 0.7, cc1: 71, value1: 0.3 }],
  ['Sustain Down', { sustain: true }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'cc-control' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'ccControl',
  about: 'Sends MIDI controller values to the instrument from knobs you can automate: Mod Wheel, Pitch Bend, Pressure, Expression, Sustain and eight controllers of your choosing. It sends a value only when it changes.',
  kind: {
    code: 40, name: 'CC Control', role: 'midi', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
