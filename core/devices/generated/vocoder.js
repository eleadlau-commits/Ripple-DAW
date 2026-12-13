// Vocoder (kind vocoder): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  carrier: ['noise', 'saw', 'external', 'modulator', 'tracking'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  bands: [8, 40],
  low: [20, 2000],
  high: [1000, 18000],
  bandwidth: [0.25, 3],
  formant: [-12, 12],
  attack: [0.1, 300],
  release: [1, 3000],
  pitch: [12, 108],
  unvoiced: [0, 1],
  depth: [0, 1],
  mix: [0, 1],
  output: [-36, 24],
  sensitivity: [0, 1],
  trackLow: [50, 500],
  trackHigh: [105, 1500],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  carrier: pick(LISTS.carrier, x?.carrier, 'noise'),
  bands: clamp(Math.round(num(x?.bands, 20)), 8, 40),
  low: clamp(num(x?.low, 80), 20, 2000),
  high: clamp(num(x?.high, 12000), 1000, 18000),
  bandwidth: clamp(num(x?.bandwidth, 1), 0.25, 3),
  formant: clamp(num(x?.formant, 0), -12, 12),
  attack: clamp(num(x?.attack, 3), 0.1, 300),
  release: clamp(num(x?.release, 80), 1, 3000),
  pitch: clamp(num(x?.pitch, 48), 12, 108),
  unvoiced: clamp(num(x?.unvoiced, 0), 0, 1),
  depth: clamp(num(x?.depth, 1), 0, 1),
  mix: clamp(num(x?.mix, 1), 0, 1),
  output: clamp(num(x?.output, 0), -36, 24),
  sensitivity: clamp(num(x?.sensitivity, 0.5), 0, 1),
  trackLow: clamp(num(x?.trackLow, 70), 50, 500),
  trackHigh: clamp(num(x?.trackHigh, 800), 105, 1500),
  enhance: !!x?.enhance,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['carrier', LISTS.carrier],
  'bands',
  'low',
  'high',
  'bandwidth',
  'formant',
  'attack',
  'release',
  'pitch',
  'unvoiced',
  'depth',
  'mix',
  'output',
  'sensitivity',
  'trackLow',
  'trackHigh',
  'enhance',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('formant', 'Vocoder formant', -12, 12, 'st', false),
  kp('depth', 'Vocoder depth', 0, 1, '', false),
  kp('mix', 'Vocoder dry/wet', 0, 1, '', false),
  kp('unvoiced', 'Vocoder unvoiced', 0, 1, '', false),
  kp('sensitivity', 'Vocoder sensitivity', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Robot Voice', { carrier: 'saw', pitch: 45, bands: 24 }],
  ['Whisper', { carrier: 'noise', bands: 32, release: 40 }],
  ['Track Carrier', { carrier: 'external', bands: 40, unvoiced: 0.3 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'vocoder',
  about: 'Makes one sound speak through another. The carrier is noise, a saw, other tracks, the sound itself or a voice that tracks its pitch. Bands sets the detail, Formant shifts the voice, and Unvoiced adds noise for consonants.',
  kind: {
    code: 20, name: 'Vocoder', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
