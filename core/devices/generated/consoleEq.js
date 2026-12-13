// Console EQ (kind consoleEq): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  hpFreq: [20, 400],
  lpFreq: [3000, 20000],
  low: [-16, 16],
  lowFreq: [30, 450],
  lowMid: [-16, 16],
  lowMidFreq: [200, 2500],
  lowMidQ: [0.4, 4],
  highMid: [-16, 16],
  highMidFreq: [600, 7000],
  highMidQ: [0.4, 4],
  high: [-16, 16],
  highFreq: [1500, 16000],
  drive: [0, 1],
  output: [-18, 18],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  highPass: !!x?.highPass,
  hpFreq: clamp(num(x?.hpFreq, 80), 20, 400),
  lpFreq: clamp(num(x?.lpFreq, 20000), 3000, 20000),
  low: clamp(num(x?.low, 0), -16, 16),
  lowFreq: clamp(num(x?.lowFreq, 100), 30, 450),
  lowBell: !!x?.lowBell,
  lowMid: clamp(num(x?.lowMid, 0), -16, 16),
  lowMidFreq: clamp(num(x?.lowMidFreq, 600), 200, 2500),
  lowMidQ: clamp(num(x?.lowMidQ, 1), 0.4, 4),
  highMid: clamp(num(x?.highMid, 0), -16, 16),
  highMidFreq: clamp(num(x?.highMidFreq, 2500), 600, 7000),
  highMidQ: clamp(num(x?.highMidQ, 1), 0.4, 4),
  high: clamp(num(x?.high, 0), -16, 16),
  highFreq: clamp(num(x?.highFreq, 8000), 1500, 16000),
  highBell: !!x?.highBell,
  drive: clamp(num(x?.drive, 0), 0, 1),
  output: clamp(num(x?.output, 0), -18, 18),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'highPass',
  'hpFreq',
  'lpFreq',
  'low',
  'lowFreq',
  'lowBell',
  'lowMid',
  'lowMidFreq',
  'lowMidQ',
  'highMid',
  'highMidFreq',
  'highMidQ',
  'high',
  'highFreq',
  'highBell',
  'drive',
  'output',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('low', 'Console EQ low', -16, 16, 'dB', false),
  kp('lowFreq', 'Console EQ low freq', 30, 450, 'Hz', true),
  kp('lowMid', 'Console EQ low mid', -16, 16, 'dB', false),
  kp('lowMidFreq', 'Console EQ low mid freq', 200, 2500, 'Hz', true),
  kp('highMid', 'Console EQ high mid', -16, 16, 'dB', false),
  kp('highMidFreq', 'Console EQ high mid freq', 600, 7000, 'Hz', true),
  kp('high', 'Console EQ high', -16, 16, 'dB', false),
  kp('highFreq', 'Console EQ high freq', 1500, 16000, 'Hz', true),
  kp('hpFreq', 'Console EQ high pass', 20, 400, 'Hz', true),
  kp('lpFreq', 'Console EQ low pass', 3000, 20000, 'Hz', true),
  kp('drive', 'Console EQ drive', 0, 1, '', false),
  kp('output', 'Console EQ output', -18, 18, 'dB', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Vocal Presence', { highPass: true, hpFreq: 90, lowMid: -3, lowMidFreq: 300, highMid: 3, highMidFreq: 3500, high: 2, highFreq: 10000 }],
  ['Kick Punch', { low: 5, lowFreq: 60, lowBell: true, lowMid: -5, lowMidFreq: 400, highMid: 3, highMidFreq: 3500 }],
  ['Snare Crack', { highPass: true, hpFreq: 70, low: 2, lowFreq: 200, lowBell: true, lowMid: -3, lowMidFreq: 700, high: 4, highFreq: 6000 }],
  ['Acoustic Air', { highPass: true, hpFreq: 60, lowMid: -2, lowMidFreq: 250, high: 3, highFreq: 12000 }],
  ['Driven Bus', { drive: 0.6, low: 1.5, high: 1.5, output: -2 }],
  ['Class A Drive', { drive: 0.75, output: -3 }],
  ['Warm Console', { drive: 0.35, low: 1, lowFreq: 100, high: 1, highFreq: 12000 }],
  ['Lo-Fi Band', { highPass: true, hpFreq: 300, lpFreq: 4000, highMid: 4, highMidFreq: 1800, drive: 0.5 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'console-eq', heard: { output: -18 } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'consoleEq',
  about: 'A large British console’s channel EQ: high and low pass, low and high bands that are shelves or bells, and two sweepable mids that narrow as you boost. Its class A drive warms the sound with mostly even harmonics, and an output gain sets the level.',
  kind: {
    code: 122, name: 'Console EQ', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
