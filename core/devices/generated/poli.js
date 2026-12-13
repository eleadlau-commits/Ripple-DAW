// Poli (instrument poli): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  chorus: ['off', 'I', 'II', 'I+II'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  saw: [0, 1],
  pulse: [0, 1],
  width: [0, 1],
  pwm: [0, 1],
  sub: [0, 1],
  noise: [0, 1],
  octave: [-2, 2],
  detune: [0, 50],
  hpf: [0, 1],
  cutoff: [20, 20000],
  resonance: [0, 1],
  env: [-1, 1],
  lfoFilter: [0, 1],
  key: [0, 1],
  attack: [0.5, 20000],
  decay: [1, 20000],
  sustain: [0, 1],
  release: [1, 20000],
  lfoRate: [0.1, 30],
  lfoDelay: [0, 5000],
  vibrato: [0, 1],
  velocity: [0, 1],
  glide: [0, 2000],
  gain: [-60, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  saw: clamp(num(x?.saw, 0.8), 0, 1),
  pulse: clamp(num(x?.pulse, 0), 0, 1),
  width: clamp(num(x?.width, 0.3), 0, 1),
  pwm: clamp(num(x?.pwm, 0), 0, 1),
  sub: clamp(num(x?.sub, 0.3), 0, 1),
  noise: clamp(num(x?.noise, 0), 0, 1),
  octave: clamp(Math.round(num(x?.octave, 0)), -2, 2),
  detune: clamp(num(x?.detune, 0), 0, 50),
  hpf: clamp(num(x?.hpf, 0), 0, 1),
  cutoff: clamp(num(x?.cutoff, 2200), 20, 20000),
  resonance: clamp(num(x?.resonance, 0.25), 0, 1),
  env: clamp(num(x?.env, 0.3), -1, 1),
  lfoFilter: clamp(num(x?.lfoFilter, 0), 0, 1),
  key: clamp(num(x?.key, 0.5), 0, 1),
  attack: clamp(num(x?.attack, 5), 0.5, 20000),
  decay: clamp(num(x?.decay, 600), 1, 20000),
  sustain: clamp(num(x?.sustain, 0.6), 0, 1),
  release: clamp(num(x?.release, 350), 1, 20000),
  lfoRate: clamp(num(x?.lfoRate, 3), 0.1, 30),
  lfoDelay: clamp(num(x?.lfoDelay, 300), 0, 5000),
  vibrato: clamp(num(x?.vibrato, 0), 0, 1),
  velocity: clamp(num(x?.velocity, 0.5), 0, 1),
  glide: clamp(num(x?.glide, 0), 0, 2000),
  gain: clamp(num(x?.gain, -12), -60, 12),
  gate: !!x?.gate,
  mono: !!x?.mono,
  chorus: pick(LISTS.chorus, x?.chorus, 'I'),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'saw',
  'pulse',
  'width',
  'pwm',
  'sub',
  'noise',
  'octave',
  'detune',
  'hpf',
  'cutoff',
  'resonance',
  'env',
  'lfoFilter',
  'key',
  'attack',
  'decay',
  'sustain',
  'release',
  'gate',
  'lfoRate',
  'lfoDelay',
  'vibrato',
  ['chorus', LISTS.chorus],
  'velocity',
  'glide',
  'mono',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('saw', 'Poli saw', 0, 1, '', false),
  kp('pulse', 'Poli pulse', 0, 1, '', false),
  kp('width', 'Poli pulse width', 0, 1, '', false),
  kp('pwm', 'Poli PWM', 0, 1, '', false),
  kp('sub', 'Poli sub', 0, 1, '', false),
  kp('noise', 'Poli noise', 0, 1, '', false),
  kp('detune', 'Poli detune', 0, 50, 'ct', false),
  kp('hpf', 'Poli high pass', 0, 1, '', false),
  kp('cutoff', 'Poli cutoff', 20, 20000, 'Hz', true),
  kp('resonance', 'Poli resonance', 0, 1, '', false),
  kp('env', 'Poli filter envelope', -1, 1, '', false),
  kp('lfoFilter', 'Poli LFO to filter', 0, 1, '', false),
  kp('key', 'Poli key tracking', 0, 1, '', false),
  kp('attack', 'Poli attack', 0.5, 20000, 'ms', true),
  kp('decay', 'Poli decay', 1, 20000, 'ms', true),
  kp('sustain', 'Poli sustain', 0, 1, '', false),
  kp('release', 'Poli release', 1, 20000, 'ms', true),
  kp('lfoRate', 'Poli LFO rate', 0.1, 30, 'Hz', true),
  kp('lfoDelay', 'Poli LFO delay', 0, 5000, 'ms', false),
  kp('vibrato', 'Poli vibrato', 0, 1, '', false),
  kp('velocity', 'Poli velocity', 0, 1, '', false),
  kp('glide', 'Poli glide', 0, 2000, 'ms', false),
  kp('gain', 'Poli volume', -60, 12, 'dB', false),
];

