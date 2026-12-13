// External Audio Effect (kind externalFx): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  gainOut: [-70, 24],
  gainIn: [-70, 24],
  mix: [0, 1],
  latency: [0, 9600],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: x?.on !== false,
  gainOut: clamp(num(x?.gainOut, 0), -70, 24),
  gainIn: clamp(num(x?.gainIn, 0), -70, 24),
  mix: clamp(num(x?.mix, 1), 0, 1),
  invert: !!x?.invert,
  latency: clamp(Math.round(num(x?.latency, 0)), 0, 9600),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'audioTo',
  'audioTo',
  'audioFrom',
  'audioFrom',
  'gainOut',
  'gainIn',
  'mix',
  'invert',
  'latency',
  'id',
  'id',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('gainOut', 'External Audio Effect gain out', -70, 24, 'dB', false),
  kp('gainIn', 'External Audio Effect gain in', -70, 24, 'dB', false),
  kp('mix', 'External Audio Effect dry/wet', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Outboard Compressor (3/4)', { audioTo: '3/4', audioFrom: '3/4' }],
  ['Guitar Pedal (mono 3)', { audioTo: '3', audioFrom: '3', gainOut: -12, gainIn: 6 }],
  ['Spring Reverb Send (50%)', { audioTo: '3/4', audioFrom: '3/4', mix: 0.5 }],
];

// What scripts/check-lite.cjs looks for.
export const check = { card: 'external-fx' };

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'externalFx',
  about: 'Sends the track’s sound out of your audio interface to a hardware effect and brings it back through the interface’s inputs. Set the gain each way, Dry/Wet and phase. Ping measures the round trip so delay compensation keeps the hardware in time. It works in the desktop app; in the browser the sound passes through.',
  kind: {
    code: 69, name: 'External Audio Effect', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
  check,
};
