// Dynamic Tube (engine src/kinds/dynamic_tube.rs, code 89): tube-style saturation whose bias
// follows the input's level. Tube A is clean until the signal passes a high threshold, B bends
// sooner and sharper, C is rough and uneven. Bias pushes the curve off centre; Envelope moves
// the bias with the level (with its own attack and release); Tone tilts the result. Its kind,
// card and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources (published; no code copied): Pakarinen and Yeh, "A review of digital techniques for
// modeling vacuum-tube guitar amplifiers", Computer Music Journal 33(2), 2009; Yeh, Abel and
// Smith, DAFx-07. See THIRD_PARTY.md.

import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf, LISTS } from './generated/dynamicTube.js';

export const TUBES = LISTS.tube;

// ---- Settings ----

export const dynamicTubeOf = settingsOf;

// ---- Its picture as numbers ----

// The tube's curve (dynamic_tube.rs tube_curve; tanh for its fast_tanh): threshold, how hard
// the negative side is pushed, how far bias moves it.
const SHAPES = { a: [0.7, 1.0, 0.35], b: [0.35, 1.3, 0.5], c: [0.12, 2.2, 0.8] };
export function tubeCurve(tube, u, bias) {
  const [t, neg, reach] = SHAPES[tube] || SHAPES.a;
  const off = reach * clamp(bias, 0, 1);
  const f = (x0) => {
    const x = x0 < 0 ? x0 * neg : x0;
    const a = Math.abs(x);
    const k = 1 - t;
    const y = a <= t ? x : Math.sign(x) * (t + k * Math.tanh((a - t) / Math.max(k, 1e-3)));
    return y < 0 ? y / neg : y;
  };
  return f(u + off) - f(off);
}

// ---- Its card ----

const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const pct = (v) => `${Math.round(v * 100)}%`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const TUBE_NAMES = { a: 'A', b: 'B', c: 'C' };

function card({ device, fxKit, scope, grid, line, group, card: lay, on }) {
  return (x, live, commit) => {
    const d = device('Dynamic Tube', 'dynamic-tube', x.on, () => commit('Dynamic Tube on/off', 'on', !x.on));
    const pic = scope('tube-curve', 120, 72);
    pic.title = 'What comes out (up) for what goes in (across), the drive and bias included';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H, false);
      const drive = 10 ** (s.drive / 20);
      const y = (v) => H / 2 - clamp(v, -1.2, 1.2) * (H / 2 - 3) / 1.2;
      line(g, W, (fx) => tubeCurve(s.tube, drive * (2 * fx - 1), s.bias), y, on(s, '#ff9a5a'));
    };
    const { num: knob, choice } = fxKit(x, live, commit, 'Dynamic Tube', draw);
    const tube = group('Tube',
      choice('Tube', 'tube', TUBES, TUBE_NAMES, 'A: clean until pushed, then bright; B: bends sooner and sharper; C: rough, rattling'),
      knob('Drive', 'drive', { min: -12, max: 36, step: 0.1, reset: 6, show: db }),
      knob('Bias', 'bias', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
      knob('Tone', 'tone', { min: -1, max: 1, step: 0.005, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%` }),
    );
    const env = group('Envelope',
      knob('Envelope', 'envelope', { min: -3, max: 3, step: 0.01, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${v.toFixed(2)}` }),
      knob('Attack', 'attack', { min: 0.1, max: 1000, step: 0.03, reset: 10, show: ms, log: true }),
      knob('Release', 'release', { min: 1, max: 3000, step: 0.03, reset: 200, show: ms, log: true }),
      knob('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
      knob('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
    );
    lay(d, pic, tube, env);
    draw(x);
    return d;
  };
}

export default registerDevice({
  ...generated,
  card,
});
