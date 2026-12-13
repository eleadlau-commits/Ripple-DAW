// Cabinet (kind cabinet): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  speaker: ['1x12', '2x12', '4x12', '4x10', '4x10bass'],
  mic: ['dynamic', 'condenser'],
  position: ['near', 'offAxis', 'far'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  mix: [0, 1],
  output: [-36, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  speaker: pick(LISTS.speaker, x?.speaker, '2x12'),
  mic: pick(LISTS.mic, x?.mic, 'dynamic'),
  position: pick(LISTS.position, x?.position, 'near'),
  mix: clamp(num(x?.mix, 1), 0, 1),
  output: clamp(num(x?.output, 0), -36, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['speaker', LISTS.speaker],
  ['mic', LISTS.mic],
  ['position', LISTS.position],
  'mix',
  'output',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('mix', 'Cabinet dry/wet', 0, 1, '', false),
  kp('output', 'Cabinet output', -36, 12, 'dB', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['4x12 Close', { speaker: '4x12' }],
  ['2x12 Room', { speaker: '2x12', mic: 'condenser', position: 'far' }],
  ['1x12 Off Axis', { speaker: '1x12', position: 'offAxis' }],
  ['Bass 4x10', { speaker: '4x10bass' }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'cabinet',
  about: 'A guitar speaker cabinet and the microphone in front of it. Pick the speaker (1×12 up to 4×12, or a bass 4×10), a dynamic or condenser mic, and where it sits.',
  kind: {
    code: 26, name: 'Cabinet', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
