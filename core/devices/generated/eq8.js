// EQ Eight (kind eq8): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  'bands.0.type': ['lowCut48', 'lowCut12', 'lowShelf', 'bell', 'notch', 'highShelf', 'highCut12', 'highCut48'],
  'bands.1.type': ['lowCut48', 'lowCut12', 'lowShelf', 'bell', 'notch', 'highShelf', 'highCut12', 'highCut48'],
  'bands.2.type': ['lowCut48', 'lowCut12', 'lowShelf', 'bell', 'notch', 'highShelf', 'highCut12', 'highCut48'],
  'bands.3.type': ['lowCut48', 'lowCut12', 'lowShelf', 'bell', 'notch', 'highShelf', 'highCut12', 'highCut48'],
  'bands.4.type': ['lowCut48', 'lowCut12', 'lowShelf', 'bell', 'notch', 'highShelf', 'highCut12', 'highCut48'],
  'bands.5.type': ['lowCut48', 'lowCut12', 'lowShelf', 'bell', 'notch', 'highShelf', 'highCut12', 'highCut48'],
  'bands.6.type': ['lowCut48', 'lowCut12', 'lowShelf', 'bell', 'notch', 'highShelf', 'highCut12', 'highCut48'],
  'bands.7.type': ['lowCut48', 'lowCut12', 'lowShelf', 'bell', 'notch', 'highShelf', 'highCut12', 'highCut48'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  output: [-24, 24],
  'bands.0.freq': [10, 22000],
  'bands.0.gain': [-15, 15],
  'bands.0.q': [0.1, 18],
  'bands.1.freq': [10, 22000],
  'bands.1.gain': [-15, 15],
  'bands.1.q': [0.1, 18],
  'bands.2.freq': [10, 22000],
  'bands.2.gain': [-15, 15],
  'bands.2.q': [0.1, 18],
  'bands.3.freq': [10, 22000],
  'bands.3.gain': [-15, 15],
  'bands.3.q': [0.1, 18],
  'bands.4.freq': [10, 22000],
  'bands.4.gain': [-15, 15],
  'bands.4.q': [0.1, 18],
  'bands.5.freq': [10, 22000],
  'bands.5.gain': [-15, 15],
  'bands.5.q': [0.1, 18],
  'bands.6.freq': [10, 22000],
  'bands.6.gain': [-15, 15],
  'bands.6.q': [0.1, 18],
  'bands.7.freq': [10, 22000],
  'bands.7.gain': [-15, 15],
  'bands.7.q': [0.1, 18],
};

