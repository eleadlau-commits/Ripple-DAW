// Clipper (engine src/kinds/clipper.rs, code 91): holds peaks under a ceiling with a Hard, Soft
// or Analog curve, optionally oversampled, with input and output gain and a dry/wet mix. Its
// kind, card and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources (published; no code copied): the soft knee is the usual linear-then-tanh soft clipper
// (U. Zölzer (ed.), DAFX, 2nd ed., ch. 4); the Analog curve is a biased tanh (Yeh, Abel and
// Smith, "Simplified, physically-informed models of distortion and overdrive guitar effects
// pedals", DAFx-07). See THIRD_PARTY.md.

import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf, LISTS } from './generated/clipper.js';

export const CLIP_CURVES = LISTS.curve;
export const CLIP_OVERSAMPLE = LISTS.oversample;
export const CLIPPER_FLOATS = 9;

// ---- Settings: the saved fields, each held to its range ----

export const clipperOf = settingsOf;

// ---- Its picture as numbers ----

// The curve on the signal over the ceiling (clipper.rs clip_hard, clip_soft, clip_analog):
// -1..1 in, -1..1 out.
export function clipCurve(curve, softness, u) {
  if (curve === 'hard') return clamp(u, -1, 1);
  if (curve === 'analog') {
    const b = 0.2 * clamp(softness, 0, 1), tb = Math.tanh(b);
    return (Math.tanh(u + b) - tb) / (1 + tb);
  }
  const k = clamp(softness, 1e-3, 1), t = 1 - k, a = Math.abs(u);
  return a <= t ? u : Math.sign(u) * (t + k * Math.tanh((a - t) / k));
}

// ---- Its card ----

const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const pct = (v) => `${Math.round(v * 100)}%`;
const CURVE_NAMES = { hard: 'Hard', soft: 'Soft', analog: 'Analog' };
const OS_NAMES = { 1: 'Off', 2: '2x', 4: '4x' };

function card({ device, fxKit, scope, grid, line, group, buttons, card: lay, on }) {
  return (x, live, commit) => {
    const d = device('Clipper', 'clipper', x.on, () => commit('Clipper on/off', 'on', !x.on));
    const pic = scope('clipper-curve', 120, 72);
    pic.title = 'What comes out (up) for what goes in (across), the input gain included; the dashes are the ceiling';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H, false);
      const c = 10 ** (s.ceiling / 20), drive = 10 ** (s.input / 20);
      const y = (v) => H / 2 - v * (H / 2 - 3);
      g.strokeStyle = 'rgba(255,255,255,0.25)';
      g.setLineDash([3, 3]);
      for (const v of [c, -c]) { g.beginPath(); g.moveTo(0, y(v)); g.lineTo(W, y(v)); g.stroke(); }
      g.setLineDash([]);
      line(g, W, (fx) => c * clipCurve(s.curve, s.softness, (drive * (2 * fx - 1)) / c), y, on(s, '#ff6b6b'));
    };
    const { num: knob, choice, flag } = fxKit(x, live, commit, 'Clipper', draw);
    const main = group('Clipper',
      choice('Curve', 'curve', CLIP_CURVES, CURVE_NAMES, 'Hard (flat at the ceiling), Soft (a knee into it) or Analog (rounded, uneven: even harmonics)'),
      knob(x.curve === 'analog' ? 'Warmth' : 'Softness', 'softness', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
      choice('Oversample', 'oversample', CLIP_OVERSAMPLE, OS_NAMES, 'Run the curve at 2x or 4x the rate so its harmonics do not fold back (adds a little latency)'),
    );
    const gain = group('Gain',
      knob('Input', 'input', { min: -24, max: 36, step: 0.1, reset: 0, show: db }),
      knob('Ceiling', 'ceiling', { min: -36, max: 0, step: 0.1, reset: -0.3, show: db }),
      knob('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
      knob('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      buttons(flag('Delta', 'delta', 'Hear only what the clipping takes away (the driven sound less the clipped one), to set the ceiling by ear')),
    );
    lay(d, pic, main, gain);
    draw(x);
    return d;
  };
}

export default registerDevice({
  ...generated,
  card,
});
