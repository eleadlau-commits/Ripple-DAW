// Bass (instrument bass): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  wave: [0, 1],
  width: [0, 1],
  sub: [0, 1],
  osc2: [0, 1],
  detune: [0, 50],
  noise: [0, 1],
  octave: [-2, 1],
  cutoff: [20, 20000],
  resonance: [0, 1],
  env: [0, 1],
  fDecay: [10, 5000],
  accent: [0, 1],
  drive: [0, 1],
  glide: [0, 2000],
  attack: [0.5, 20000],
  decay: [1, 20000],
  sustain: [0, 1],
  release: [1, 20000],
  key: [0, 1],
  velocity: [0, 1],
  gain: [-60, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  wave: clamp(num(x?.wave, 0), 0, 1),
  width: clamp(num(x?.width, 0), 0, 1),
  sub: clamp(num(x?.sub, 0.5), 0, 1),
  osc2: clamp(num(x?.osc2, 0), 0, 1),
  detune: clamp(num(x?.detune, 7), 0, 50),
  noise: clamp(num(x?.noise, 0), 0, 1),
  octave: clamp(Math.round(num(x?.octave, -1)), -2, 1),
  cutoff: clamp(num(x?.cutoff, 400), 20, 20000),
  resonance: clamp(num(x?.resonance, 0.4), 0, 1),
  env: clamp(num(x?.env, 0.5), 0, 1),
  fDecay: clamp(num(x?.fDecay, 300), 10, 5000),
  accent: clamp(num(x?.accent, 0.5), 0, 1),
  drive: clamp(num(x?.drive, 0.2), 0, 1),
  glide: clamp(num(x?.glide, 60), 0, 2000),
  attack: clamp(num(x?.attack, 2), 0.5, 20000),
  decay: clamp(num(x?.decay, 800), 1, 20000),
  sustain: clamp(num(x?.sustain, 0.8), 0, 1),
  release: clamp(num(x?.release, 80), 1, 20000),
  key: clamp(num(x?.key, 0.3), 0, 1),
  velocity: clamp(num(x?.velocity, 0.4), 0, 1),
  gain: clamp(num(x?.gain, -10), -60, 12),
  legato: x?.legato !== false,
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'wave',
  'width',
  'sub',
  'osc2',
  'detune',
  'noise',
  'octave',
  'cutoff',
  'resonance',
  'env',
  'fDecay',
  'accent',
  'drive',
  'glide',
  'legato',
  'attack',
  'decay',
  'sustain',
  'release',
  'key',
  'velocity',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('wave', 'Bass wave', 0, 1, '', false),
  kp('width', 'Bass width', 0, 1, '', false),
  kp('sub', 'Bass sub', 0, 1, '', false),
  kp('osc2', 'Bass osc 2', 0, 1, '', false),
  kp('detune', 'Bass detune', 0, 50, 'ct', false),
  kp('noise', 'Bass noise', 0, 1, '', false),
  kp('cutoff', 'Bass cutoff', 20, 20000, 'Hz', true),
  kp('resonance', 'Bass resonance', 0, 1, '', false),
  kp('env', 'Bass filter envelope', 0, 1, '', false),
  kp('fDecay', 'Bass filter decay', 10, 5000, 'ms', true),
  kp('accent', 'Bass accent', 0, 1, '', false),
  kp('drive', 'Bass drive', 0, 1, '', false),
  kp('glide', 'Bass glide', 0, 2000, 'ms', false),
  kp('attack', 'Bass attack', 0.5, 20000, 'ms', true),
  kp('decay', 'Bass decay', 1, 20000, 'ms', true),
  kp('sustain', 'Bass sustain', 0, 1, '', false),
  kp('release', 'Bass release', 1, 20000, 'ms', true),
  kp('key', 'Bass key tracking', 0, 1, '', false),
  kp('velocity', 'Bass velocity', 0, 1, '', false),
  kp('gain', 'Bass volume', -60, 12, 'dB', false),
];

// Settings as the engine's numbers, in layout order.
export const floatsOf = (s) => [
  s.wave,
  s.width,
  s.sub,
  s.osc2,
  s.detune,
  s.noise,
  s.octave,
  s.cutoff,
  s.resonance,
  s.env,
  s.fDecay,
  s.accent,
  s.drive,
  s.glide,
  s.legato ? 1 : 0,
  s.attack,
  s.decay,
  s.sustain,
  s.release,
  s.key,
  s.velocity,
  s.gain,
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Rubber Bass', {  }],
  ['Acid Line', { wave: 0, sub: 0, cutoff: 300, resonance: 0.85, env: 0.6, fDecay: 220, accent: 0.9, drive: 0.4, glide: 70, sustain: 0.9, octave: -1 }],
  ['Square Acid', { wave: 1, sub: 0, cutoff: 250, resonance: 0.8, env: 0.65, fDecay: 180, accent: 0.9, drive: 0.5, glide: 70 }],
  ['Sub Bass', { wave: 1, width: 0, sub: 1, cutoff: 180, resonance: 0.1, env: 0.1, drive: 0, glide: 0, release: 120 }],
  ['Reese', { wave: 0, osc2: 1, detune: 22, sub: 0.3, cutoff: 900, resonance: 0.2, env: 0.15, fDecay: 900, drive: 0.35, glide: 40 }],
  ['Pluck Bass', { wave: 0.3, sub: 0.4, cutoff: 250, resonance: 0.3, env: 0.7, fDecay: 120, decay: 350, sustain: 0.2, glide: 0, legato: false }],
  ['Growl', { wave: 0.6, width: 0.6, osc2: 0.5, detune: 9, noise: 0.05, cutoff: 600, resonance: 0.6, env: 0.4, fDecay: 400, drive: 0.9 }],
];

// Its entry for registerInstrument (core/devices/registry.js), but for its card.
export default {
  key: 'bass', name: 'Bass', code: 17,
  about: 'A mono bass synth: a saw-to-square oscillator, a detuned second saw, a sub and noise into a resonant ladder filter with its own decay. Notes played harder than 100 accent, and overlapping notes slide with glide. Drive adds grit.',
  tags: 'instrument bass synth mono monophonic acid 303 sub reese ladder glide slide accent',
  of: (x) => settingsOf(x),
  floats: (s) => floatsOf(s),
  device: { code: 111, layout, params },
  presets,
};