// Entry i of a saved list (nothing when it isn't one).
const at = (list, i) => (Array.isArray(list) ? list[i] : undefined);

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  output: clamp(num(x?.output, 0), -24, 24),
  bands: [
    {
      on: !!at(x?.bands, 0)?.on,
      type: pick(LISTS['bands.0.type'], at(x?.bands, 0)?.type, 'lowCut48'),
      freq: clamp(num(at(x?.bands, 0)?.freq, 30), 10, 22000),
      gain: clamp(num(at(x?.bands, 0)?.gain, 0), -15, 15),
      q: clamp(num(at(x?.bands, 0)?.q, 0.71), 0.1, 18),
    },
    {
      on: at(x?.bands, 1)?.on == null ? true : !!at(x?.bands, 1)?.on,
      type: pick(LISTS['bands.1.type'], at(x?.bands, 1)?.type, 'lowShelf'),
      freq: clamp(num(at(x?.bands, 1)?.freq, 100), 10, 22000),
      gain: clamp(num(at(x?.bands, 1)?.gain, 0), -15, 15),
      q: clamp(num(at(x?.bands, 1)?.q, 0.71), 0.1, 18),
    },
    {
      on: at(x?.bands, 2)?.on == null ? true : !!at(x?.bands, 2)?.on,
      type: pick(LISTS['bands.2.type'], at(x?.bands, 2)?.type, 'bell'),
      freq: clamp(num(at(x?.bands, 2)?.freq, 250), 10, 22000),
      gain: clamp(num(at(x?.bands, 2)?.gain, 0), -15, 15),
      q: clamp(num(at(x?.bands, 2)?.q, 0.71), 0.1, 18),
    },
    {
      on: at(x?.bands, 3)?.on == null ? true : !!at(x?.bands, 3)?.on,
      type: pick(LISTS['bands.3.type'], at(x?.bands, 3)?.type, 'bell'),
      freq: clamp(num(at(x?.bands, 3)?.freq, 500), 10, 22000),
      gain: clamp(num(at(x?.bands, 3)?.gain, 0), -15, 15),
      q: clamp(num(at(x?.bands, 3)?.q, 0.71), 0.1, 18),
    },
    {
      on: at(x?.bands, 4)?.on == null ? true : !!at(x?.bands, 4)?.on,
      type: pick(LISTS['bands.4.type'], at(x?.bands, 4)?.type, 'bell'),
      freq: clamp(num(at(x?.bands, 4)?.freq, 1000), 10, 22000),
      gain: clamp(num(at(x?.bands, 4)?.gain, 0), -15, 15),
      q: clamp(num(at(x?.bands, 4)?.q, 0.71), 0.1, 18),
    },
    {
      on: at(x?.bands, 5)?.on == null ? true : !!at(x?.bands, 5)?.on,
      type: pick(LISTS['bands.5.type'], at(x?.bands, 5)?.type, 'bell'),
      freq: clamp(num(at(x?.bands, 5)?.freq, 2500), 10, 22000),
      gain: clamp(num(at(x?.bands, 5)?.gain, 0), -15, 15),
      q: clamp(num(at(x?.bands, 5)?.q, 0.71), 0.1, 18),
    },
    {
      on: at(x?.bands, 6)?.on == null ? true : !!at(x?.bands, 6)?.on,
      type: pick(LISTS['bands.6.type'], at(x?.bands, 6)?.type, 'highShelf'),
      freq: clamp(num(at(x?.bands, 6)?.freq, 6000), 10, 22000),
      gain: clamp(num(at(x?.bands, 6)?.gain, 0), -15, 15),
      q: clamp(num(at(x?.bands, 6)?.q, 0.71), 0.1, 18),
    },
    {
      on: !!at(x?.bands, 7)?.on,
      type: pick(LISTS['bands.7.type'], at(x?.bands, 7)?.type, 'highCut12'),
      freq: clamp(num(at(x?.bands, 7)?.freq, 18000), 10, 22000),
      gain: clamp(num(at(x?.bands, 7)?.gain, 0), -15, 15),
      q: clamp(num(at(x?.bands, 7)?.q, 0.71), 0.1, 18),
    },
  ],
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'output',
  'bands.0.on',
  ['bands.0.type', LISTS['bands.0.type']],
  'bands.0.freq',
  'bands.0.gain',
  'bands.0.q',
  'bands.1.on',
  ['bands.1.type', LISTS['bands.1.type']],
  'bands.1.freq',
  'bands.1.gain',
  'bands.1.q',
  'bands.2.on',
  ['bands.2.type', LISTS['bands.2.type']],
  'bands.2.freq',
  'bands.2.gain',
  'bands.2.q',
  'bands.3.on',
  ['bands.3.type', LISTS['bands.3.type']],
  'bands.3.freq',
  'bands.3.gain',
  'bands.3.q',
  'bands.4.on',
  ['bands.4.type', LISTS['bands.4.type']],
  'bands.4.freq',
  'bands.4.gain',
  'bands.4.q',
  'bands.5.on',
  ['bands.5.type', LISTS['bands.5.type']],
  'bands.5.freq',
  'bands.5.gain',
  'bands.5.q',
  'bands.6.on',
  ['bands.6.type', LISTS['bands.6.type']],
  'bands.6.freq',
  'bands.6.gain',
  'bands.6.q',
  'bands.7.on',
  ['bands.7.type', LISTS['bands.7.type']],
  'bands.7.freq',
  'bands.7.gain',
  'bands.7.q',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'eq8',
  about: 'An eight-band EQ. Each band is a cut, a shelf, a bell or a notch, at the frequency, gain and Q you drag on its curve. Use it for detailed tone shaping.',
  kind: {
    code: 14, name: 'EQ Eight', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
