// CV Shaper (kind cvShaper): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  trigger: ['free', 'retrigger', 'oneShot'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  rate: [0.01, 40],
  beats: [0.0625, 64],
  amount: [0, 1],
  offset: [0, 1],
  smooth: [0, 1],
  level: [0, 10],
  cvOffset: [-10, 10],
  out: [0, 32],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  sync: x?.sync == null ? true : !!x?.sync,
  rate: clamp(num(x?.rate, 1), 0.01, 40),
  beats: clamp(num(x?.beats, 4), 0.0625, 64),
  amount: clamp(num(x?.amount, 1), 0, 1),
  offset: clamp(num(x?.offset, 0), 0, 1),
  smooth: clamp(num(x?.smooth, 0), 0, 1),
  trigger: pick(LISTS.trigger, x?.trigger, 'free'),
  level: clamp(num(x?.level, 5), 0, 10),
  cvOffset: clamp(num(x?.cvOffset, 0), -10, 10),
  bipolar: !!x?.bipolar,
  out: clamp(Math.round(num(x?.out, 0)), 0, 32),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'sync',
  'rate',
  'beats',
  'amount',
  'offset',
  'count',
  'smooth',
  ['trigger', LISTS.trigger],
  'level',
  'cvOffset',
  'bipolar',
  'out',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('rate', 'CV Shaper rate', 0.01, 40, 'Hz', true),
  kp('amount', 'CV Shaper amount', 0, 1, '', false),
  kp('offset', 'CV Shaper phase', 0, 1, '', false),
  kp('smooth', 'CV Shaper smooth', 0, 1, '', false),
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'cv-shaper' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'cvShaper',
  about: 'A shape you draw, sent to an interface output as a control voltage. It runs free, starts again with each note, or plays once per note and holds its end, which makes a multi-stage envelope for a modular voice. Desktop app only.',
  kind: {
    code: 115, name: 'CV Shaper', role: 'audio', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  check,
};
