// Bass (engine src/kinds/bass.rs, instrument code 17; its parameters' holder 111): a monophonic
// bass synth, after Live 12 Suite's Bass as Ableton describes it: a saw-to-square oscillator,
// a second detuned saw, a sub and noise, a resonant four-pole ladder with its own decay, accent
// (velocity over 100), glide and legato slides, drive.
//
//   bass { wave, width, sub, osc2 (0..1), detune ct (0..50), noise 0..1, octave (-2..1), cutoff
//        Hz (20..20,000), resonance, env (0..1), fDecay ms (10..5000), accent, drive (0..1), glide
//        ms (0..2000), legato, attack, decay ms, sustain 0..1, release ms, key, velocity (0..1),
//        gain dB }
import { registerInstrument, kp, num, clamp } from './registry.js';

const D = {
  wave: 0, width: 0, sub: 0.5, osc2: 0, detune: 7, noise: 0, octave: -1, cutoff: 400, resonance: 0.4, env: 0.5, fDecay: 300,
  accent: 0.5, drive: 0.2, glide: 60, legato: true, attack: 2, decay: 800, sustain: 0.8, release: 80, key: 0.3, velocity: 0.4, gain: -10,
};
const RANGES = {
  wave: [0, 1], width: [0, 1], sub: [0, 1], osc2: [0, 1], detune: [0, 50], noise: [0, 1], octave: [-2, 1], cutoff: [20, 20000],
  resonance: [0, 1], env: [0, 1], fDecay: [10, 5000], accent: [0, 1], drive: [0, 1], glide: [0, 2000], attack: [0.5, 20000],
  decay: [1, 20000], sustain: [0, 1], release: [1, 20000], key: [0, 1], velocity: [0, 1], gain: [-60, 12],
};

export function bassOf(x) {
  const out = {};
  for (const [k, [lo, hi]] of Object.entries(RANGES)) out[k] = clamp(num(x?.[k], D[k]), lo, hi);
  out.octave = Math.round(out.octave);
  out.legato = x?.legato === undefined ? D.legato : !!x.legato;
  return out;
}

// bass.rs BassSettings::from_floats, and the same numbers as the device kind's layout.
export const BASS_LAYOUT = [
  'wave', 'width', 'sub', 'osc2', 'detune', 'noise', 'octave', 'cutoff', 'resonance', 'env', 'fDecay', 'accent', 'drive', 'glide',
  'legato', 'attack', 'decay', 'sustain', 'release', 'key', 'velocity', 'gain',
];
export const bassFloats = (s) => BASS_LAYOUT.map((k) => (typeof s[k] === 'boolean' ? (s[k] ? 1 : 0) : s[k]));
const NAMES = {
  wave: 'wave', width: 'width', sub: 'sub', osc2: 'osc 2', detune: 'detune', noise: 'noise', cutoff: 'cutoff', resonance: 'resonance',
  env: 'filter envelope', fDecay: 'filter decay', accent: 'accent', drive: 'drive', glide: 'glide', attack: 'attack', decay: 'decay',
  sustain: 'sustain', release: 'release', key: 'key tracking', velocity: 'velocity', gain: 'volume',
};
const UNITS = { detune: 'ct', cutoff: 'Hz', fDecay: 'ms', glide: 'ms', attack: 'ms', decay: 'ms', release: 'ms', gain: 'dB' };
const LOGS = new Set(['cutoff', 'fDecay', 'attack', 'decay', 'release']);
export const BASS_PARAMS = Object.keys(NAMES).map((k) => kp(k, `Bass ${NAMES[k]}`, RANGES[k][0], RANGES[k][1], UNITS[k] || '', LOGS.has(k)));

// The oscillator over two cycles (p 0..2; bass.rs bass_wave and its sub an octave down, without
// the band-limiting), for the picture.
export function bassWave(s, p) {
  const q = p % 1, saw = 2 * q - 1, w = 0.5 - 0.4 * s.width;
  const pulse = q >= 1 - w ? 1 : -1;
  const sub = p % 2 < 1 ? 1 : -1;
  return (saw + s.wave * (pulse - saw) + s.sub * sub) / (1 + s.sub);
}

const pct = (v) => `${Math.round(v * 100)}%`;
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const hz = (v) => (v >= 1000 ? `${(v / 1000).toFixed(v >= 10000 ? 1 : 2)} kHz` : `${Math.round(v)} Hz`);

