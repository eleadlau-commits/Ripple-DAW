// Spectral Blur (kind spectralBlur): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  low: [20, 20000],
  high: [200, 20000],
  halo: [0, 1],
  residual: [0, 1],
  wet: [-24, 12],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  low: clamp(num(x?.low, 200), 20, 20000),
  high: clamp(num(x?.high, 8000), 200, 20000),
  halo: clamp(num(x?.halo, 0.5), 0, 1),
  residual: clamp(num(x?.residual, 0), 0, 1),
  wet: clamp(num(x?.wet, 0), -24, 12),
  freeze: !!x?.freeze,
  mix: clamp(num(x?.mix, 0.5), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'low',
  'high',
  'halo',
  'residual',
  'wet',
  'freeze',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('low', 'Spectral Blur freq 1', 20, 20000, 'Hz', true),
  kp('high', 'Spectral Blur freq 2', 20, 20000, 'Hz', true),
  kp('halo', 'Spectral Blur halo', 0, 1, '', false),
  kp('residual', 'Spectral Blur residual', 0, 1, '', false),
  kp('mix', 'Spectral Blur dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Shimmer Wash', { low: 1500, high: 16000, halo: 0.7, mix: 0.4 }],
  ['Endless Pad', { halo: 0.95, mix: 0.6 }],
  ['Low Smear', { low: 40, high: 400, halo: 0.6, residual: 0.5 }],
  ['Vocal Halo', { low: 300, high: 6000, halo: 0.45, mix: 0.3 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'spectral-blur', heard: { mix: 1, wet: -24 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'spectralBlur',
  about: 'Smears a band of the spectrum, from Freq 1 to Freq 2, over time into a reverb-like cloud at the sound’s own pitches. Halo sets how long it holds, from 50 ms to 20 s. Residual keeps some of the band’s own sound, and Freeze holds the cloud.',
  kind: {
    code: 71, name: 'Spectral Blur', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
