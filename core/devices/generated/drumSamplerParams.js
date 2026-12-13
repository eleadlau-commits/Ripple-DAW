// Drum Sampler (kind drumSamplerParams): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  tune: [-48, 48],
  gain: [-48, 12],
  pan: [-1, 1],
  start: [0, 1],
  'amp.attack': [0.1, 10000],
  'amp.decay': [1, 20000],
  'amp.sustain': [0, 1],
  'amp.release': [1, 20000],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  tune: clamp(num(x?.tune, 0), -48, 48),
  gain: clamp(num(x?.gain, 0), -48, 12),
  pan: clamp(num(x?.pan, 0), -1, 1),
  start: clamp(num(x?.start, 0), 0, 1),
  amp: {
    attack: clamp(num(x?.amp?.attack, 0.1), 0.1, 10000),
    decay: clamp(num(x?.amp?.decay, 1000), 1, 20000),
    sustain: clamp(num(x?.amp?.sustain, 1), 0, 1),
    release: clamp(num(x?.amp?.release, 60), 1, 20000),
  },
  on: x?.on !== false,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'tune',
  'gain',
  'pan',
  'start',
  'amp.attack',
  'amp.decay',
  'amp.sustain',
  'amp.release',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('tune', 'Drum Sampler tune', -48, 48, 'st', false),
  kp('gain', 'Drum Sampler volume', -48, 12, 'dB', false),
  kp('pan', 'Drum Sampler pan', -1, 1, '', false),
  kp('start', 'Drum Sampler start', 0, 1, '', false),
  kp('amp.attack', 'Drum Sampler amp attack', 0.1, 10000, 'ms', true),
  kp('amp.decay', 'Drum Sampler amp decay', 1, 20000, 'ms', true),
  kp('amp.sustain', 'Drum Sampler amp sustain', 0, 1, '', false),
  kp('amp.release', 'Drum Sampler amp release', 1, 20000, 'ms', true),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'drumSamplerParams',
  about: 'Plays one sample on a Drum Rack pad: tune, volume, pan, start point and an envelope, one-shot or held. Swap to similar sounds with its arrows.',
  kind: {
    code: 101, name: 'Drum Sampler', role: 'instrument', settings: (x) => settingsOf(x),
    layout, params,
  },
};
