// Filter Delay (kind filterDelay): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  dry: [0, 1],
  time1: [1, 16],
  ms1: [1, 3000],
  feedback1: [0, 0.95],
  freq1: [50, 18000],
  width1: [0.2, 6],
  pan1: [-1, 1],
  volume1: [0, 1],
  time2: [1, 16],
  ms2: [1, 3000],
  feedback2: [0, 0.95],
  freq2: [50, 18000],
  width2: [0.2, 6],
  pan2: [-1, 1],
  volume2: [0, 1],
  time3: [1, 16],
  ms3: [1, 3000],
  feedback3: [0, 0.95],
  freq3: [50, 18000],
  width3: [0.2, 6],
  pan3: [-1, 1],
  volume3: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  dry: clamp(num(x?.dry, 1), 0, 1),
  on1: x?.on1 == null ? true : !!x?.on1,
  sync1: x?.sync1 !== false,
  time1: clamp(Math.round(num(x?.time1, 3)), 1, 16),
  ms1: clamp(num(x?.ms1, 250), 1, 3000),
  feedback1: clamp(num(x?.feedback1, 0.5), 0, 0.95),
  freq1: clamp(num(x?.freq1, 800), 50, 18000),
  width1: clamp(num(x?.width1, 2), 0.2, 6),
  pan1: clamp(num(x?.pan1, -1), -1, 1),
  volume1: clamp(num(x?.volume1, 0.8), 0, 1),
  on2: x?.on2 == null ? false : !!x?.on2,
  sync2: x?.sync2 !== false,
  time2: clamp(Math.round(num(x?.time2, 4)), 1, 16),
  ms2: clamp(num(x?.ms2, 250), 1, 3000),
  feedback2: clamp(num(x?.feedback2, 0.5), 0, 0.95),
  freq2: clamp(num(x?.freq2, 1500), 50, 18000),
  width2: clamp(num(x?.width2, 2), 0.2, 6),
  pan2: clamp(num(x?.pan2, 0), -1, 1),
  volume2: clamp(num(x?.volume2, 0.8), 0, 1),
  on3: x?.on3 == null ? true : !!x?.on3,
  sync3: x?.sync3 !== false,
  time3: clamp(Math.round(num(x?.time3, 5)), 1, 16),
  ms3: clamp(num(x?.ms3, 250), 1, 3000),
  feedback3: clamp(num(x?.feedback3, 0.5), 0, 0.95),
  freq3: clamp(num(x?.freq3, 2500), 50, 18000),
  width3: clamp(num(x?.width3, 2), 0.2, 6),
  pan3: clamp(num(x?.pan3, 1), -1, 1),
  volume3: clamp(num(x?.volume3, 0.8), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'dry',
  'on1',
  'sync1',
  'time1',
  'ms1',
  'feedback1',
  'freq1',
  'width1',
  'pan1',
  'volume1',
  'on2',
  'sync2',
  'time2',
  'ms2',
  'feedback2',
  'freq2',
  'width2',
  'pan2',
  'volume2',
  'on3',
  'sync3',
  'time3',
  'ms3',
  'feedback3',
  'freq3',
  'width3',
  'pan3',
  'volume3',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('dry', 'Filter Delay dry', 0, 1, '', false),
  kp('freq1', 'Filter Delay L freq', 50, 18000, 'Hz', true),
  kp('feedback1', 'Filter Delay L feedback', 0, 0.95, '', false),
  kp('volume1', 'Filter Delay L volume', 0, 1, '', false),
  kp('freq2', 'Filter Delay L+R freq', 50, 18000, 'Hz', true),
  kp('feedback2', 'Filter Delay L+R feedback', 0, 0.95, '', false),
  kp('volume2', 'Filter Delay L+R volume', 0, 1, '', false),
  kp('freq3', 'Filter Delay R freq', 50, 18000, 'Hz', true),
  kp('feedback3', 'Filter Delay R feedback', 0, 0.95, '', false),
  kp('volume3', 'Filter Delay R volume', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Ping Pong Bands', { time1: 3, time3: 6, feedback1: 0.6, feedback3: 0.6 }],
  ['Telephone Echo', { on2: true, on1: false, on3: false, freq2: 1500, width2: 1, time2: 4, feedback2: 0.55 }],
  ['Dub Spread', { on2: true, freq1: 400, freq2: 1200, freq3: 3000, time1: 3, time2: 4, time3: 6, feedback1: 0.7, feedback2: 0.6, feedback3: 0.7, dry: 0.8 }],
  ['Slapback Lows', { sync1: false, ms1: 90, sync3: false, ms3: 120, freq1: 300, freq3: 300, feedback1: 0.2, feedback3: 0.2 }],
  ['Shimmer Tails', { freq1: 5000, freq3: 7000, width1: 1, width3: 1, feedback1: 0.8, feedback3: 0.8, time1: 6, time3: 8 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'filter-delay', heard: { dry: 0, on1: false, on3: false } };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'filterDelay',
  about: 'Three delays, each behind its own band-pass filter. Line 1 hears the left input, line 2 both, and line 3 the right. Each line has its own time (on the beat or in ms), feedback through its filter, pan and level; the dry sound has its own level too.',
  kind: {
    code: 30, name: 'Filter Delay', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