function card({ h, device, scope, grid, group, buttons, kitFor, head }) {
  return function bassDevice(t) {
    const d = device('Bass', 'bass');
    head(d, t, 'bass');
    const pic = scope('bass-wave', 120, 48);
    pic.title = 'The oscillator’s wave';
    const draw = (s) => {
      const g = pic.getContext('2d'), W = pic.width, H = pic.height;
      grid(g, W, H, false);
      g.strokeStyle = '#7ee081';
      g.lineWidth = 1.5;
      g.beginPath();
      for (let x = 0; x <= W; x++) {
        const y = H / 2 - bassWave(s, (2 * x) / W) * H * 0.38;
        x ? g.lineTo(x, y) : g.moveTo(x, y);
      }
      g.stroke();
    };
    const { x, num: knob, flag } = kitFor(t, 'bass', bassOf, 'Bass', draw);
    const k = (label, f, o = {}) => knob(label, f, { min: RANGES[f][0], max: RANGES[f][1], step: 0.005, reset: D[f], show: pct, ...o });
    const osc = group('Oscillator',
      k('Wave', 'wave', { show: (v) => (v < 0.02 ? 'Saw' : v > 0.98 ? 'Square' : pct(v)) }), k('Width', 'width'), k('Sub', 'sub'),
      k('Osc 2', 'osc2'), k('Detune', 'detune', { step: 0.2, show: (v) => `${v.toFixed(1)} ct` }), k('Noise', 'noise'),
      k('Octave', 'octave', { step: 0.05, whole: true, show: (v) => `${Math.round(v) > 0 ? '+' : ''}${Math.round(v)}` }),
    );
    const filter = group('Filter',
      k('Cutoff', 'cutoff', { step: 0.03, log: true, show: hz }), k('Res', 'resonance'), k('Env', 'env'),
      k('Decay', 'fDecay', { step: 0.03, log: true, show: ms }), k('Accent', 'accent'), k('Drive', 'drive'), k('Key', 'key'),
    );
    const amp = group('Amp',
      k('Attack', 'attack', { step: 0.03, log: true, show: ms }), k('Decay', 'decay', { step: 0.03, log: true, show: ms }),
      k('Sustain', 'sustain'), k('Release', 'release', { step: 0.03, log: true, show: ms }),
      k('Velocity', 'velocity'), k('Volume', 'gain', { step: 0.2, show: db }),
    );
    const play = group('Glide',
      k('Glide', 'glide', { step: 0.03, show: ms }),
      buttons(flag('Legato', 'legato', 'Glide only from a note still held (a slide), and play it without starting the envelopes again')),
    );
    const pics = h('div', 'fx-pics');
    pics.append(pic, osc);
    const body = h('div', 'plug-body');
    body.append(pics, filter, amp, play);
    d.append(body);
    draw(x);
    return d;
  };
}

export const BASS_PRESETS = [
  ['Rubber Bass', {}],
  ['Acid Line', { wave: 0, sub: 0, cutoff: 300, resonance: 0.85, env: 0.6, fDecay: 220, accent: 0.9, drive: 0.4, glide: 70, sustain: 0.9, octave: -1 }],
  ['Square Acid', { wave: 1, sub: 0, cutoff: 250, resonance: 0.8, env: 0.65, fDecay: 180, accent: 0.9, drive: 0.5, glide: 70 }],
  ['Sub Bass', { wave: 1, width: 0, sub: 1, cutoff: 180, resonance: 0.1, env: 0.1, drive: 0, glide: 0, release: 120 }],
  ['Reese', { wave: 0, osc2: 1, detune: 22, sub: 0.3, cutoff: 900, resonance: 0.2, env: 0.15, fDecay: 900, drive: 0.35, glide: 40 }],
  ['Pluck Bass', { wave: 0.3, sub: 0.4, cutoff: 250, resonance: 0.3, env: 0.7, fDecay: 120, decay: 350, sustain: 0.2, glide: 0, legato: false }],
  ['Growl', { wave: 0.6, width: 0.6, osc2: 0.5, detune: 9, noise: 0.05, cutoff: 600, resonance: 0.6, env: 0.4, fDecay: 400, drive: 0.9 }],
];

export default registerInstrument({
  key: 'bass', name: 'Bass', code: 17, order: 14,
  about: 'A mono bass synth: a saw-to-square oscillator, a detuned second saw, a sub and noise into a resonant ladder filter with its own decay. Notes played harder than 100 accent, and overlapping notes slide with glide. Drive adds grit.',
  of: (x) => bassOf(x),
  floats: (s) => bassFloats(s),
  device: { code: 111, layout: BASS_LAYOUT, params: BASS_PARAMS },
  card,
  presets: BASS_PRESETS,
  tags: 'instrument bass synth mono monophonic acid 303 sub reese ladder glide slide accent', presetId: 'fpbs', presetTags: 'bass synth preset',
});
