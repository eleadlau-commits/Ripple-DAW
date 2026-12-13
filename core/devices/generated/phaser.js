// Phaser (kind phaser): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  poles: [2, 4, 6, 8, 10, 12],
  mode: ['phaser', 'flanger', 'doubler'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  poles: [2, 12],
  freq: [20, 18000],
  rate: [0.01, 40],
  beats: [0.0625, 16],
  depth: [0, 1],
  feedback: [-0.95, 0.95],
  mix: [0, 1],
  time: [0.1, 40],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  poles: pick(LISTS.poles, num(x?.poles, 4), 4),
  freq: clamp(num(x?.freq, 800), 20, 18000),
  rate: clamp(num(x?.rate, 0.5), 0.01, 40),
  sync: !!x?.sync,
  beats: clamp(num(x?.beats, 4), 0.0625, 16),
  depth: clamp(num(x?.depth, 0.6), 0, 1),
  feedback: clamp(num(x?.feedback, 0.3), -0.95, 0.95),
  mix: clamp(num(x?.mix, 0.5), 0, 1),
  mode: pick(LISTS.mode, x?.mode, 'phaser'),
  time: clamp(num(x?.time, 2.5), 0.1, 40),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'poles',
  'freq',
  'rate',
  'sync',
  'beats',
  'depth',
  'feedback',
  'mix',
  ['mode', LISTS.mode],
  'time',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('freq', 'Phaser frequency', 20, 18000, 'Hz', true),
  kp('rate', 'Phaser rate', 0.01, 40, 'Hz', true),
  kp('depth', 'Phaser depth', 0, 1, '', false),
  kp('feedback', 'Phaser feedback', -0.95, 0.95, '', false),
  kp('mix', 'Phaser dry/wet', 0, 1, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'phaser',
  about: 'Sweeps notches through the sound. Mode picks a phaser, a flanger or a doubler; Poles set how many notches, Rate the speed (free or on the beat), and Feedback the intensity.',
  kind: {
    code: 10, name: 'Phaser', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
