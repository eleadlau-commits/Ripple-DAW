// Reverb (kind reverb): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  size: [0, 1],
  damp: [0, 1],
  width: [0, 1],
  predelay: [0, 200],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  size: clamp(num(x?.size, 0.7), 0, 1),
  damp: clamp(num(x?.damp, 0.4), 0, 1),
  width: clamp(num(x?.width, 1), 0, 1),
  predelay: clamp(num(x?.predelay, 20), 0, 200),
  mix: clamp(num(x?.mix, 0.3), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'size',
  'damp',
  'width',
  'predelay',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('size', 'Reverb size', 0, 1, '', false),
  kp('damp', 'Reverb damping', 0, 1, '', false),
  kp('mix', 'Reverb dry/wet', 0, 1, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'reverb',
  about: 'An algorithmic reverb. Size sets the room, Damping how quickly the highs die away, Width the stereo spread and Pre-delay the gap before it starts. On a return track it is fully wet.',
  kind: {
    code: 6, name: 'Reverb', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
