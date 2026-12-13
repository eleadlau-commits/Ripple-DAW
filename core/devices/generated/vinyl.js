// Vinyl Distortion (kind vinyl): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  traceDrive: [0, 1],
  traceFreq: [50, 18000],
  traceWidth: [0.1, 4],
  pinchDrive: [0, 1],
  pinchFreq: [50, 18000],
  pinchWidth: [0.1, 4],
  crackle: [0, 1],
  density: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  traceDrive: clamp(num(x?.traceDrive, 0.4), 0, 1),
  traceFreq: clamp(num(x?.traceFreq, 4000), 50, 18000),
  traceWidth: clamp(num(x?.traceWidth, 2), 0.1, 4),
  pinchDrive: clamp(num(x?.pinchDrive, 0), 0, 1),
  pinchFreq: clamp(num(x?.pinchFreq, 2000), 50, 18000),
  pinchWidth: clamp(num(x?.pinchWidth, 1), 0.1, 4),
  pinchSoft: x?.pinchSoft == null ? true : !!x?.pinchSoft,
  pinchStereo: x?.pinchStereo == null ? true : !!x?.pinchStereo,
  crackle: clamp(num(x?.crackle, 0.2), 0, 1),
  density: clamp(num(x?.density, 0.3), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  'traceDrive',
  'traceFreq',
  'traceWidth',
  'pinchDrive',
  'pinchFreq',
  'pinchWidth',
  'pinchSoft',
  'pinchStereo',
  'crackle',
  'density',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('traceDrive', 'Vinyl tracing drive', 0, 1, '', false),
  kp('traceFreq', 'Vinyl tracing frequency', 50, 18000, 'Hz', true),
  kp('pinchDrive', 'Vinyl pinch drive', 0, 1, '', false),
  kp('pinchFreq', 'Vinyl pinch frequency', 50, 18000, 'Hz', true),
  kp('crackle', 'Vinyl crackle', 0, 1, '', false),
  kp('density', 'Vinyl crackle density', 0, 1, '', false),
];

// Factory presets: [name, settings over the defaults].
export const presets = [
  ['Old Record', { traceDrive: 0.5, crackle: 0.35, density: 0.4 }],
  ['Dusty Loop', { traceDrive: 0.3, pinchDrive: 0.25, crackle: 0.5, density: 0.6 }],
  ['Pinched Mids', { traceDrive: 0, pinchDrive: 0.6, pinchFreq: 1500, crackle: 0 }],
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'vinyl',
  about: 'The faults of a record. Tracing adds warm distortion in one band, Pinch adds a stereo distortion that comes and goes, and Crackle adds dust and clicks at the density you set.',
  kind: {
    code: 80, name: 'Vinyl Distortion', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
  presets,
};
