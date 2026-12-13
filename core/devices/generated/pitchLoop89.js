// PitchLoop89 (kind pitchLoop89): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  beatsL: [0.03125, 4],
  beatsR: [0.03125, 4],
  msL: [5, 2000],
  msR: [5, 2000],
  pitchL: [-24, 24],
  pitchR: [-24, 24],
  feedbackL: [0, 0.98],
  feedbackR: [0, 0.98],
  cross: [0, 0.9],
  flutter: [0, 1],
  lofi: [0, 1],
  window: [20, 200],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  sync: x?.sync !== false,
  beatsL: clamp(num(x?.beatsL, 0.5), 0.03125, 4),
  beatsR: clamp(num(x?.beatsR, 0.75), 0.03125, 4),
  msL: clamp(num(x?.msL, 250), 5, 2000),
  msR: clamp(num(x?.msR, 375), 5, 2000),
  pitchL: clamp(num(x?.pitchL, 12), -24, 24),
  pitchR: clamp(num(x?.pitchR, 7), -24, 24),
  feedbackL: clamp(num(x?.feedbackL, 0.4), 0, 0.98),
  feedbackR: clamp(num(x?.feedbackR, 0.4), 0, 0.98),
  cross: clamp(num(x?.cross, 0), 0, 0.9),
  flutter: clamp(num(x?.flutter, 0.1), 0, 1),
  lofi: clamp(num(x?.lofi, 0), 0, 1),
  freeze: !!x?.freeze,
  window: clamp(num(x?.window, 60), 20, 200),
  mix: clamp(num(x?.mix, 0.4), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'sync',
  'beatsL',
  'beatsR',
  'msL',
  'msR',
  'pitchL',
  'pitchR',
  'feedbackL',
  'feedbackR',
  'cross',
  'flutter',
  'lofi',
  'freeze',
  'window',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('pitchL', 'PitchLoop89 left pitch', -24, 24, 'st', false),
  kp('pitchR', 'PitchLoop89 right pitch', -24, 24, 'st', false),
  kp('feedbackL', 'PitchLoop89 left feedback', 0, 0.98, '', false),
  kp('feedbackR', 'PitchLoop89 right feedback', 0, 0.98, '', false),
  kp('cross', 'PitchLoop89 cross', 0, 0.9, '', false),
  kp('flutter', 'PitchLoop89 flutter', 0, 1, '', false),
  kp('lofi', 'PitchLoop89 lo-fi', 0, 1, '', false),
  kp('mix', 'PitchLoop89 dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Octave Cascade', { pitchL: 12, pitchR: 12, feedbackL: 0.6, feedbackR: 0.6 }],
  ['Falling Fifths', { pitchL: -7, pitchR: -5, feedbackL: 0.55, feedbackR: 0.5, cross: 0.3 }],
  ['Warped Tape', { pitchL: 0.3, pitchR: -0.3, flutter: 0.6, lofi: 0.5 }],
  ['Shimmer Loop', { pitchL: 12, pitchR: 19, feedbackL: 0.7, feedbackR: 0.7, mix: 0.3 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'pitch-loop', heard: { mix: 1, msL: 2000, msR: 2000, sync: false } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'pitchLoop89',
  about: 'Two pitch-shifting delays, one left and one right, after the early digital delays that could transpose their loop. Each voice has its own time, pitch and feedback. Cross feeds each into the other, Flutter wobbles the time, Lo-Fi darkens and crushes, and Freeze holds the loop.',
  kind: {
    code: 76, name: 'PitchLoop89', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
