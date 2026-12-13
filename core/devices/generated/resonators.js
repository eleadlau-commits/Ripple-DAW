// Resonators (kind resonators): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  filter: ['off', 'lowpass', 'bandpass', 'highpass', 'notch'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  filterFreq: [20, 18000],
  decay: [0, 1],
  color: [0, 1],
  width: [0, 1],
  note: [24, 108],
  fine: [-50, 50],
  gain1: [0, 1],
  'res.0.semis': [-24, 24],
  'res.0.cents': [-50, 50],
  'res.0.gain': [0, 1],
  'res.1.semis': [-24, 24],
  'res.1.cents': [-50, 50],
  'res.1.gain': [0, 1],
  'res.2.semis': [-24, 24],
  'res.2.cents': [-50, 50],
  'res.2.gain': [0, 1],
  'res.3.semis': [-24, 24],
  'res.3.cents': [-50, 50],
  'res.3.gain': [0, 1],
  mix: [0, 1],
  output: [-36, 12],
};

// Entry i of a saved list (nothing when it isn't one).
const at = (list, i) => (Array.isArray(list) ? list[i] : undefined);

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  filter: pick(LISTS.filter, x?.filter, 'off'),
  filterFreq: clamp(num(x?.filterFreq, 1000), 20, 18000),
  modeB: !!x?.modeB,
  decay: clamp(num(x?.decay, 0.5), 0, 1),
  color: clamp(num(x?.color, 0.5), 0, 1),
  width: clamp(num(x?.width, 1), 0, 1),
  note: clamp(num(x?.note, 48), 24, 108),
  fine: clamp(num(x?.fine, 0), -50, 50),
  gain1: clamp(num(x?.gain1, 1), 0, 1),
  res: [
    {
      on: at(x?.res, 0)?.on == null ? true : !!at(x?.res, 0)?.on,
      semis: clamp(Math.round(num(at(x?.res, 0)?.semis, 12)), -24, 24),
      cents: clamp(num(at(x?.res, 0)?.cents, 0), -50, 50),
      gain: clamp(num(at(x?.res, 0)?.gain, 0.8), 0, 1),
    },
    {
      on: at(x?.res, 1)?.on == null ? true : !!at(x?.res, 1)?.on,
      semis: clamp(Math.round(num(at(x?.res, 1)?.semis, 7)), -24, 24),
      cents: clamp(num(at(x?.res, 1)?.cents, 0), -50, 50),
      gain: clamp(num(at(x?.res, 1)?.gain, 0.7), 0, 1),
    },
    {
      on: at(x?.res, 2)?.on == null ? true : !!at(x?.res, 2)?.on,
      semis: clamp(Math.round(num(at(x?.res, 2)?.semis, 3)), -24, 24),
      cents: clamp(num(at(x?.res, 2)?.cents, 0), -50, 50),
      gain: clamp(num(at(x?.res, 2)?.gain, 0.6), 0, 1),
    },
    {
      on: at(x?.res, 3)?.on == null ? true : !!at(x?.res, 3)?.on,
      semis: clamp(Math.round(num(at(x?.res, 3)?.semis, 19)), -24, 24),
      cents: clamp(num(at(x?.res, 3)?.cents, 0), -50, 50),
      gain: clamp(num(at(x?.res, 3)?.gain, 0.5), 0, 1),
    },
  ],
  mix: clamp(num(x?.mix, 0.5), 0, 1),
  output: clamp(num(x?.output, 0), -36, 12),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['filter', LISTS.filter],
  'filterFreq',
  'modeB',
  'decay',
  'color',
  'width',
  'note',
  'fine',
  'gain1',
  'res.0.on',
  'res.0.semis',
  'res.0.cents',
  'res.0.gain',
  'res.1.on',
  'res.1.semis',
  'res.1.cents',
  'res.1.gain',
  'res.2.on',
  'res.2.semis',
  'res.2.cents',
  'res.2.gain',
  'res.3.on',
  'res.3.semis',
  'res.3.cents',
  'res.3.gain',
  'mix',
  'output',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('filterFreq', 'Resonators filter', 20, 18000, 'Hz', true),
  kp('decay', 'Resonators decay', 0, 1, '', false),
  kp('color', 'Resonators color', 0, 1, '', false),
  kp('width', 'Resonators width', 0, 1, '', false),
  kp('note', 'Resonators note', 24, 108, 'st', false),
  kp('mix', 'Resonators dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Minor Chord', { note: 48, decay: 0.6, mix: 0.5 }],
  ['Octaves', { note: 36, res: [{ semis: 12 }, { semis: 24 }, { semis: -12 }, { semis: 19 }], decay: 0.7, color: 0.7 }],
  ['Hollow Mode B', { note: 55, modeB: true, decay: 0.5, filter: 'bandpass', filterFreq: 800 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'resonators',
  about: 'Five tuned resonators that ring at a chord of pitches. Set the root note, then each of the other four as an interval. Decay, Color and Width shape them; a filter picks what feeds them.',
  kind: {
    code: 81, name: 'Resonators', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
