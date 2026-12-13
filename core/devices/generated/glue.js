// Glue Compressor (kind glue): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  ratio: [2, 4, 10],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  threshold: [-40, 0],
  ratio: [2, 10],
  attack: [0.01, 30],
  release: [0, 1200],
  makeup: [0, 24],
  range: [-70, 0],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  threshold: clamp(num(x?.threshold, -12), -40, 0),
  ratio: pick(LISTS.ratio, x?.ratio, 4),
  attack: clamp(num(x?.attack, 3), 0.01, 30),
  release: clamp(num(x?.release, 0), 0, 1200),
  makeup: clamp(num(x?.makeup, 0), 0, 24),
  range: clamp(num(x?.range, -40), -70, 0),
  clip: !!x?.clip,
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'threshold',
  'ratio',
  'attack',
  'release',
  'makeup',
  'range',
  'clip',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'glue',
  about: 'A bus compressor for gluing tracks together. Ratio is 2, 4 or 10; release 0 is Auto. Range limits how far it turns down, Clip soft-clips the output, and Dry/Wet allows parallel compression.',
  kind: {
    code: 12, name: 'Glue Compressor', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
