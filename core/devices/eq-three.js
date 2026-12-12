// EQ Three (engine src/kinds/eq_three.rs, code 88): a DJ-style EQ. Linkwitz-Riley crossovers
// (24 or 48 dB per octave) split the sound into low, mid and high bands; each has a gain from
// off (a kill) to +6 dB and a switch. Its kind, card and factory presets (docs/devices.md),
// registered by one line in index.js.
//
// Sources (published; no code copied): S. H. Linkwitz, "Active crossover networks for
// noncoincident drivers", JAES 24(1), 1976; D. Self, The Design of Active Crossovers (2011). See
// THIRD_PARTY.md.

import { registerDevice, kp, num, clamp, pick } from './registry.js';

export const EQ3_SLOPES = ['24', '48'];
// A gain at or below this is off (eq_three.rs KILL_DB).
export const EQ3_KILL = -70;

// ---- Settings ----

const gain = (v) => clamp(num(v, 0), EQ3_KILL, 6);
export function eqThreeOf(x) {
  return {
    on: x?.on !== false,
    low: gain(x?.low),
    mid: gain(x?.mid),
    high: gain(x?.high),
    freqLow: clamp(num(x?.freqLow, 250), 50, 5000),
    freqHigh: clamp(num(x?.freqHigh, 2500), 200, 18000),
    lowOn: x?.lowOn !== false,
    midOn: x?.midOn !== false,
    highOn: x?.highOn !== false,
    slope: pick(EQ3_SLOPES, String(x?.slope ?? '24'), '24'),
  };
}

// ---- Its picture as numbers ----

// A band's gain (0 when killed or off).
export const eq3Gain = (db, on) => (!on || db <= EQ3_KILL ? 0 : 10 ** (db / 20));

// The response at `f` Hz, dB (eq_three.rs: the three Linkwitz-Riley bands are in phase, so their
// magnitudes add): low = LP(f1), mid = HP(f1)·LP(f2), high = HP(f1)·HP(f2).
export function eqThreeDb(s, f) {
  const n = s.slope === '48' ? 8 : 4;
  const f1 = s.freqLow, f2 = Math.max(s.freqHigh, s.freqLow * 1.05);
  const lp = (fc) => 1 / (1 + (f / fc) ** n);
  const hp = (fc) => 1 - lp(fc);
  const g = eq3Gain(s.low, s.lowOn) * lp(f1) + eq3Gain(s.mid, s.midOn) * hp(f1) * lp(f2) + eq3Gain(s.high, s.highOn) * hp(f1) * hp(f2);
  return 20 * Math.log10(Math.max(g, 1e-5));
}

// ---- Its card ----

const hz = (f) => (f >= 1000 ? `${(f / 1000).toFixed(f >= 10000 ? 1 : 2)} kHz` : `${Math.round(f)} Hz`);
const db = (v) => (v <= EQ3_KILL ? '-inf' : `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`);

function card({ device, fxKit, scope, grid, line, group, buttons, card: lay, on, xOfFreq }) {
  return (x, live, commit) => {
    const d = device('EQ Three', 'eq-three', x.on, () => commit('EQ Three on/off', 'on', !x.on));
    const pic = scope('eq-three-curve', 200, 72);
    pic.title = 'The response: the three bands summed, the crossovers dashed';
    const freqAt = (fx) => 20 * 1000 ** fx;
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H);
      g.strokeStyle = 'rgba(255,255,255,0.25)';
      g.setLineDash([3, 3]);
      for (const f of [s.freqLow, s.freqHigh]) { const px = xOfFreq(f) * W; g.beginPath(); g.moveTo(px, 0); g.lineTo(px, H); g.stroke(); }
      g.setLineDash([]);
      // 0 dB in the middle, ±24 dB at the edges (kills fall off the bottom).
      const y = (v) => H / 2 - (Math.max(-24, v) / 24) * (H / 2 - 3);
      line(g, W, (fx) => eqThreeDb(s, freqAt(fx)), y, on(s, '#ffb547'));
    };
    const { num: knob, flag, choice } = fxKit(x, live, commit, 'EQ Three', draw);
    const band = (label, k) => knob(label, k, { min: EQ3_KILL, max: 6, step: 0.1, reset: 0, show: db });
    const gains = group('Bands',
      band('Low', 'low'), band('Mid', 'mid'), band('High', 'high'),
      buttons(
        flag('L', 'lowOn', 'The low band on (off: killed)'),
        flag('M', 'midOn', 'The mid band on (off: killed)'),
        flag('H', 'highOn', 'The high band on (off: killed)'),
      ),
    );
    const split = group('Crossovers',
      knob('Low freq', 'freqLow', { min: 50, max: 5000, step: 0.02, reset: 250, show: hz, log: true }),
      knob('High freq', 'freqHigh', { min: 200, max: 18000, step: 0.02, reset: 2500, show: hz, log: true }),
      choice('Slope', 'slope', EQ3_SLOPES, { 24: '24 dB', 48: '48 dB' }, 'How steeply the bands part: 24 or 48 dB per octave'),
    );
    lay(d, pic, gains, split);
    draw(x);
    return d;
  };
}

export default registerDevice({
  key: 'eqThree',
  about: 'A DJ-style EQ with three bands: low, mid and high. Each band goes from fully off (a kill) to +6 dB and has its own switch. The crossovers set where the bands meet, at 24 or 48 dB per octave.',
  kind: {
    code: 88, name: 'EQ Three', role: 'audio', settings: (x) => eqThreeOf(x),
    // EqThreeSettings::from_floats order; the slope goes as 0 (24 dB) or 1 (48 dB).
    layout: ['on', 'low', 'mid', 'high', 'freqLow', 'freqHigh', 'lowOn', 'midOn', 'highOn', ['slope', EQ3_SLOPES]],
    params: [
      kp('low', 'EQ Three low', EQ3_KILL, 6, 'dB'), kp('mid', 'EQ Three mid', EQ3_KILL, 6, 'dB'), kp('high', 'EQ Three high', EQ3_KILL, 6, 'dB'),
      kp('freqLow', 'EQ Three low freq', 50, 5000, 'Hz', true), kp('freqHigh', 'EQ Three high freq', 200, 18000, 'Hz', true),
    ],
  },
  card,
  check: { card: 'eq-three', heard: { low: EQ3_KILL, mid: EQ3_KILL } },
  presets: [
    ['Kill Lows', { low: EQ3_KILL, slope: '48' }],
    ['Kill Mids', { mid: EQ3_KILL }],
    ['Kill Highs', { high: EQ3_KILL }],
    ['Bass Only', { mid: EQ3_KILL, high: EQ3_KILL, slope: '48' }],
    ['Warm Lift', { low: 3, high: -2 }],
  ],
});
