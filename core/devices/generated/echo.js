// Echo (kind echo): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  mode: ['stereo', 'pingPong', 'midSide'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  beatsL: [0.015625, 8],
  beatsR: [0.015625, 8],
  timeL: [1, 5000],
  timeR: [1, 5000],
  feedback: [0, 1.1],
  input: [-24, 24],
  highPass: [20, 4000],
  lowPass: [200, 20000],
  resonance: [0, 1],
  wow: [0, 1],
  flutter: [0, 1],
  rate: [0.05, 10],
  noise: [0, 1],
  reverb: [0, 1],
  decay: [0, 1],
  duck: [0, 1],
  duckRelease: [10, 3000],
  width: [0, 2],
  mix: [0, 1],
  output: [-36, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  sync: x?.sync !== false,
  beatsL: clamp(num(x?.beatsL, 0.75), 0.015625, 8),
  beatsR: clamp(num(x?.beatsR, 0.75), 0.015625, 8),
  timeL: clamp(num(x?.timeL, 375), 1, 5000),
  timeR: clamp(num(x?.timeR, 375), 1, 5000),
  link: x?.link !== false,
  feedback: clamp(num(x?.feedback, 0.45), 0, 1.1),
  input: clamp(num(x?.input, 0), -24, 24),
  mode: pick(LISTS.mode, x?.mode, 'stereo'),
  highPass: clamp(num(x?.highPass, 80), 20, 4000),
  lowPass: clamp(num(x?.lowPass, 8000), 200, 20000),
  resonance: clamp(num(x?.resonance, 0.1), 0, 1),
  wow: clamp(num(x?.wow, 0.15), 0, 1),
  flutter: clamp(num(x?.flutter, 0.1), 0, 1),
  rate: clamp(num(x?.rate, 0.6), 0.05, 10),
  noise: clamp(num(x?.noise, 0), 0, 1),
  reverb: clamp(num(x?.reverb, 0), 0, 1),
  decay: clamp(num(x?.decay, 0.5), 0, 1),
  reverbLoop: !!x?.reverbLoop,
  duck: clamp(num(x?.duck, 0), 0, 1),
  duckRelease: clamp(num(x?.duckRelease, 250), 10, 3000),
  width: clamp(num(x?.width, 1), 0, 2),
  mix: clamp(num(x?.mix, 0.35), 0, 1),
  output: clamp(num(x?.output, 0), -36, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'sync',
  'beatsL',
  'beatsR',
  'timeL',
  'timeR',
  'link',
  'feedback',
  'input',
  ['mode', LISTS.mode],
  'highPass',
  'lowPass',
  'resonance',
  'wow',
  'flutter',
  'rate',
  'noise',
  'reverb',
  'decay',
  'reverbLoop',
  'duck',
  'duckRelease',
  'width',
  'mix',
  'output',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('feedback', 'Echo feedback', 0, 1.1, '', false),
  kp('lowPass', 'Echo low pass', 200, 20000, 'Hz', true),
  kp('highPass', 'Echo high pass', 20, 4000, 'Hz', true),
  kp('wow', 'Echo wow', 0, 1, '', false),
  kp('reverb', 'Echo reverb', 0, 1, '', false),
  kp('mix', 'Echo dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Tape Slap', { sync: false, timeL: 110, feedback: 0.15, wow: 0.3, flutter: 0.25, noise: 0.1, lowPass: 5000, mix: 0.3 }],
  ['Dub Delay', { beatsL: 0.75, feedback: 0.8, highPass: 300, lowPass: 2500, resonance: 0.35, reverb: 0.3, reverbLoop: true, mix: 0.4 }],
  ['Ping-Pong Eighths', { beatsL: 0.5, mode: 'pingPong', feedback: 0.5, wow: 0.05, flutter: 0.02, mix: 0.3 }],
  ['Ducked Vocal Echo', { beatsL: 0.75, beatsR: 1, link: false, feedback: 0.4, duck: 0.8, mix: 0.35 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'echo',
  about: 'A tape-style delay: two times (on the beat or free), stereo, ping-pong or mid/side, with filters, wow, flutter and hiss in the loop. A reverb sits inside or after the echoes, ducking clears space while you play, and feedback past 100% saturates instead of running away.',
  kind: {
    code: 16, name: 'Echo', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
