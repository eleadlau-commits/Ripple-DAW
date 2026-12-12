// Console EQ (engine src/kinds/console_eq.rs, code 122): a large-format console channel's full
// EQ, of Ripple's own design: high and low pass, a low and a high band that are shelves or
// bells, two sweepable mid bells whose width narrows as their gain grows, a drive stage (M25:
// a class A stage, biased so it adds mostly the second harmonic) and an output gain. One of the five Classic dynamics and EQ devices (Live 13's Suite has such a
// set; these model no named product). Its kind, card and factory presets (docs/devices.md).
//
// Sources (published; no code copied): R. Bristow-Johnson, "Audio EQ Cookbook"; D. Self, Small
// Signal Audio Design (proportional Q). See THIRD_PARTY.md.

import { registerDevice, kp, num, clamp } from './registry.js';
import { biquad, responseDb, fmtDb as db, fmtHz as hz, fmtPct as pct } from './classic-math.js';

// ---- Settings ----

export function consoleEqOf(x) {
  return {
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
  };
}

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
  key: 'consoleEq',
  about: 'A large British console’s channel EQ: high and low pass, low and high bands that are shelves or bells, and two sweepable mids that narrow as you boost. Its class A drive warms the sound with mostly even harmonics, and an output gain sets the level.',
  kind: {
    code: 122, name: 'Console EQ', role: 'audio', settings: (x) => consoleEqOf(x),
    // ConsoleEqSettings::from_floats order.
    layout: ['on', 'highPass', 'hpFreq', 'lpFreq', 'low', 'lowFreq', 'lowBell', 'lowMid', 'lowMidFreq', 'lowMidQ', 'highMid', 'highMidFreq', 'highMidQ', 'high', 'highFreq', 'highBell', 'drive', 'output'],
    params: [
      kp('low', 'Console EQ low', -16, 16, 'dB'), kp('lowFreq', 'Console EQ low freq', 30, 450, 'Hz', true),
      kp('lowMid', 'Console EQ low mid', -16, 16, 'dB'), kp('lowMidFreq', 'Console EQ low mid freq', 200, 2500, 'Hz', true),
      kp('highMid', 'Console EQ high mid', -16, 16, 'dB'), kp('highMidFreq', 'Console EQ high mid freq', 600, 7000, 'Hz', true),
      kp('high', 'Console EQ high', -16, 16, 'dB'), kp('highFreq', 'Console EQ high freq', 1500, 16000, 'Hz', true),
      kp('hpFreq', 'Console EQ high pass', 20, 400, 'Hz', true), kp('lpFreq', 'Console EQ low pass', 3000, 20000, 'Hz', true),
      kp('drive', 'Console EQ drive', 0, 1), kp('output', 'Console EQ output', -18, 18, 'dB'),
    ],
  },
  card,
  check: { card: 'console-eq', heard: { output: -18 } },
  presets: [
    ['Vocal Presence', { highPass: true, hpFreq: 90, lowMid: -3, lowMidFreq: 300, highMid: 3, highMidFreq: 3500, high: 2, highFreq: 10000 }],
    ['Kick Punch', { low: 5, lowFreq: 60, lowBell: true, lowMid: -5, lowMidFreq: 400, highMid: 3, highMidFreq: 3500 }],
    ['Snare Crack', { highPass: true, hpFreq: 70, low: 2, lowFreq: 200, lowBell: true, lowMid: -3, lowMidFreq: 700, high: 4, highFreq: 6000 }],
    ['Acoustic Air', { highPass: true, hpFreq: 60, lowMid: -2, lowMidFreq: 250, high: 3, highFreq: 12000 }],
    ['Driven Bus', { drive: 0.6, low: 1.5, high: 1.5, output: -2 }],
    ['Class A Drive', { drive: 0.75, output: -3 }],
    ['Warm Console', { drive: 0.35, low: 1, lowFreq: 100, high: 1, highFreq: 12000 }],
    ['Lo-Fi Band', { highPass: true, hpFreq: 300, lpFreq: 4000, highMid: 4, highMidFreq: 1800, drive: 0.5 }],
  ],
});
