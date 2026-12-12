// Channel EQ (engine src/kinds/channel_eq.rs, code 87): a quick console-style EQ: an 80 Hz high
// pass, a low shelf at 100 Hz, a sweepable mid bell whose width narrows as its gain grows, a
// high shelf at 8 kHz (cutting, it also slopes the top away) and an output gain. Its kind, card
// and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources (published; no code copied): R. Bristow-Johnson, "Audio EQ Cookbook"; D. Self, Small
// Signal Audio Design (proportional Q). See THIRD_PARTY.md.

import { registerDevice, kp, num, clamp } from './registry.js';

const FS = 48000;

// ---- Settings ----

export function channelEqOf(x) {
  return {
    on: x?.on !== false,
    highPass: !!x?.highPass,
    low: clamp(num(x?.low, 0), -15, 15),
    mid: clamp(num(x?.mid, 0), -12, 12),
    midFreq: clamp(num(x?.midFreq, 1000), 120, 7500),
    high: clamp(num(x?.high, 0), -15, 15),
    output: clamp(num(x?.output, 0), -12, 12),
  };
}

// ---- Its picture as numbers (channel_eq.rs sections, cookbook biquads) ----

export const channelMidQ = (dbv) => 0.7 + 1.3 * clamp(Math.abs(dbv) / 12, 0, 1);
export const channelHighCut = (dbv) => (dbv >= 0 ? 0 : 20000 * 0.2 ** clamp(-dbv / 15, 0, 1));

function biquad(type, f0, dbv, q) {
  const A = 10 ** (dbv / 40), w = (2 * Math.PI * clamp(f0, 10, FS * 0.49)) / FS, c = Math.cos(w), s = Math.sin(w);
  if (type === 'peak') {
    const al = s / (2 * q);
    return [[1 + al * A, -2 * c, 1 - al * A], [1 + al / A, -2 * c, 1 - al / A]];
  }
  if (type === 'lowShelf' || type === 'highShelf') {
    const k = 2 * Math.sqrt(A) * (s / 2) * Math.SQRT2, sg = type === 'lowShelf' ? 1 : -1;
    return [
      [A * ((A + 1) - sg * (A - 1) * c + k), sg * 2 * A * ((A - 1) - sg * (A + 1) * c), A * ((A + 1) - sg * (A - 1) * c - k)],
      [(A + 1) + sg * (A - 1) * c + k, -sg * 2 * ((A - 1) + sg * (A + 1) * c), (A + 1) + sg * (A - 1) * c - k],
    ];
  }
  const al = s / Math.SQRT2;
  if (type === 'highPass') return [[(1 + c) / 2, -(1 + c), (1 + c) / 2], [1 + al, -2 * c, 1 - al]];
  return [[(1 - c) / 2, 1 - c, (1 - c) / 2], [1 + al, -2 * c, 1 - al]];
}
function magnitude([b, a], f) {
  const w = (2 * Math.PI * f) / FS;
  const re = (k) => k[0] + k[1] * Math.cos(w) + k[2] * Math.cos(2 * w);
  const im = (k) => -k[1] * Math.sin(w) - k[2] * Math.sin(2 * w);
  return Math.hypot(re(b), im(b)) / Math.hypot(re(a), im(a));
}
// The whole response at `f` Hz, dB, the output gain included (channel_eq.rs response_db).
export function channelEqDb(s, f) {
  const parts = [];
  if (s.highPass) parts.push(biquad('highPass', 80));
  if (s.low) parts.push(biquad('lowShelf', 100, s.low));
  if (s.mid) parts.push(biquad('peak', s.midFreq, s.mid, channelMidQ(s.mid)));
  if (s.high) parts.push(biquad('highShelf', 8000, s.high < 0 ? 0.5 * s.high : s.high));
  const cut = channelHighCut(s.high);
  if (cut > 0 && cut < 19000) parts.push(biquad('lowPass', cut));
  const g = parts.reduce((m, p) => m * magnitude(p, f), 1);
  return 20 * Math.log10(Math.max(g, 1e-5)) + s.output;
}

// ---- Its card ----

const hz = (f) => (f >= 1000 ? `${(f / 1000).toFixed(2)} kHz` : `${Math.round(f)} Hz`);
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;

function card({ device, fxKit, scope, grid, line, group, buttons, card: lay, on }) {
  return (x, live, commit) => {
    const d = device('Channel EQ', 'channel-eq', x.on, () => commit('Channel EQ on/off', 'on', !x.on));
    const pic = scope('channel-eq-curve', 200, 72);
    pic.title = 'The response, ±15 dB';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H);
      const y = (v) => H / 2 - (clamp(v, -18, 18) / 18) * (H / 2 - 3);
      line(g, W, (fx) => channelEqDb(s, 20 * 1000 ** fx), y, on(s, '#7fd0ff'));
    };
    const { num: knob, flag } = fxKit(x, live, commit, 'Channel EQ', draw);
    const bands = group('Channel EQ',
      knob('Low', 'low', { min: -15, max: 15, step: 0.1, reset: 0, show: db }),
      knob('Mid', 'mid', { min: -12, max: 12, step: 0.1, reset: 0, show: db }),
      knob('Mid freq', 'midFreq', { min: 120, max: 7500, step: 0.02, reset: 1000, show: hz, log: true }),
      knob('High', 'high', { min: -15, max: 15, step: 0.1, reset: 0, show: db }),
    );
    const out = group('Output',
      knob('Output', 'output', { min: -12, max: 12, step: 0.1, reset: 0, show: db }),
      buttons(flag('HP 80', 'highPass', 'Cut the rumble below 80 Hz')),
    );
    lay(d, pic, bands, out);
    draw(x);
    return d;
  };
}

export default registerDevice({
  key: 'channelEq',
  about: 'A quick console-style EQ: an 80 Hz high pass, a low shelf at 100 Hz, a sweepable mid bell and a high shelf at 8 kHz, then an output gain. The mid narrows as you boost it. Use it for fast tone fixes on a track.',
  kind: {
    code: 87, name: 'Channel EQ', role: 'audio', settings: (x) => channelEqOf(x),
    // ChannelEqSettings::from_floats order.
    layout: ['on', 'highPass', 'low', 'mid', 'midFreq', 'high', 'output'],
    params: [
      kp('low', 'Channel EQ low', -15, 15, 'dB'), kp('mid', 'Channel EQ mid', -12, 12, 'dB'), kp('midFreq', 'Channel EQ mid freq', 120, 7500, 'Hz', true),
      kp('high', 'Channel EQ high', -15, 15, 'dB'), kp('output', 'Channel EQ output', -12, 12, 'dB'),
    ],
  },
  card,
  check: { card: 'channel-eq', heard: { output: -12 } },
  presets: [
    ['Vocal Clean', { highPass: true, low: -2, mid: -3, midFreq: 350, high: 3 }],
    ['Kick Weight', { low: 6, mid: -4, midFreq: 400 }],
    ['Bright Guitar', { highPass: true, mid: 2, midFreq: 2500, high: 4 }],
    ['Dark Pad', { high: -10 }],
    ['Telephone', { highPass: true, low: -15, mid: 9, midFreq: 1500, high: -15 }],
  ],
});
