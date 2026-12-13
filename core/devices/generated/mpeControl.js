// MPE Control (kind mpeControl): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  source: ['pressure', 'slide', 'bend'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  pressCurve: [-1, 1],
  pressMin: [0, 1],
  pressMax: [0, 1],
  slideCurve: [-1, 1],
  slideMin: [0, 1],
  slideMax: [0, 1],
  bend: [-2, 2],
  smooth: [0, 2000],
  cc: [0, 127],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  pressCurve: clamp(num(x?.pressCurve, 0), -1, 1),
  pressMin: clamp(num(x?.pressMin, 0), 0, 1),
  pressMax: clamp(num(x?.pressMax, 1), 0, 1),
  slideCurve: clamp(num(x?.slideCurve, 0), -1, 1),
  slideMin: clamp(num(x?.slideMin, 0), 0, 1),
  slideMax: clamp(num(x?.slideMax, 1), 0, 1),
  bend: clamp(num(x?.bend, 1), -2, 2),
  source: pick(LISTS.source, x?.source, 'slide'),
  smooth: clamp(num(x?.smooth, 10), 0, 2000),
  cc: clamp(Math.round(num(x?.cc, 0)), 0, 127),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'pressCurve',
  'pressMin',
  'pressMax',
  'slideCurve',
  'slideMin',
  'slideMax',
  'bend',
  ['source', LISTS.source],
  'smooth',
  'cc',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('pressCurve', 'MPE Control pressure curve', -1, 1, '', false),
  kp('pressMin', 'MPE Control pressure min', 0, 1, '', false),
  kp('pressMax', 'MPE Control pressure max', 0, 1, '', false),
  kp('slideCurve', 'MPE Control slide curve', -1, 1, '', false),
  kp('slideMin', 'MPE Control slide min', 0, 1, '', false),
  kp('slideMax', 'MPE Control slide max', 0, 1, '', false),
  kp('bend', 'MPE Control bend', -2, 2, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Gentle Pressure', { pressCurve: -0.5 }],
  ['Slide Half Range', { slideMin: 0.25, slideMax: 0.75 }],
  ['No Bend', { bend: 0 }],
  ['Inverted Slide', { slideMin: 1, slideMax: 0 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'mpe-control' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'mpeControl',
  about: 'Reshapes each note’s own expression on its way to the instrument: a curve and a range for MPE pressure and slide, and a scale for each note’s bend. It is also a modulator: the latest note’s expression can move mapped controls or send a CC.',
  kind: {
    code: 43, name: 'MPE Control', role: 'midi', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  presets,
  check,
};
