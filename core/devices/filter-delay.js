// Filter Delay (engine src/kinds/filter_delay.rs, code 30): three delay lines, each behind a
// band-pass filter of its own: line 1 hears the left input, line 2 both, line 3 the right.
// Each has a time (sixteenths of the tempo, or ms), feedback through its filter, a pan and a
// volume, and can be switched off; the dry sound has its own level. Its kind, card and factory
// presets (docs/devices.md), registered by one line in index.js.
//
// Sources (published; no code copied): V. Zavalishin, The Art of VA Filter Design (the
// state-variable band pass); J. O. Smith, Physical Audio Signal Processing ("Delay lines").
// See THIRD_PARTY.md.

import { registerDevice, kp, num, clamp } from './registry.js';

export const FD_LINES = [1, 2, 3];
const LINE_DEFAULTS = {
  1: { on: true, time: 3, freq: 800, pan: -1 },
  2: { on: false, time: 4, freq: 1500, pan: 0 },
  3: { on: true, time: 5, freq: 2500, pan: 1 },
};
const LINE_NAMES = { 1: 'L', 2: 'L+R', 3: 'R' };

// ---- Settings: per line n (1 left, 2 both, 3 right) on<n>, sync<n>, time<n> (sixteenths),
// ms<n>, feedback<n>, freq<n> (Hz), width<n> (octaves), pan<n>, volume<n>; and dry ----

export function filterDelayOf(x) {
  const out = { on: x?.on !== false, dry: clamp(num(x?.dry, 1), 0, 1) };
  for (const n of FD_LINES) {
    const d = LINE_DEFAULTS[n];
    out[`on${n}`] = x?.[`on${n}`] == null ? d.on : !!x[`on${n}`];
    out[`sync${n}`] = x?.[`sync${n}`] !== false;
    out[`time${n}`] = clamp(Math.round(num(x?.[`time${n}`], d.time)), 1, 16);
    out[`ms${n}`] = clamp(num(x?.[`ms${n}`], 250), 1, 3000);
    out[`feedback${n}`] = clamp(num(x?.[`feedback${n}`], 0.5), 0, 0.95);
    out[`freq${n}`] = clamp(num(x?.[`freq${n}`], d.freq), 50, 18000);
    out[`width${n}`] = clamp(num(x?.[`width${n}`], 2), 0.2, 6);
    out[`pan${n}`] = clamp(num(x?.[`pan${n}`], d.pan), -1, 1);
    out[`volume${n}`] = clamp(num(x?.[`volume${n}`], 0.8), 0, 1);
  }
  return out;
}

// ---- Its picture as numbers ----

// A line's band pass at `f` Hz, 0..1 (filter_delay.rs: the state-variable band pass, its Q from
// the width in octaves: Q = 1 / (2 sinh(ln 2 / 2 · width))).
export function bandGain(freq, width, f) {
  const q = 1 / (2 * Math.sinh((Math.LN2 / 2) * Math.max(0.01, width)));
  const r = f / freq - freq / f;
  return 1 / Math.sqrt(1 + q * q * r * r);
}

// A line's delay in seconds at `bpm`.
export function lineSeconds(x, n, bpm) {
  return x[`sync${n}`] ? (x[`time${n}`] * 15) / Math.max(1, bpm) : x[`ms${n}`] / 1000;
}

// ---- Its card ----

