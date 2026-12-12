// Poli (engine src/kinds/poli.rs, instrument code 16; its parameters' holder 110): a polyphonic
// analogue-style synth, after Live 12 Suite's Poli as Ableton describes it: one oscillator a
// voice with saw, pulse (and its width moved by the LFO), sub and noise mixed, a high pass and a
// resonant 24 dB low pass with one envelope, a delayed LFO, and a stereo chorus (I, II, I + II).
//
//   poli { saw, pulse, width, pwm, sub, noise (0..1), octave (-2..2), detune ct (0..50),
//        hpf 0..1, cutoff Hz (20..20,000), resonance 0..1, env -1..1, lfoFilter, key (0..1),
//        attack, decay ms, sustain 0..1, release ms, gate, lfoRate Hz (0.1..30), lfoDelay ms
//        (0..5000), vibrato 0..1, chorus: POLI_CHORUS, velocity 0..1, glide ms (0..2000), mono,
//        gain dB }
import { registerInstrument, kp, num, clamp, pick } from './registry.js';

export const POLI_CHORUS = ['off', 'I', 'II', 'I+II'];
const POLI_CHORUS_NAMES = { off: 'Off', I: 'I', II: 'II', 'I+II': 'I + II' };
const D = {
  saw: 0.8, pulse: 0, width: 0.3, pwm: 0, sub: 0.3, noise: 0, octave: 0, detune: 0, hpf: 0, cutoff: 2200, resonance: 0.25,
  env: 0.3, lfoFilter: 0, key: 0.5, attack: 5, decay: 600, sustain: 0.6, release: 350, gate: false, lfoRate: 3, lfoDelay: 300,
  vibrato: 0, chorus: 'I', velocity: 0.5, glide: 0, mono: false, gain: -12,
};
const RANGES = {
  saw: [0, 1], pulse: [0, 1], width: [0, 1], pwm: [0, 1], sub: [0, 1], noise: [0, 1], octave: [-2, 2], detune: [0, 50], hpf: [0, 1],
  cutoff: [20, 20000], resonance: [0, 1], env: [-1, 1], lfoFilter: [0, 1], key: [0, 1], attack: [0.5, 20000], decay: [1, 20000],
  sustain: [0, 1], release: [1, 20000], lfoRate: [0.1, 30], lfoDelay: [0, 5000], vibrato: [0, 1], velocity: [0, 1], glide: [0, 2000], gain: [-60, 12],
};

export function poliOf(x) {
  const out = {};
  for (const [k, [lo, hi]] of Object.entries(RANGES)) out[k] = clamp(num(x?.[k], D[k]), lo, hi);
  out.octave = Math.round(out.octave);
  out.gate = !!(x?.gate ?? D.gate);
  out.mono = !!(x?.mono ?? D.mono);
  out.chorus = pick(POLI_CHORUS, x?.chorus, D.chorus);
  return out;
}

// poli.rs PoliSettings::from_floats, and the same numbers as the device kind's layout.
export const POLI_LAYOUT = [
  'saw', 'pulse', 'width', 'pwm', 'sub', 'noise', 'octave', 'detune', 'hpf', 'cutoff', 'resonance', 'env', 'lfoFilter', 'key',
  'attack', 'decay', 'sustain', 'release', 'gate', 'lfoRate', 'lfoDelay', 'vibrato', ['chorus', POLI_CHORUS], 'velocity', 'glide', 'mono', 'gain',
];
export const poliFloats = (s) => POLI_LAYOUT.map((e) => (Array.isArray(e) ? e[1].indexOf(s[e[0]]) : typeof s[e] === 'boolean' ? (s[e] ? 1 : 0) : s[e]));
const NAMES = {
  saw: 'saw', pulse: 'pulse', width: 'pulse width', pwm: 'PWM', sub: 'sub', noise: 'noise', detune: 'detune', hpf: 'high pass',
  cutoff: 'cutoff', resonance: 'resonance', env: 'filter envelope', lfoFilter: 'LFO to filter', key: 'key tracking', attack: 'attack',
  decay: 'decay', sustain: 'sustain', release: 'release', lfoRate: 'LFO rate', lfoDelay: 'LFO delay', vibrato: 'vibrato',
  velocity: 'velocity', glide: 'glide', gain: 'volume',
};
const UNITS = { detune: 'ct', cutoff: 'Hz', attack: 'ms', decay: 'ms', release: 'ms', lfoRate: 'Hz', lfoDelay: 'ms', glide: 'ms', gain: 'dB' };
const LOGS = new Set(['cutoff', 'attack', 'decay', 'release', 'lfoRate']);
export const POLI_PARAMS = Object.keys(NAMES).map((k) => kp(k, `Poli ${NAMES[k]}`, RANGES[k][0], RANGES[k][1], UNITS[k] || '', LOGS.has(k)));

