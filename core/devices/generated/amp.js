// Amp (kind amp): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  model: ['clean', 'boost', 'blues', 'rock', 'lead', 'heavy', 'bass'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  gain: [0, 1],
  bass: [0, 1],
  middle: [0, 1],
  treble: [0, 1],
  presence: [0, 1],
  volume: [0, 1],
  output: [-36, 12],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  model: pick(LISTS.model, x?.model, 'clean'),
  gain: clamp(num(x?.gain, 0.5), 0, 1),
  bass: clamp(num(x?.bass, 0.5), 0, 1),
  middle: clamp(num(x?.middle, 0.5), 0, 1),
  treble: clamp(num(x?.treble, 0.5), 0, 1),
  presence: clamp(num(x?.presence, 0.5), 0, 1),
  volume: clamp(num(x?.volume, 0.5), 0, 1),
  output: clamp(num(x?.output, 0), -36, 12),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['model', LISTS.model],
  'gain',
  'bass',
  'middle',
  'treble',
  'presence',
  'volume',
  'output',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('gain', 'Amp gain', 0, 1, '', false),
  kp('bass', 'Amp bass', 0, 1, '', false),
  kp('middle', 'Amp middle', 0, 1, '', false),
  kp('treble', 'Amp treble', 0, 1, '', false),
  kp('presence', 'Amp presence', 0, 1, '', false),
  kp('volume', 'Amp volume', 0, 1, '', false),
  kp('mix', 'Amp dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Clean Sparkle', { model: 'clean', gain: 0.3, treble: 0.7, presence: 0.6 }],
  ['Blues Crunch', { model: 'blues', gain: 0.6, middle: 0.7 }],
  ['Rock Rhythm', { model: 'rock', gain: 0.65, bass: 0.6, treble: 0.6 }],
  ['Lead Sustain', { model: 'lead', gain: 0.85, middle: 0.65, presence: 0.6 }],
  ['Heavy Chug', { model: 'heavy', gain: 0.9, bass: 0.7, middle: 0.3 }],
  ['Bass Grit', { model: 'bass', gain: 0.45, bass: 0.7 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'amp',
  about: 'A guitar amp: clean, boost, blues, rock, lead, heavy or bass, with gain, bass, middle, treble, presence and volume. Put a Cabinet after it for the speaker’s sound.',
  kind: {
    code: 25, name: 'Amp', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
