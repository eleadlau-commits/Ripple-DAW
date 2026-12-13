// Auto Filter (kind autoFilter): generated from its manifest (ripple_engine::kinds) by
// `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.
import { kp, num, clamp, pick } from '../registry.js';

// The choices' entries, by field.
export const LISTS = {
  type: ['lowpass', 'highpass', 'bandpass', 'notch'],
  lfoShape: ['sine', 'triangle', 'sawUp', 'sawDown', 'square', 'random'],
};

// The numbers' ranges, by field: [min, max].
export const RANGES = {
  cutoff: [20, 20000],
  resonance: [0, 1],
  drive: [0, 24],
  lfoAmount: [0, 1],
  lfoRate: [0.01, 40],
  lfoBeats: [0.0625, 16],
  lfoStereo: [0, 360],
  envAmount: [-1, 1],
  envAttack: [0.1, 1000],
  envRelease: [1, 3000],
  mix: [0, 1],
};

// Its saved settings, each held to its range (its default when missing or wrong).
export const settingsOf = (x) => ({
  on: !!x?.on,
  type: pick(LISTS.type, x?.type, 'lowpass'),
  cutoff: clamp(num(x?.cutoff, 2000), 20, 20000),
  resonance: clamp(num(x?.resonance, 0.3), 0, 1),
  drive: clamp(num(x?.drive, 0), 0, 24),
  lfoAmount: clamp(num(x?.lfoAmount, 0), 0, 1),
  lfoShape: pick(LISTS.lfoShape, x?.lfoShape, 'sine'),
  lfoSync: !!x?.lfoSync,
  lfoRate: clamp(num(x?.lfoRate, 1), 0.01, 40),
  lfoBeats: clamp(num(x?.lfoBeats, 1), 0.0625, 16),
  lfoStereo: clamp(num(x?.lfoStereo, 0), 0, 360),
  envAmount: clamp(num(x?.envAmount, 0), -1, 1),
  envAttack: clamp(num(x?.envAttack, 5), 0.1, 1000),
  envRelease: clamp(num(x?.envRelease, 200), 1, 3000),
  mix: clamp(num(x?.mix, 1), 0, 1),
});

// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).
export const layout = [
  'on',
  ['type', LISTS.type],
  'cutoff',
  'resonance',
  'drive',
  'lfoAmount',
  ['lfoShape', LISTS.lfoShape],
  'lfoSync',
  'lfoRate',
  'lfoBeats',
  'lfoStereo',
  'envAmount',
  'envAttack',
  'envRelease',
  'mix',
];

// What automation, macros, clip envelopes, modulators and knob surfaces move.
export const params = [
  kp('cutoff', 'Auto Filter cutoff', 20, 20000, 'Hz', true),
  kp('resonance', 'Auto Filter resonance', 0, 1, '', false),
  kp('drive', 'Auto Filter drive', 0, 24, 'dB', false),
  kp('lfoAmount', 'Auto Filter LFO amount', 0, 1, '', false),
  kp('lfoRate', 'Auto Filter LFO rate', 0.01, 40, 'Hz', true),
  kp('envAmount', 'Auto Filter envelope', -1, 1, '', false),
  kp('mix', 'Auto Filter dry/wet', 0, 1, '', false),
];

// Its entry for registerDevice (core/devices/registry.js), but for its card.
export default {
  key: 'autoFilter',
  about: 'A resonant filter (low pass, high pass, band pass or notch) that can move by itself. An LFO sweeps it, free or on the beat, and an envelope follower opens it as the sound gets louder. Drive adds grit.',
  kind: {
    code: 8, name: 'Auto Filter', role: 'audio', settings: (x) => settingsOf(x),
    layout, params,
  },
};
