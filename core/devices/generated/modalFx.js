// Modal Resonator (kind modalFx): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  body: ['string', 'beam', 'marimba', 'membrane', 'plate', 'pipe'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  note: [12, 108],
  inharmonicity: [-1, 1],
  material: [0, 1],
  brightness: [0, 1],
  decay: [0, 1],
  position: [0, 1],
  spread: [0, 1],
  modes: [4, 64],
  mix: [0, 1],
  gain: [-60, 24],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  note: clamp(num(x?.note, 48), 12, 108),
  body: pick(LISTS.body, x?.body, 'string'),
  inharmonicity: clamp(num(x?.inharmonicity, 0), -1, 1),
  material: clamp(num(x?.material, 0.3), 0, 1),
  brightness: clamp(num(x?.brightness, 0.6), 0, 1),
  decay: clamp(num(x?.decay, 0.45), 0, 1),
  position: clamp(num(x?.position, 0.3), 0, 1),
  spread: clamp(num(x?.spread, 0.4), 0, 1),
  modes: clamp(Math.round(num(x?.modes, 32)), 4, 64),
  mix: clamp(num(x?.mix, 0.5), 0, 1),
  gain: clamp(num(x?.gain, 0), -60, 24),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'note',
  ['body', LISTS.body],
  'inharmonicity',
  'material',
  'brightness',
  'decay',
  'position',
  'spread',
  'modes',
  'mix',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('note', 'Modal Resonator note', 12, 108, 'st', false),
  kp('inharmonicity', 'Modal Resonator inharmonicity', -1, 1, '', false),
  kp('material', 'Modal Resonator material', 0, 1, '', false),
  kp('brightness', 'Modal Resonator brightness', 0, 1, '', false),
  kp('decay', 'Modal Resonator decay', 0, 1, '', false),
  kp('position', 'Modal Resonator position', 0, 1, '', false),
  kp('spread', 'Modal Resonator spread', 0, 1, '', false),
  kp('mix', 'Modal Resonator dry/wet', 0, 1, '', false),
  kp('gain', 'Modal Resonator gain', -60, 24, 'dB', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['String Body', { body: 'string', note: 48, decay: 0.5, mix: 0.4 }],
  ['Metal Plate', { body: 'plate', note: 43, material: 0.9, decay: 0.7, mix: 0.35 }],
  ['Drum Shell', { body: 'membrane', note: 40, material: 0.3, decay: 0.35, mix: 0.3 }],
  ['Tuned Pipes', { body: 'pipe', note: 55, material: 0.6, decay: 0.6, brightness: 0.4, mix: 0.5 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'modalfx', heard: { mix: 1, gain: -24 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'modalFx',
  about: 'Lets any sound strike a bank of up to 64 resonating modes, shaped like a string, a beam, a marimba bar, a membrane, a plate or a pipe. Tune it to a note and drums or noise ring like a pitched instrument. Odd and even modes are spread to the left and right.',
  kind: {
    code: 94, name: 'Modal Resonator', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
