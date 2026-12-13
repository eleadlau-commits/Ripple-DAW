// CV Triggers (instrument cvTriggers): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  note0: [0, 127],
  note1: [0, 127],
  note2: [0, 127],
  note3: [0, 127],
  note4: [0, 127],
  note5: [0, 127],
  note6: [0, 127],
  note7: [0, 127],
  out0: [0, 32],
  out1: [0, 32],
  out2: [0, 32],
  out3: [0, 32],
  out4: [0, 32],
  out5: [0, 32],
  out6: [0, 32],
  out7: [0, 32],
  length: [1, 200],
  level: [0, 10],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  note0: clamp(Math.round(num(x?.note0, 36)), 0, 127),
  note1: clamp(Math.round(num(x?.note1, 37)), 0, 127),
  note2: clamp(Math.round(num(x?.note2, 38)), 0, 127),
  note3: clamp(Math.round(num(x?.note3, 39)), 0, 127),
  note4: clamp(Math.round(num(x?.note4, 40)), 0, 127),
  note5: clamp(Math.round(num(x?.note5, 41)), 0, 127),
  note6: clamp(Math.round(num(x?.note6, 42)), 0, 127),
  note7: clamp(Math.round(num(x?.note7, 43)), 0, 127),
  out0: clamp(Math.round(num(x?.out0, 0)), 0, 32),
  out1: clamp(Math.round(num(x?.out1, 0)), 0, 32),
  out2: clamp(Math.round(num(x?.out2, 0)), 0, 32),
  out3: clamp(Math.round(num(x?.out3, 0)), 0, 32),
  out4: clamp(Math.round(num(x?.out4, 0)), 0, 32),
  out5: clamp(Math.round(num(x?.out5, 0)), 0, 32),
  out6: clamp(Math.round(num(x?.out6, 0)), 0, 32),
  out7: clamp(Math.round(num(x?.out7, 0)), 0, 32),
  gate: !!x?.gate,
  length: clamp(num(x?.length, 10), 1, 200),
  level: clamp(num(x?.level, 5), 0, 10),
  velocity: !!x?.velocity,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'note0',
  'note1',
  'note2',
  'note3',
  'note4',
  'note5',
  'note6',
  'note7',
  'out0',
  'out1',
  'out2',
  'out3',
  'out4',
  'out5',
  'out6',
  'out7',
  'gate',
  'length',
  'level',
  'velocity',
  'slot',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('note0', 'CV Triggers note 1', 0, 127, '', false),
  kp('note1', 'CV Triggers note 2', 0, 127, '', false),
  kp('note2', 'CV Triggers note 3', 0, 127, '', false),
  kp('note3', 'CV Triggers note 4', 0, 127, '', false),
  kp('note4', 'CV Triggers note 5', 0, 127, '', false),
  kp('note5', 'CV Triggers note 6', 0, 127, '', false),
  kp('note6', 'CV Triggers note 7', 0, 127, '', false),
  kp('note7', 'CV Triggers note 8', 0, 127, '', false),
  kp('length', 'CV Triggers length', 1, 200, 'ms', false),
  kp('level', 'CV Triggers level', 0, 10, 'V', false),
];

// Settings as the engine's numbers, in layout order.
export const floatsOf = (s) => [
  s.note0,
  s.note1,
  s.note2,
  s.note3,
  s.note4,
  s.note5,
  s.note6,
  s.note7,
  s.out0,
  s.out1,
  s.out2,
  s.out3,
  s.out4,
  s.out5,
  s.out6,
  s.out7,
  s.gate ? 1 : 0,
  s.length,
  s.level,
  s.velocity ? 1 : 0,
  0,
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Eight Triggers', { out0: 3, out1: 4, out2: 5, out3: 6, out4: 7, out5: 8, out6: 9, out7: 10 }],
  ['Three Drum Modules', { out0: 3, note1: 38, out1: 4, note2: 42, out2: 5 }],
  ['Gates', { gate: true, out0: 3, out1: 4, out2: 5, out3: 6 }],
];

// Its entry for registerInstrument (core/devices/registry.js), but for its card.
export default {
  key: 'cvTriggers', name: 'CV Triggers', code: 20,
  about: 'Plays modular drum modules from the track’s notes. Each of eight triggers answers one note with a pulse on an interface output: a short trigger, or a gate held as long as the note, at a level that can follow velocity. Desktop app only.',
  tags: 'instrument cv modular eurorack trigger gate drums tools',
  of: (x) => settingsOf(x),
  floats: (s) => floatsOf(s),
  device: { code: 128, layout, params },
  presets,
};
