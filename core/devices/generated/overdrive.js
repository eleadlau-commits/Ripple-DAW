// Overdrive (kind overdrive): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  freq: [50, 20000],
  width: [0.5, 9],
  drive: [0, 1],
  tone: [0, 1],
  dynamics: [0, 1],
  output: [-36, 12],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  freq: clamp(num(x?.freq, 1000), 50, 20000),
  width: clamp(num(x?.width, 6), 0.5, 9),
  drive: clamp(num(x?.drive, 0.5), 0, 1),
  tone: clamp(num(x?.tone, 0.5), 0, 1),
  dynamics: clamp(num(x?.dynamics, 0.5), 0, 1),
  output: clamp(num(x?.output, 0), -36, 12),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'freq',
  'width',
  'drive',
  'tone',
  'dynamics',
  'output',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('freq', 'Overdrive freq', 50, 20000, 'Hz', true),
  kp('width', 'Overdrive width', 0.5, 9, '', false),
  kp('drive', 'Overdrive drive', 0, 1, '', false),
  kp('tone', 'Overdrive tone', 0, 1, '', false),
  kp('dynamics', 'Overdrive dynamics', 0, 1, '', false),
  kp('mix', 'Overdrive dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Screamer', { freq: 900, width: 3, drive: 0.6, tone: 0.55, dynamics: 0.3 }],
  ['Bass Grit', { freq: 300, width: 5, drive: 0.4, tone: 0.35, mix: 0.6 }],
  ['Fuzzy Lead', { drive: 1, dynamics: 0, tone: 0.7, output: -6 }],
  ['Edge of Breakup', { drive: 0.25, dynamics: 0.9 }],
  ['Telephone Crunch', { freq: 1800, width: 1, drive: 0.7 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'overdrive', heard: { drive: 1, output: -24 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'overdrive',
  about: 'A pedal-style distortion. A band pass picks the part of the sound that breaks up (Freq and Width), and Drive pushes it into a soft clipper. Tone opens or darkens it, and Dynamics brings back the rise and fall of what you played.',
  kind: {
    code: 68, name: 'Overdrive', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
