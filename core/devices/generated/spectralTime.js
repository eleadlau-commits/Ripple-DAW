// Spectral Time (kind spectralTime): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  freezeBeats: [0.25, 16],
  fade: [0, 2000],
  beats: [0.125, 4],
  time: [20, 2000],
  feedback: [0, 0.95],
  tilt: [-1, 1],
  spray: [0, 1],
  mask: [-1, 1],
  shift: [-1000, 1000],
  stereo: [0, 1],
  delayMix: [0, 1],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  freeze: !!x?.freeze,
  retrigger: !!x?.retrigger,
  freezeBeats: clamp(num(x?.freezeBeats, 1), 0.25, 16),
  fade: clamp(num(x?.fade, 100), 0, 2000),
  delay: x?.delay !== false,
  sync: !!x?.sync,
  beats: clamp(num(x?.beats, 0.5), 0.125, 4),
  time: clamp(num(x?.time, 300), 20, 2000),
  feedback: clamp(num(x?.feedback, 0.5), 0, 0.95),
  tilt: clamp(num(x?.tilt, 0), -1, 1),
  spray: clamp(num(x?.spray, 0), 0, 1),
  mask: clamp(num(x?.mask, 0), -1, 1),
  shift: clamp(num(x?.shift, 0), -1000, 1000),
  stereo: clamp(num(x?.stereo, 0), 0, 1),
  delayMix: clamp(num(x?.delayMix, 0.5), 0, 1),
  mix: clamp(num(x?.mix, 0.5), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'freeze',
  'retrigger',
  'freezeBeats',
  'fade',
  'delay',
  'sync',
  'beats',
  'time',
  'feedback',
  'tilt',
  'spray',
  'mask',
  'shift',
  'stereo',
  'delayMix',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('freeze', 'Spectral Time freeze', 0, 1, '', false),
  kp('time', 'Spectral Time delay', 20, 2000, 'ms', true),
  kp('feedback', 'Spectral Time feedback', 0, 0.95, '', false),
  kp('tilt', 'Spectral Time tilt', -1, 1, '', false),
  kp('spray', 'Spectral Time spray', 0, 1, '', false),
  kp('shift', 'Spectral Time shift', -1000, 1000, 'Hz', false),
  kp('mix', 'Spectral Time dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Frozen Pad', { freeze: true, delay: false, fade: 400, mix: 1 }],
  ['Spectral Echoes', { time: 375, feedback: 0.6, tilt: 0.4, delayMix: 0.6 }],
  ['Smeared Shimmer', { spray: 0.7, shift: 120, feedback: 0.7, mix: 0.4 }],
  ['Beat Freeze', { freeze: true, retrigger: true, freezeBeats: 1, fade: 30, delay: false, mix: 1 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'spectralTime',
  about: 'Freezes and delays the sound in the frequency domain. Freeze holds a moment, by hand or on the beat; the delay spreads, tilts and shifts the frequencies with each echo, for shimmering trails.',
  kind: {
    code: 29, name: 'Spectral Time', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
