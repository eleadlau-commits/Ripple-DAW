// Program EQ (engine src/kinds/program_eq.rs, code 123): a broad, gentle EQ of the passive
// "program" kind, of Ripple's own design: a low boost and a low cut at one chosen frequency
// (together they lift the deep lows and scoop just above), a high bell with a width, a high cut
// shelf, and a warm output stage. One of the five Classic dynamics and EQ devices (these model
// no named product). Its kind, card and factory presets (docs/devices.md).
//
// Sources (published; no code copied): R. Bristow-Johnson, "Audio EQ Cookbook" (shelves with a
// gentle slope, bells); D. Self, Small Signal Audio Design, ch. 15. See THIRD_PARTY.md.

import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf, LISTS } from './generated/programEq.js';
import { biquad, responseDb, fmtDb as db, fmtHz as hz, fmtPct as pct } from './classic-math.js';

// program_eq.rs LOW_FREQS, HIGH_FREQS, CUT_FREQS (sent as their index).
export const PROGRAM_LOW_FREQS = LISTS.lowFreq;
export const PROGRAM_HIGH_FREQS = LISTS.highFreq;
export const PROGRAM_CUT_FREQS = LISTS.cutFreq;

// ---- Settings ----

export const programEqOf = settingsOf;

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
  ...generated,
  card,
});
