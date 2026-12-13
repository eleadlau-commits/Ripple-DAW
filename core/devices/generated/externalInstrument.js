// External Instrument (instrument externalInstrument): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  gain: [-70, 24],
  latency: [0, 9600],
  channel: [1, 16],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  gain: clamp(num(x?.gain, 0), -70, 24),
  latency: clamp(Math.round(num(x?.latency, 0)), 0, 9600),
  channel: clamp(Math.round(num(x?.channel, 1)), 1, 16),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'midiTo',
  'midiTo',
  'channel',
  'audioFrom',
  'audioFrom',
  'gain',
  'latency',
  'id',
  'id',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('gain', 'External Instrument gain', -70, 24, 'dB', false),
];

// Settings as the engine's numbers, in layout order.
export const floatsOf = (s) => [
  0,
  0,
  0,
  0,
  0,
  s.gain,
  s.latency,
  0,
  0,
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Hardware Synth (3/4, channel 1)', { audioFrom: '3/4', channel: 1 }],
];

// Its entry for registerInstrument (core/devices/registry.js), but for its card.
export default {
  key: 'externalInstrument', name: 'External Instrument', code: 18,
  about: 'Plays a hardware synth from the track: notes and controllers go out over USB MIDI, and its sound comes back through the audio interface’s inputs. Ping times a note’s round trip so delay compensation keeps it in time. It plays in the desktop app only.',
  tags: 'instrument external hardware synth midi out outboard',
  of: (x) => settingsOf(x),
  floats: (s) => floatsOf(s),
  device: { code: 112, layout, params },
  presets,
};
