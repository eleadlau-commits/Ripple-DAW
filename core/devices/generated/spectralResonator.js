// Spectral Resonator (kind spectralResonator): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  pitch: [24, 108],
  decay: [10, 20000],
  harmonics: [1, 64],
  stretch: [-1, 1],
  shift: [-24, 24],
  tilt: [-1, 1],
  sharpness: [0, 1],
  unison: [1, 4],
  detune: [0, 50],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  pitch: clamp(num(x?.pitch, 48), 24, 108),
  decay: clamp(num(x?.decay, 800), 10, 20000),
  harmonics: clamp(Math.round(num(x?.harmonics, 24)), 1, 64),
  stretch: clamp(num(x?.stretch, 0), -1, 1),
  shift: clamp(num(x?.shift, 0), -24, 24),
  tilt: clamp(num(x?.tilt, -0.3), -1, 1),
  sharpness: clamp(num(x?.sharpness, 0.6), 0, 1),
  unison: clamp(Math.round(num(x?.unison, 1)), 1, 4),
  detune: clamp(num(x?.detune, 12), 0, 50),
  mix: clamp(num(x?.mix, 0.5), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'pitch',
  'decay',
  'harmonics',
  'stretch',
  'shift',
  'tilt',
  'sharpness',
  'unison',
  'detune',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('pitch', 'Spectral Resonator pitch', 24, 108, 'st', false),
  kp('decay', 'Spectral Resonator decay', 10, 20000, 'ms', true),
  kp('stretch', 'Spectral Resonator stretch', -1, 1, '', false),
  kp('shift', 'Spectral Resonator shift', -24, 24, 'st', false),
  kp('mix', 'Spectral Resonator dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Harmonic Drone', { pitch: 36, decay: 4000, harmonics: 32, mix: 0.6 }],
  ['Bell Shimmer', { pitch: 72, stretch: 0.6, harmonics: 16, decay: 2500 }],
  ['Unison Choir', { pitch: 48, unison: 4, detune: 20, tilt: -0.5 }],
  ['Metallic', { pitch: 60, stretch: -0.7, sharpness: 1 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'spectralResonator',
  about: 'Turns the sound into a chord of resonating harmonics at the pitch you set. Decay, Harmonics, Stretch and Shift shape the partials, and Unison detunes copies for width. Good for drones from drums or noise.',
  kind: {
    code: 28, name: 'Spectral Resonator', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
