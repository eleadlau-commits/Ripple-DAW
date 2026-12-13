// Utility (kind utility): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  gain: [-36, 36],
  width: [0, 4],
  bassMono: [0, 500],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  gain: clamp(num(x?.gain, 0), -36, 36),
  width: clamp(num(x?.width, 1), 0, 4),
  mono: !!x?.mono,
  bassMono: clamp(num(x?.bassMono, 0), 0, 500),
  invertLeft: !!x?.invertLeft,
  invertRight: !!x?.invertRight,
  dc: !!x?.dc,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'gain',
  'width',
  'bassMono',
  'mono',
  'invertLeft',
  'invertRight',
  'dc',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('gain', 'Utility gain', -36, 36, 'dB', false),
  kp('width', 'Utility width', 0, 4, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'utility',
  about: 'Gain, stereo width, mono and phase in one place. Bass Mono makes the low end mono below a frequency, and DC removes an offset. Handy at the end of a chain or for checking a mix in mono.',
  kind: {
    code: 5, name: 'Utility', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