const pct = (v) => `${Math.round(v * 100)}%`;
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const hz = (v) => (v >= 1000 ? `${(v / 1000).toFixed(v >= 10000 ? 1 : 2)} kHz` : `${Math.round(v)} Hz`);
const signed = (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`;

// The filter's response (a 24 dB low pass as poli.rs makes it: a resonant pole pair and a plain
// one), dB at `f` Hz: the card's picture.
export function poliResponse(s, f) {
  const r = f / s.cutoff;
  const q = 1 / (2 - 1.96 * s.resonance);
  const a = 1 / Math.sqrt((1 - r * r) ** 2 + (r / q) ** 2);
  const b = 1 / Math.sqrt((1 - r * r) ** 2 + 2 * r * r);
  const hp = s.hpf > 0 ? (f / (20 * 50 ** s.hpf)) / Math.sqrt(1 + (f / (20 * 50 ** s.hpf)) ** 2) : 1;
  return 20 * Math.log10(Math.max(1e-5, a * b * hp));
}

function card({ h, device, scope, grid, line, group, buttons, kitFor, head }) {
  return function poliDevice(t) {
    const d = device('Poli', 'poli');
    head(d, t, 'poli');
    const pic = scope('poli-filter', 160, 56);
    pic.title = 'The filters as they are set: the high pass and the resonant low pass';
    const draw = (s) => {
      const g = pic.getContext('2d'), W = pic.width, H = pic.height;
      grid(g, W, H);
      line(g, W, (fx) => Math.max(-36, Math.min(18, poliResponse(s, 20 * 1000 ** fx))), (v) => H * 0.35 - (v / 36) * (H * 0.6), '#ff9f5a');
    };
    const { x, num: knob, choice, flag } = kitFor(t, 'poli', poliOf, 'Poli', draw);
    const k = (label, f, o = {}) => knob(label, f, { min: RANGES[f][0], max: RANGES[f][1], step: 0.005, reset: D[f], show: pct, ...o });
    const osc = group('Oscillator',
      k('Saw', 'saw'), k('Pulse', 'pulse'), k('Width', 'width'), k('PWM', 'pwm'), k('Sub', 'sub'), k('Noise', 'noise'),
      k('Octave', 'octave', { step: 0.05, whole: true, show: (v) => `${Math.round(v) > 0 ? '+' : ''}${Math.round(v)}` }),
      k('Detune', 'detune', { step: 0.2, show: (v) => (v > 0 ? `${v.toFixed(1)} ct` : 'One') }),
    );
    const filter = group('Filter',
      k('HPF', 'hpf', { show: (v) => (v > 0 ? hz(20 * 50 ** v) : 'Off') }),
      k('Cutoff', 'cutoff', { step: 0.03, log: true, show: hz }), k('Res', 'resonance'),
      k('Env', 'env', { show: signed }), k('LFO', 'lfoFilter'), k('Key', 'key'),
    );
    const env = group('Envelope',
      k('Attack', 'attack', { step: 0.03, log: true, show: ms }), k('Decay', 'decay', { step: 0.03, log: true, show: ms }),
      k('Sustain', 'sustain'), k('Release', 'release', { step: 0.03, log: true, show: ms }),
      buttons(flag('Gate', 'gate', 'The level follows the key (on or off), the envelope only the filter')),
    );
    const lfo = group('LFO',
      k('Rate', 'lfoRate', { step: 0.02, log: true, show: (v) => `${v.toFixed(2)} Hz` }),
      k('Delay', 'lfoDelay', { step: 0.03, show: ms }), k('Vibrato', 'vibrato'),
    );
    const voice = group('Voice',
      choice('Chorus', 'chorus', POLI_CHORUS, POLI_CHORUS_NAMES, 'The stereo chorus: I, II, or both (faster and shallower)'),
      buttons(flag('Mono', 'mono', 'One note at a time')),
      k('Glide', 'glide', { step: 0.03, show: ms }), k('Velocity', 'velocity'), k('Volume', 'gain', { step: 0.2, show: db }),
    );
    const pics = h('div', 'fx-pics');
    pics.append(pic, osc);
    const body = h('div', 'plug-body');
    body.append(pics, filter, env, lfo, voice);
    d.append(body);
    draw(x);
    return d;
  };
}

export const POLI_PRESETS = [
  ['Poli Brass', {}],
  ['Juno Strings', { saw: 0.8, pulse: 0.3, pwm: 0.4, sub: 0, cutoff: 3500, resonance: 0.1, env: 0.1, attack: 350, decay: 1500, sustain: 0.85, release: 1200, chorus: 'I+II' }],
  ['PWM Pad', { saw: 0, pulse: 0.9, width: 0.4, pwm: 0.7, lfoRate: 0.6, lfoDelay: 0, sub: 0.2, cutoff: 2400, env: 0.1, attack: 600, sustain: 0.9, release: 1500, chorus: 'II' }],
  ['Hoover Stab', { saw: 1, pulse: 0.5, pwm: 0.8, lfoRate: 6, detune: 25, cutoff: 6000, env: -0.2, attack: 2, decay: 300, sustain: 0.7, release: 200, glide: 120, chorus: 'I+II' }],
  ['Poly Bass', { saw: 0.7, sub: 0.8, octave: -1, cutoff: 500, resonance: 0.45, env: 0.5, decay: 250, sustain: 0.3, release: 120, chorus: 'off' }],
  ['Soft Keys', { saw: 0, pulse: 0.6, width: 0.1, sub: 0.3, cutoff: 1500, env: 0.45, decay: 900, sustain: 0.2, release: 500, velocity: 0.8, chorus: 'I' }],
  ['Mono Lead', { saw: 0.9, pulse: 0.3, detune: 12, cutoff: 3000, resonance: 0.35, env: 0.3, vibrato: 0.2, lfoRate: 5.5, lfoDelay: 500, mono: true, glide: 80, chorus: 'off' }],
];

export default registerInstrument({
  key: 'poli', name: 'Poli', code: 16, order: 13,
  about: 'A polyphonic analogue-style synth: one oscillator per voice mixing saw, pulse, sub and noise. The sound goes through a high pass and a resonant 24 dB low pass with one envelope. A delayed LFO and a stereo chorus finish it.',
  of: (x) => poliOf(x),
  floats: (s) => poliFloats(s),
  device: { code: 110, layout: POLI_LAYOUT, params: POLI_PARAMS },
  card,
  presets: POLI_PRESETS,
  tags: 'instrument poli synth polyphonic analog juno pwm chorus pad strings brass', presetId: 'fppl', presetTags: 'poli synth preset',
});
