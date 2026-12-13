// Grain Delay (kind grainDelay): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  beats: [0.125, 2],
  time: [1, 2000],
  freq: [1, 150],
  pitch: [-36, 12],
  random: [0, 1],
  spray: [0, 500],
  feedback: [0, 0.95],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  sync: !!x?.sync,
  beats: clamp(num(x?.beats, 0.5), 0.125, 2),
  time: clamp(num(x?.time, 100), 1, 2000),
  freq: clamp(num(x?.freq, 60), 1, 150),
  pitch: clamp(num(x?.pitch, 0), -36, 12),
  random: clamp(num(x?.random, 0), 0, 1),
  spray: clamp(num(x?.spray, 20), 0, 500),
  feedback: clamp(num(x?.feedback, 0.3), 0, 0.95),
  mix: clamp(num(x?.mix, 0.5), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'sync',
  'beats',
  'time',
  'freq',
  'pitch',
  'random',
  'spray',
  'feedback',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('time', 'Grain Delay time', 1, 2000, 'ms', true),
  kp('freq', 'Grain Delay frequency', 1, 150, 'Hz', true),
  kp('pitch', 'Grain Delay pitch', -36, 12, 'st', false),
  kp('random', 'Grain Delay random pitch', 0, 1, '', false),
  kp('spray', 'Grain Delay spray', 0, 500, 'ms', false),
  kp('feedback', 'Grain Delay feedback', 0, 0.95, '', false),
  kp('mix', 'Grain Delay dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Shimmer', { pitch: 12, spray: 30, feedback: 0.6, freq: 40, mix: 0.35 }],
  ['Octave Down Cloud', { pitch: -12, spray: 200, random: 0.1, freq: 20, feedback: 0.4 }],
  ['Granular Smear', { time: 250, spray: 500, random: 0.4, freq: 100 }],
  ['Synced Sparkle', { sync: true, beats: 0.75, pitch: 7, random: 0.2, feedback: 0.5 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'grainDelay',
  about: 'A delay cut into small grains, each one transposed. Pitch sets the shift, Random and Spray add chaos, and Frequency how many grains there are. Feedback builds rising or falling clouds.',
  kind: {
    code: 24, name: 'Grain Delay', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
