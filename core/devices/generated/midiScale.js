// Scale (kind midiScale): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  mode: ['major', 'minor', 'dorian', 'phrygian', 'lydian', 'mixolydian', 'locrian', 'harmonic-minor', 'melodic-minor', 'major-pentatonic', 'minor-pentatonic', 'blues', 'whole-tone', 'diminished'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  root: [0, 11],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  follow: x?.follow !== false,
  root: clamp(Math.round(num(x?.root, 0)), 0, 11),
  mode: pick(LISTS.mode, x?.mode, 'major'),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'root',
  'mode',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'midiScale',
  about: 'Keeps notes in a scale. By default it follows the clip’s scale; or give it a root and a scale of its own. Notes outside the scale move to the nearest note in it.',
  kind: {
    code: 34, name: 'Scale', role: 'midi', settings: (x) => settingsOf(x),
    layout, params,
  },
};
