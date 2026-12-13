// Delay (kind delay): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  beats: [0.0625, 4],
  time: [1, 4000],
  feedback: [0, 0.95],
  tone: [200, 20000],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  sync: x?.sync !== false,
  beats: clamp(num(x?.beats, 0.75), 0.0625, 4),
  time: clamp(num(x?.time, 375), 1, 4000),
  feedback: clamp(num(x?.feedback, 0.35), 0, 0.95),
  pingPong: x?.pingPong !== false,
  tone: clamp(num(x?.tone, 6000), 200, 20000),
  mix: clamp(num(x?.mix, 0.3), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'sync',
  'beats',
  'time',
  'feedback',
  'pingPong',
  'tone',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('time', 'Delay time', 1, 4000, 'ms', true),
  kp('feedback', 'Delay feedback', 0, 0.95, '', false),
  kp('tone', 'Delay tone', 200, 20000, 'Hz', true),
  kp('mix', 'Delay dry/wet', 0, 1, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'delay',
  about: 'A stereo delay on the song’s beat or in milliseconds, with feedback, ping-pong and a tone filter in the loop. On a return track it is fully wet.',
  kind: {
    code: 7, name: 'Delay', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