const hz = (f) => (f >= 1000 ? `${(f / 1000).toFixed(2)} kHz` : `${Math.round(f)} Hz`);
const pct = (v) => `${Math.round(v * 100)}%`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${Math.round(v)} ms`);
const pan = (v) => (Math.abs(v) < 0.01 ? 'C' : `${Math.round(Math.abs(v) * 100)}${v < 0 ? 'L' : 'R'}`);
const COLORS = { 1: '#ff7a9a', 2: '#ffd166', 3: '#7ad7ff' };

function card({ device, fxKit, scope, grid, line, group, buttons, card: lay, on }) {
  return (x, live, commit) => {
    const d = device('Filter Delay', 'filter-delay', x.on, () => commit('Filter Delay on/off', 'on', !x.on));
    const pic = scope('filter-delay-bands', 200, 72);
    pic.title = 'Each line’s band pass: left, both and right';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H);
      for (const n of FD_LINES) {
        if (!s[`on${n}`]) continue;
        const y = (v) => H - 3 - v * s[`volume${n}`] * (H - 6);
        line(g, W, (fx) => bandGain(s[`freq${n}`], s[`width${n}`], 20 * 1000 ** fx), y, on(s, COLORS[n]));
      }
    };
    const { num: knob, flag } = fxKit(x, live, commit, 'Filter Delay', draw);
    const lineGroup = (n) => group(`${LINE_NAMES[n]}`,
      buttons(flag('On', `on${n}`, `Line ${n} (hears ${LINE_NAMES[n]}) on`), flag('Sync', `sync${n}`, 'Its time in sixteenths of the song’s tempo')),
      x[`sync${n}`]
        ? knob('Time', `time${n}`, { min: 1, max: 16, step: 0.05, reset: LINE_DEFAULTS[n].time, show: (v) => `${Math.round(v)}/16` })
        : knob('Time', `ms${n}`, { min: 1, max: 3000, step: 0.03, reset: 250, show: ms, log: true }),
      knob('Feedback', `feedback${n}`, { min: 0, max: 0.95, step: 0.005, reset: 0.5, show: pct }),
      knob('Freq', `freq${n}`, { min: 50, max: 18000, step: 0.02, reset: LINE_DEFAULTS[n].freq, show: hz, log: true }),
      knob('Width', `width${n}`, { min: 0.2, max: 6, step: 0.01, reset: 2, show: (v) => `${v.toFixed(1)} oct` }),
      knob('Pan', `pan${n}`, { min: -1, max: 1, step: 0.005, reset: LINE_DEFAULTS[n].pan, show: pan }),
      knob('Volume', `volume${n}`, { min: 0, max: 1, step: 0.005, reset: 0.8, show: pct }),
    );
    const dry = group('Dry', knob('Dry', 'dry', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }));
    lay(d, pic, dry, lineGroup(1), lineGroup(2), lineGroup(3));
    draw(x);
    return d;
  };
}

const lineLayout = (n) => [`on${n}`, `sync${n}`, `time${n}`, `ms${n}`, `feedback${n}`, `freq${n}`, `width${n}`, `pan${n}`, `volume${n}`];

export default registerDevice({
  key: 'filterDelay',
  about: 'Three delays, each behind its own band-pass filter. Line 1 hears the left input, line 2 both, and line 3 the right. Each line has its own time (on the beat or in ms), feedback through its filter, pan and level; the dry sound has its own level too.',
  kind: {
    code: 30, name: 'Filter Delay', role: 'audio', settings: (x) => filterDelayOf(x),
    // FilterDelaySettings::from_floats order: on, dry, then each line's nine.
    layout: ['on', 'dry', ...lineLayout(1), ...lineLayout(2), ...lineLayout(3)],
    params: [
      kp('dry', 'Filter Delay dry', 0, 1),
      ...FD_LINES.flatMap((n) => [
        kp(`freq${n}`, `Filter Delay ${LINE_NAMES[n]} freq`, 50, 18000, 'Hz', true),
        kp(`feedback${n}`, `Filter Delay ${LINE_NAMES[n]} feedback`, 0, 0.95),
        kp(`volume${n}`, `Filter Delay ${LINE_NAMES[n]} volume`, 0, 1),
      ]),
    ],
  },
  card,
  check: { card: 'filter-delay', heard: { dry: 0, on1: false, on3: false } },
  presets: [
    ['Ping Pong Bands', { time1: 3, time3: 6, feedback1: 0.6, feedback3: 0.6 }],
    ['Telephone Echo', { on2: true, on1: false, on3: false, freq2: 1500, width2: 1, time2: 4, feedback2: 0.55 }],
    ['Dub Spread', { on2: true, freq1: 400, freq2: 1200, freq3: 3000, time1: 3, time2: 4, time3: 6, feedback1: 0.7, feedback2: 0.6, feedback3: 0.7, dry: 0.8 }],
    ['Slapback Lows', { sync1: false, ms1: 90, sync3: false, ms3: 120, freq1: 300, freq3: 300, feedback1: 0.2, feedback3: 0.2 }],
    ['Shimmer Tails', { freq1: 5000, freq3: 7000, width1: 1, width3: 1, feedback1: 0.8, feedback3: 0.8, time1: 6, time3: 8 }],
  ],
});
