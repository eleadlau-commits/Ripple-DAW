// Granulator (instrument granulator): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  mode: ['classic', 'cloud'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  position: [0, 1],
  spray: [0, 2000],
  size: [5, 1000],
  density: [1, 200],
  pitch: [-48, 48],
  variation: [0, 24],
  shape: [0, 1],
  scan: [-4, 4],
  spread: [0, 1],
  root: [0, 127],
  'amp.attack': [0, 20000],
  'amp.decay': [1, 20000],
  'amp.sustain': [0, 1],
  'amp.release': [1, 20000],
  velocity: [0, 1],
  reverse: [0, 1],
  gain: [-60, 12],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  mode: pick(LISTS.mode, x?.mode, 'classic'),
  position: clamp(num(x?.position, 0.25), 0, 1),
  spray: clamp(num(x?.spray, 20), 0, 2000),
  size: clamp(num(x?.size, 80), 5, 1000),
  density: clamp(num(x?.density, 30), 1, 200),
  pitch: clamp(num(x?.pitch, 0), -48, 48),
  variation: clamp(num(x?.variation, 0), 0, 24),
  shape: clamp(num(x?.shape, 0.75), 0, 1),
  scan: clamp(num(x?.scan, 0), -4, 4),
  freeze: !!x?.freeze,
  spread: clamp(num(x?.spread, 0.3), 0, 1),
  root: clamp(Math.round(num(x?.root, 60)), 0, 127),
  amp: {
    attack: clamp(num(x?.amp?.attack, 10), 0, 20000),
    decay: clamp(num(x?.amp?.decay, 300), 1, 20000),
    sustain: clamp(num(x?.amp?.sustain, 1), 0, 1),
    release: clamp(num(x?.amp?.release, 400), 1, 20000),
  },
  velocity: clamp(num(x?.velocity, 0.5), 0, 1),
  reverse: clamp(num(x?.reverse, 0), 0, 1),
  gain: clamp(num(x?.gain, -6), -60, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  ['mode', LISTS.mode],
  'position',
  'spray',
  'size',
  'density',
  'pitch',
  'variation',
  'shape',
  'scan',
  'freeze',
  'spread',
  'root',
  'amp.attack',
  'amp.decay',
  'amp.sustain',
  'amp.release',
  'velocity',
  'reverse',
  'gain',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('position', 'Granulator position', 0, 1, '', false),
  kp('spray', 'Granulator spray', 0, 2000, 'ms', false),
  kp('size', 'Granulator grain size', 5, 1000, 'ms', true),
  kp('density', 'Granulator density', 1, 200, '/s', true),
  kp('pitch', 'Granulator pitch', -48, 48, 'st', false),
  kp('variation', 'Granulator pitch variation', 0, 24, 'st', false),
  kp('shape', 'Granulator grain shape', 0, 1, '', false),
  kp('scan', 'Granulator scan', -4, 4, '', false),
  kp('spread', 'Granulator spread', 0, 1, '', false),
  kp('amp.attack', 'Granulator attack', 0, 20000, 'ms', false),
  kp('amp.decay', 'Granulator decay', 1, 20000, 'ms', true),
  kp('amp.sustain', 'Granulator sustain', 0, 1, '', false),
  kp('amp.release', 'Granulator release', 1, 20000, 'ms', true),
  kp('velocity', 'Granulator velocity', 0, 1, '', false),
  kp('reverse', 'Granulator reverse', 0, 1, '', false),
  kp('gain', 'Granulator volume', -60, 12, 'dB', false),
];

// Settings as the engine's numbers, in layout order.
export const floatsOf = (s) => [
  LISTS.mode.indexOf(s.mode),
  s.position,
  s.spray,
  s.size,
  s.density,
  s.pitch,
  s.variation,
  s.shape,
  s.scan,
  s.freeze ? 1 : 0,
  s.spread,
  s.root,
  s.amp.attack,
  s.amp.decay,
  s.amp.sustain,
  s.amp.release,
  s.velocity,
  s.reverse,
  s.gain,
];

// Its entry for registerInstrument (core/devices/registry.js), but for its card.
export default {
  key: 'granulator', name: 'Granulator', code: 10,
  about: 'Plays a sample of the song as clouds of small grains. Position picks where in the sample they come from, Size and Density how long and how many they are, and Spray how far they wander. Freeze holds the moment; Scan moves through the sample on its own.',
  tags: 'instrument granular granulator grains sample cloud texture',
  of: (x) => settingsOf(x),
  floats: (s) => floatsOf(s),
  device: { code: 104, layout, params },
};
