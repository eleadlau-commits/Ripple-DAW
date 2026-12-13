// Pitch (kind midiPitch): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  mode: ['block', 'fold', 'limit'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  pitch: [-48, 48],
  lowest: [0, 127],
  range: [0, 127],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  pitch: clamp(Math.round(num(x?.pitch, 0)), -48, 48),
  lowest: clamp(Math.round(num(x?.lowest, 0)), 0, 127),
  range: clamp(Math.round(num(x?.range, 127)), 0, 127),
  mode: pick(LISTS.mode, x?.mode, 'block'),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'pitch',
  'lowest',
  'range',
  ['mode', LISTS.mode],
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('pitch', 'Pitch transpose', -48, 48, 'st', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Octave Up', { pitch: 12 }],
  ['Octave Down', { pitch: -12 }],
  ['Bass Range', { lowest: 28, range: 24, mode: 'fold' }],
  ['Fifth Up', { pitch: 7 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'midi-pitch' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'midiPitch',
  about: 'Transposes notes by up to four octaves either way and keeps them inside a range. A note outside Lowest and Range is blocked, folded by octaves into the range, or held at its edge. Each note’s own expression goes with it.',
  kind: {
    code: 41, name: 'Pitch', role: 'midi', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
