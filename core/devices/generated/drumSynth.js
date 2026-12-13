// Drum Synth (instrument drumSynth): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  voice: ['kick', 'snare', 'hihat', 'clap', 'tom', 'cymbal', 'perc', 'rim', 'fx'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  model: [0, 3],
  tune: [-36, 36],
  tone: [0, 1],
  decay: [0, 1],
  a: [0, 1],
  b: [0, 1],
  c: [0, 1],
  velocity: [0, 1],
  key: [0, 1],
  gain: [-60, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  voice: pick(LISTS.voice, x?.voice, 'kick'),
  model: clamp(Math.round(num(x?.model, 0)), 0, 3),
  tune: clamp(num(x?.tune, 0), -36, 36),
  tone: clamp(num(x?.tone, 0.4), 0, 1),
  decay: clamp(num(x?.decay, 0.5), 0, 1),
  a: clamp(num(x?.a, 0.6), 0, 1),
  b: clamp(num(x?.b, 0.3), 0, 1),
  c: clamp(num(x?.c, 0.5), 0, 1),
  velocity: clamp(num(x?.velocity, 0.7), 0, 1),
  key: clamp(num(x?.key, 0), 0, 1),
  gain: clamp(num(x?.gain, -7), -60, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  ['voice', LISTS.voice],
  'model',
  'tune',
  'tone',
  'decay',
  'a',
  'b',
  'c',
  'velocity',
  'key',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('tune', 'Drum Synth tune', -36, 36, 'st', false),
  kp('tone', 'Drum Synth tone', 0, 1, '', false),
  kp('decay', 'Drum Synth decay', 0, 1, '', false),
  kp('a', 'Drum Synth knob A', 0, 1, '', false),
  kp('b', 'Drum Synth knob B', 0, 1, '', false),
  kp('c', 'Drum Synth knob C', 0, 1, '', false),
  kp('velocity', 'Drum Synth velocity', 0, 1, '', false),
  kp('key', 'Drum Synth key track', 0, 1, '', false),
  kp('gain', 'Drum Synth volume', -60, 12, 'dB', false),
];

// Settings as the engine's numbers, in layout order.
export const floatsOf = (s) => [
  LISTS.voice.indexOf(s.voice),
  s.model,
  s.tune,
  s.tone,
  s.decay,
  s.a,
  s.b,
  s.c,
  s.velocity,
  s.key,
  s.gain,
];

// Its entry for registerInstrument (core/devices/registry.js), but for its card.
export default {
  key: 'drumSynth', name: 'Drum Synth', code: 12,
  about: 'Synthesized drums with no samples: nine kinds of drum (kick, snare, rimshot, hi-hat, clap, tom, percussion, cymbal and FX) and 42 models, from classic drum machines to acoustic and physical ones. Tune, Tone and Decay work on every voice; three more knobs change with the model. Velocity, the pitch wheel and MPE play it: a note’s slide brightens it. Put one on each pad of a Drum Rack to build a kit.',
  tags: 'instrument drum synth kick snare rim rimshot hihat clap tom cymbal perc percussion fx 808 909 bongo timpani guiro marbles laser drip',
  of: (x) => settingsOf(x),
  floats: (s) => floatsOf(s),
  device: { code: 120, layout, params },
};
