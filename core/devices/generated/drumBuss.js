// Drum Buss (kind drumBuss): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  driveType: ['soft', 'medium', 'hard'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  trim: [-36, 12],
  drive: [0, 1],
  crunch: [0, 1],
  damp: [500, 20000],
  transients: [-1, 1],
  boom: [0, 1],
  boomFreq: [30, 120],
  boomDecay: [0, 1],
  mix: [0, 1],
  output: [-36, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  trim: clamp(num(x?.trim, 0), -36, 12),
  comp: x?.comp !== false,
  drive: clamp(num(x?.drive, 0.2), 0, 1),
  driveType: pick(LISTS.driveType, x?.driveType, 'soft'),
  crunch: clamp(num(x?.crunch, 0), 0, 1),
  damp: clamp(num(x?.damp, 20000), 500, 20000),
  transients: clamp(num(x?.transients, 0), -1, 1),
  boom: clamp(num(x?.boom, 0), 0, 1),
  boomFreq: clamp(num(x?.boomFreq, 55), 30, 120),
  boomDecay: clamp(num(x?.boomDecay, 0.4), 0, 1),
  mix: clamp(num(x?.mix, 1), 0, 1),
  output: clamp(num(x?.output, 0), -36, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'trim',
  'comp',
  'drive',
  ['driveType', LISTS.driveType],
  'crunch',
  'damp',
  'transients',
  'boom',
  'boomFreq',
  'boomDecay',
  'mix',
  'output',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('drive', 'Drum Buss drive', 0, 1, '', false),
  kp('crunch', 'Drum Buss crunch', 0, 1, '', false),
  kp('damp', 'Drum Buss damp', 500, 20000, 'Hz', true),
  kp('transients', 'Drum Buss transients', -1, 1, '', false),
  kp('boom', 'Drum Buss boom', 0, 1, '', false),
  kp('mix', 'Drum Buss dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Punchy Kit', { drive: 0.3, crunch: 0.15, transients: 0.4, boom: 0.25, boomFreq: 55 }],
  ['Crushed Room', { driveType: 'hard', drive: 0.8, crunch: 0.6, damp: 6000, transients: -0.3, mix: 0.7 }],
  ['808 Boom', { drive: 0.15, boom: 0.6, boomFreq: 45, boomDecay: 0.7 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'drumBuss',
  about: 'Made for drum groups: trim, a compressor, drive (soft, medium or hard), crunch, damping and transients. Boom adds a low resonance tuned to the kick, with its own frequency and decay.',
  kind: {
    code: 17, name: 'Drum Buss', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