// Settings as the engine's numbers, in layout order.
export const floatsOf = (s) => [
  s.saw,
  s.pulse,
  s.width,
  s.pwm,
  s.sub,
  s.noise,
  s.octave,
  s.detune,
  s.hpf,
  s.cutoff,
  s.resonance,
  s.env,
  s.lfoFilter,
  s.key,
  s.attack,
  s.decay,
  s.sustain,
  s.release,
  s.gate ? 1 : 0,
  s.lfoRate,
  s.lfoDelay,
  s.vibrato,
  LISTS.chorus.indexOf(s.chorus),
  s.velocity,
  s.glide,
  s.mono ? 1 : 0,
  s.gain,
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Poli Brass', {  }],
  ['Juno Strings', { saw: 0.8, pulse: 0.3, pwm: 0.4, sub: 0, cutoff: 3500, resonance: 0.1, env: 0.1, attack: 350, decay: 1500, sustain: 0.85, release: 1200, chorus: 'I+II' }],
  ['PWM Pad', { saw: 0, pulse: 0.9, width: 0.4, pwm: 0.7, lfoRate: 0.6, lfoDelay: 0, sub: 0.2, cutoff: 2400, env: 0.1, attack: 600, sustain: 0.9, release: 1500, chorus: 'II' }],
  ['Hoover Stab', { saw: 1, pulse: 0.5, pwm: 0.8, lfoRate: 6, detune: 25, cutoff: 6000, env: -0.2, attack: 2, decay: 300, sustain: 0.7, release: 200, glide: 120, chorus: 'I+II' }],
  ['Poly Bass', { saw: 0.7, sub: 0.8, octave: -1, cutoff: 500, resonance: 0.45, env: 0.5, decay: 250, sustain: 0.3, release: 120, chorus: 'off' }],
  ['Soft Keys', { saw: 0, pulse: 0.6, width: 0.1, sub: 0.3, cutoff: 1500, env: 0.45, decay: 900, sustain: 0.2, release: 500, velocity: 0.8, chorus: 'I' }],
  ['Mono Lead', { saw: 0.9, pulse: 0.3, detune: 12, cutoff: 3000, resonance: 0.35, env: 0.3, vibrato: 0.2, lfoRate: 5.5, lfoDelay: 500, mono: true, glide: 80, chorus: 'off' }],
];

// Its entry for registerInstrument (core/devices/registry.js), but for its card.
export default {
  key: 'poli', name: 'Poli', code: 16,
  about: 'A polyphonic analogue-style synth: one oscillator per voice mixing saw, pulse, sub and noise. The sound goes through a high pass and a resonant 24 dB low pass with one envelope. A delayed LFO and a stereo chorus finish it.',
  tags: 'instrument poli synth polyphonic analog juno pwm chorus pad strings brass',
  of: (x) => settingsOf(x),
  floats: (s) => floatsOf(s),
  device: { code: 110, layout, params },
  presets,
};
