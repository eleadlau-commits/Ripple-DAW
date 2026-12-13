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
import generated, { settingsOf, layout, floatsOf, params, presets, LISTS, RANGES } from './generated/poli.js';

// The defaults, for the knobs' resets.
const D = settingsOf({});

export const POLI_CHORUS = LISTS.chorus;
const POLI_CHORUS_NAMES = { off: 'Off', I: 'I', II: 'II', 'I+II': 'I + II' };
// Its settings, numbers, parameters and presets are its manifest's (engine src/kinds/poli.rs).
export const poliOf = settingsOf;
// poli.rs PoliSettings::from_floats, and the same numbers as the device kind's layout.
export const POLI_LAYOUT = layout;
export const poliFloats = floatsOf;
export const POLI_PARAMS = params;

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

export const POLI_PRESETS = presets;

export default registerInstrument({
  ...generated,
  order: 13,
  card,
  presetId: 'fppl',
  presetTags: 'poli synth preset',
});
