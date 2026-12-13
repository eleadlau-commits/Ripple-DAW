// MIDI Shaper (kind midiShaper): generated from its manifest (ripple_engine::kinds) by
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
  cc: [0, 127],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  sync: x?.sync == null ? true : !!x?.sync,
  rate: clamp(num(x?.rate, 1), 0.01, 40),
  beats: clamp(num(x?.beats, 4), 0.0625, 64),
  amount: clamp(num(x?.amount, 1), 0, 1),
  offset: clamp(num(x?.offset, 0), 0, 1),
  smooth: clamp(num(x?.smooth, 0), 0, 1),
  trigger: pick(LISTS.trigger, x?.trigger, 'retrigger'),
  cc: clamp(Math.round(num(x?.cc, 0)), 0, 127),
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
  'cc',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('rate', 'MIDI Shaper rate', 0.01, 40, 'Hz', true),
  kp('amount', 'MIDI Shaper amount', 0, 1, '', false),
  kp('offset', 'MIDI Shaper phase', 0, 1, '', false),
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'midi-shaper' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'midiShaper',
  about: 'A MIDI effect that draws a shape over time and uses it to move other controls. It runs free, starts again with each note, or plays once per note. Map it to any parameter on the track, or send it to the instrument as a MIDI CC. The notes pass through.',
  kind: {
    code: 38, name: 'MIDI Shaper', role: 'midi', settings: (x) => settingsOf(x),
    layout, params, modulator: true,
  },
  check,
};
