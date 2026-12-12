// Program EQ (engine src/kinds/program_eq.rs, code 123): a broad, gentle EQ of the passive
// "program" kind, of Ripple's own design: a low boost and a low cut at one chosen frequency
// (together they lift the deep lows and scoop just above), a high bell with a width, a high cut
// shelf, and a warm output stage. One of the five Classic dynamics and EQ devices (these model
// no named product). Its kind, card and factory presets (docs/devices.md).
//
// Sources (published; no code copied): R. Bristow-Johnson, "Audio EQ Cookbook" (shelves with a
// gentle slope, bells); D. Self, Small Signal Audio Design, ch. 15. See THIRD_PARTY.md.

import { registerDevice, kp, num, clamp, pick } from './registry.js';
import { biquad, responseDb, fmtDb as db, fmtHz as hz, fmtPct as pct } from './classic-math.js';

// program_eq.rs LOW_FREQS, HIGH_FREQS, CUT_FREQS (sent as their index).
export const PROGRAM_LOW_FREQS = [20, 30, 60, 100];
export const PROGRAM_HIGH_FREQS = [3000, 4000, 5000, 8000, 10000, 12000, 16000];
export const PROGRAM_CUT_FREQS = [5000, 10000, 20000];

// ---- Settings ----

export function programEqOf(x) {
  const step = (v) => clamp(num(v, 0), 0, 10);
  return {
    on: x?.on !== false,
    lowFreq: pick(PROGRAM_LOW_FREQS, num(x?.lowFreq, 60), 60),
    lowBoost: step(x?.lowBoost),
    lowCut: step(x?.lowCut),
    highFreq: pick(PROGRAM_HIGH_FREQS, num(x?.highFreq, 8000), 8000),
    highBoost: step(x?.highBoost),
    highWidth: clamp(num(x?.highWidth, 0.5), 0, 1),
    cutFreq: pick(PROGRAM_CUT_FREQS, num(x?.cutFreq, 10000), 10000),
    highCut: step(x?.highCut),
    drive: clamp(num(x?.drive, 0), 0, 1),
    output: clamp(num(x?.output, 0), -18, 18),
  };
}

// ---- Its picture as numbers (program_eq.rs sections) ----

export function programSections(s) {
  return [
    biquad('lowShelf', s.lowFreq * 1.2, 1.5 * s.lowBoost, 0.707, 0.5),
    biquad('lowShelf', s.lowFreq * 3, -s.lowCut, 0.707, 0.8),
    biquad('peak', s.highFreq, 1.6 * s.highBoost, 2.4 - 2 * s.highWidth),
    biquad('highShelf', s.cutFreq, -1.6 * s.highCut, 0.707, 0.6),
  ];
}
export const programEqDb = (s, f) => responseDb(programSections(s), f, s.output);

// ---- Its card ----

const steps = (v) => v.toFixed(1);
const names = (list) => Object.fromEntries(list.map((f) => [f, hz(f)]));

function card({ device, fxKit, scope, grid, line, group, card: lay, on }) {
  return (x, live, commit) => {
    const d = device('Program EQ', 'program-eq', x.on, () => commit('Program EQ on/off', 'on', !x.on));
    const pic = scope('program-eq-curve', 200, 72);
    pic.title = 'The response, ±18 dB (the warmth left out)';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H);
      const y = (v) => H / 2 - (clamp(v, -18, 18) / 18) * (H / 2 - 3);
      line(g, W, (fx) => programEqDb(s, 20 * 1000 ** fx), y, on(s, '#e8c170'));
    };
    const { num: knob, choice } = fxKit(x, live, commit, 'Program EQ', draw);
    const stepKnob = (label, k) => knob(label, k, { min: 0, max: 10, step: 0.05, reset: 0, show: steps });
    const low = group('Low',
      choice('Freq', 'lowFreq', PROGRAM_LOW_FREQS, names(PROGRAM_LOW_FREQS), 'Where the low boost and cut sit'),
      stepKnob('Boost', 'lowBoost'), stepKnob('Cut', 'lowCut'),
    );
    const high = group('High',
      choice('Freq', 'highFreq', PROGRAM_HIGH_FREQS, names(PROGRAM_HIGH_FREQS), 'Where the high bell sits'),
      stepKnob('Boost', 'highBoost'),
      knob('Width', 'highWidth', { min: 0, max: 1, step: 0.005, reset: 0.5, show: (v) => (v < 0.34 ? 'Sharp' : v > 0.66 ? 'Broad' : 'Medium') }),
      choice('Cut at', 'cutFreq', PROGRAM_CUT_FREQS, names(PROGRAM_CUT_FREQS), 'Where the high cut shelf starts'),
      stepKnob('Cut', 'highCut'),
    );
    const out = group('Output',
      knob('Warmth', 'drive', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      knob('Output', 'output', { min: -18, max: 18, step: 0.1, reset: 0, show: db }),
    );
    lay(d, pic, low, high, out);
    draw(x);
    return d;
  };
}

export default registerDevice({
  key: 'programEq',
  about: 'A broad, gentle EQ of the passive kind. Boost and cut the lows at the same frequency to lift the deep end and scoop just above it. A high bell with a width, a high cut and a warm output stage finish it.',
  kind: {
    code: 123, name: 'Program EQ', role: 'audio', settings: (x) => programEqOf(x),
    // ProgramEqSettings::from_floats order; the frequencies go as their index.
    layout: ['on', ['lowFreq', PROGRAM_LOW_FREQS], 'lowBoost', 'lowCut', ['highFreq', PROGRAM_HIGH_FREQS], 'highBoost', 'highWidth', ['cutFreq', PROGRAM_CUT_FREQS], 'highCut', 'drive', 'output'],
    params: [
      kp('lowBoost', 'Program EQ low boost', 0, 10), kp('lowCut', 'Program EQ low cut', 0, 10),
      kp('highBoost', 'Program EQ high boost', 0, 10), kp('highWidth', 'Program EQ high width', 0, 1),
      kp('highCut', 'Program EQ high cut', 0, 10), kp('drive', 'Program EQ warmth', 0, 1), kp('output', 'Program EQ output', -18, 18, 'dB'),
    ],
  },
  card,
  check: { card: 'program-eq', heard: { output: -18 } },
  presets: [
    ['Low End Trick', { lowFreq: 60, lowBoost: 5, lowCut: 4 }],
    ['Kick Thump', { lowFreq: 30, lowBoost: 6, highFreq: 4000, highBoost: 2 }],
    ['Vocal Air', { highFreq: 12000, highBoost: 4, highWidth: 0.8, drive: 0.2 }],
    ['Silky Top', { highFreq: 10000, highBoost: 3, highWidth: 1, cutFreq: 20000, highCut: 2 }],
    ['Warm Master', { lowFreq: 30, lowBoost: 2, highFreq: 16000, highBoost: 2, highWidth: 1, drive: 0.35 }],
    ['Vintage Dull', { cutFreq: 5000, highCut: 6, drive: 0.6 }],
  ],
});
