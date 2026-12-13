// Patch Instrument (instrument pdInstrument): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  p1: [0, 1],
  p2: [0, 1],
  p3: [0, 1],
  p4: [0, 1],
  p5: [0, 1],
  p6: [0, 1],
  p7: [0, 1],
  p8: [0, 1],
  p9: [0, 1],
  p10: [0, 1],
  p11: [0, 1],
  p12: [0, 1],
  p13: [0, 1],
  p14: [0, 1],
  p15: [0, 1],
  p16: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  p1: clamp(num(x?.p1, 0.03807615230460922), 0, 1),
  p2: clamp(num(x?.p2, 0.24050632911392406), 0, 1),
  p3: clamp(num(x?.p3, 0.5), 0, 1),
  p4: clamp(num(x?.p4, 0), 0, 1),
  p5: clamp(num(x?.p5, 0), 0, 1),
  p6: clamp(num(x?.p6, 0), 0, 1),
  p7: clamp(num(x?.p7, 0), 0, 1),
  p8: clamp(num(x?.p8, 0), 0, 1),
  p9: clamp(num(x?.p9, 0), 0, 1),
  p10: clamp(num(x?.p10, 0), 0, 1),
  p11: clamp(num(x?.p11, 0), 0, 1),
  p12: clamp(num(x?.p12, 0), 0, 1),
  p13: clamp(num(x?.p13, 0), 0, 1),
  p14: clamp(num(x?.p14, 0), 0, 1),
  p15: clamp(num(x?.p15, 0), 0, 1),
  p16: clamp(num(x?.p16, 0), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'patch0',
  'patch1',
  'patch2',
  'patch3',
  'p1',
  'p2',
  'p3',
  'p4',
  'p5',
  'p6',
  'p7',
  'p8',
  'p9',
  'p10',
  'p11',
  'p12',
  'p13',
  'p14',
  'p15',
  'p16',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('p1', 'Parameter 1', 0, 1, '', false),
  kp('p2', 'Parameter 2', 0, 1, '', false),
  kp('p3', 'Parameter 3', 0, 1, '', false),
  kp('p4', 'Parameter 4', 0, 1, '', false),
  kp('p5', 'Parameter 5', 0, 1, '', false),
  kp('p6', 'Parameter 6', 0, 1, '', false),
  kp('p7', 'Parameter 7', 0, 1, '', false),
  kp('p8', 'Parameter 8', 0, 1, '', false),
  kp('p9', 'Parameter 9', 0, 1, '', false),
  kp('p10', 'Parameter 10', 0, 1, '', false),
  kp('p11', 'Parameter 11', 0, 1, '', false),
  kp('p12', 'Parameter 12', 0, 1, '', false),
  kp('p13', 'Parameter 13', 0, 1, '', false),
  kp('p14', 'Parameter 14', 0, 1, '', false),
  kp('p15', 'Parameter 15', 0, 1, '', false),
  kp('p16', 'Parameter 16', 0, 1, '', false),
];

// Settings as the engine's numbers, in layout order.
export const floatsOf = (s) => [
  0,
  0,
  0,
  0,
  s.p1,
  s.p2,
  s.p3,
  s.p4,
  s.p5,
  s.p6,
  s.p7,
  s.p8,
  s.p9,
  s.p10,
  s.p11,
  s.p12,
  s.p13,
  s.p14,
  s.p15,
  s.p16,
];

// Its entry for registerInstrument (core/devices/registry.js), but for its card.
export default {
  key: 'pdInstrument', name: 'Patch Instrument', code: 15,
  about: 'A Pure Data patch as the track’s instrument. Notes and controllers go into the patch, and its audio output is the track’s sound. Its param receivers become the device’s knobs. It plays in the browser and the desktop app.',
  tags: 'instrument patch pure data pd max for live synth',
  of: (x) => settingsOf(x),
  floats: (s) => floatsOf(s),
  device: { code: 109, layout, params },
};
