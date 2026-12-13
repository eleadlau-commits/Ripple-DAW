// Console EQ (engine src/kinds/console_eq.rs, code 122): a large-format console channel's full
// EQ, of Ripple's own design: high and low pass, a low and a high band that are shelves or
// bells, two sweepable mid bells whose width narrows as their gain grows, a drive stage (M25:
// a class A stage, biased so it adds mostly the second harmonic) and an output gain. One of the five Classic dynamics and EQ devices (Live 13's Suite has such a
// set; these model no named product). Its kind, card and factory presets (docs/devices.md).
//
// Sources (published; no code copied): R. Bristow-Johnson, "Audio EQ Cookbook"; D. Self, Small
// Signal Audio Design (proportional Q). See THIRD_PARTY.md.

import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf } from './generated/consoleEq.js';
import { biquad, responseDb, fmtDb as db, fmtHz as hz, fmtPct as pct } from './classic-math.js';

// ---- Settings ----

export const consoleEqOf = settingsOf;

// ---- Its picture as numbers (console_eq.rs sections) ----

export const consoleQ = (q, dbv) => q * (0.6 + clamp(Math.abs(dbv) / 16, 0, 1));
export function consoleSections(s) {
  return [
    ...(s.highPass ? [biquad('highPass', s.hpFreq)] : []),
    biquad('lowPass', s.lpFreq),
    s.lowBell ? biquad('peak', s.lowFreq, s.low, consoleQ(0.9, s.low)) : biquad('lowShelf', s.lowFreq, s.low),
    biquad('peak', s.lowMidFreq, s.lowMid, consoleQ(s.lowMidQ, s.lowMid)),
    biquad('peak', s.highMidFreq, s.highMid, consoleQ(s.highMidQ, s.highMid)),
    s.highBell ? biquad('peak', s.highFreq, s.high, consoleQ(0.9, s.high)) : biquad('highShelf', s.highFreq, s.high),
  ];
}
// The response at `f` Hz, dB, the output included (console_eq.rs response_db).
export const consoleEqDb = (s, f) => responseDb(consoleSections(s), f, s.output);

// ---- Its card ----

function card({ device, fxKit, scope, grid, line, group, buttons, card: lay, on }) {
  return (x, live, commit) => {
    const d = device('Console EQ', 'console-eq', x.on, () => commit('Console EQ on/off', 'on', !x.on));
    const pic = scope('console-eq-curve', 220, 72);
    pic.title = 'The response, ±18 dB (the drive left out)';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H);
      const y = (v) => H / 2 - (clamp(v, -18, 18) / 18) * (H / 2 - 3);
      line(g, W, (fx) => consoleEqDb(s, 20 * 1000 ** fx), y, on(s, '#ffb86b'));
    };
    const { num: knob, flag } = fxKit(x, live, commit, 'Console EQ', draw);
    const gain = (label, k) => knob(label, k, { min: -16, max: 16, step: 0.1, reset: 0, show: db });
    const freq = (label, k, min, max, reset) => knob(label, k, { min, max, step: 0.02, reset, show: hz, log: true });
    const q = (label, k) => knob(label, k, { min: 0.4, max: 4, step: 0.01, reset: 1, show: (v) => v.toFixed(2), log: true });
    const filters = group('Filters',
      freq('High pass', 'hpFreq', 20, 400, 80), freq('Low pass', 'lpFreq', 3000, 20000, 20000),
      buttons(flag('HP', 'highPass', 'Switch the high pass in')),
    );
    const lows = group('Low',
      gain('Low', 'low'), freq('Low freq', 'lowFreq', 30, 450, 100),
      buttons(flag('Bell', 'lowBell', 'A bell rather than a shelf')),
      gain('Low mid', 'lowMid'), freq('LM freq', 'lowMidFreq', 200, 2500, 600), q('LM Q', 'lowMidQ'),
    );
    const highs = group('High',
      gain('High mid', 'highMid'), freq('HM freq', 'highMidFreq', 600, 7000, 2500), q('HM Q', 'highMidQ'),
      gain('High', 'high'), freq('High freq', 'highFreq', 1500, 16000, 8000),
      buttons(flag('Bell', 'highBell', 'A bell rather than a shelf')),
    );
    const out = group('Output',
      knob('Drive', 'drive', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      knob('Output', 'output', { min: -18, max: 18, step: 0.1, reset: 0, show: db }),
    );
    lay(d, pic, filters, lows, highs, out);
    draw(x);
    return d;
  };
}

export default registerDevice({
  ...generated,
  card,
});
