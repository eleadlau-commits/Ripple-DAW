// Color Limiter (engine src/kinds/color_limiter.rs, code 75): a look-ahead limiter with colour.
// Gain pushes into the Ceiling, Saturation rounds the peaks before the limiter catches them,
// Color tilts which end breaks up first. Its kind, card and factory presets (docs/devices.md),
// registered by one line in index.js.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("Color Limiter",
// Creative Extensions); Lemire, "Streaming maximum-minimum filter using no more than three
// comparisons per element" (2006) for the running minimum. See THIRD_PARTY.md.

import { registerDevice, kp, num, clamp } from './registry.js';
import { cardOf, drawCurve, pct, db, ms, signed } from './kit6.js';

export const LOOKAHEADS = [1.5, 3, 6];
const LOOK_NAMES = LOOKAHEADS.map((v) => `${v} ms`);

export function colorLimiterOf(x) {
  return {
    on: x?.on !== false,
    gain: clamp(num(x?.gain, 0), 0, 24),
    ceiling: clamp(num(x?.ceiling, -0.3), -24, 0),
    release: clamp(num(x?.release, 80), 1, 1000),
    lookahead: Math.round(clamp(num(x?.lookahead, 1), 0, 2)),
    saturation: clamp(num(x?.saturation, 0.3), 0, 1),
    color: clamp(num(x?.color, 0), -1, 1),
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

// The steady curve, dB in to dB out: Gain then a hard ceiling (the release aside).
export const limitDb = (inDb, gain, ceiling) => Math.min(inDb + gain, ceiling);

function card(kit) {
  return cardOf(kit, 'Color Limiter', 'color-limiter', (x, k) => [
    kit.group('Limit', k.num('Gain', 'gain', { min: 0, max: 24, step: 0.1, reset: 0, show: db }),
      k.num('Ceiling', 'ceiling', { min: -24, max: 0, step: 0.1, reset: -0.3, show: db }),
      k.num('Release', 'release', { min: 1, max: 1000, step: 0.03, reset: 80, show: ms, log: true }),
      k.choice('Look', 'lookahead', [0, 1, 2], LOOK_NAMES, 'How far ahead it looks for peaks (and its latency)')),
    kit.group('Color', k.num('Saturation', 'saturation', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
      k.num('Color', 'color', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      k.num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct })),
  ], {
    title: 'Level out (up) for level in (across, -48 to 0 dB)',
    draw: (c, s, kt) => drawCurve(c, kt, (fx) => (limitDb(-48 + 48 * fx, s.gain, s.ceiling) + 48) / 48, kt.on(s, '#ffd166'), true),
  });
}

export default registerDevice({
  key: 'colorLimiter',
  about: 'A look-ahead limiter with character. Gain pushes the sound into the Ceiling, Saturation rounds the peaks before the limiter catches them, and Color picks which end of the spectrum breaks up first.',
  kind: {
    code: 75, name: 'Color Limiter', role: 'audio', settings: (x) => colorLimiterOf(x),
    // ColorSettings::from_floats order.
    layout: ['on', 'gain', 'ceiling', 'release', 'lookahead', 'saturation', 'color', 'mix'],
    params: [
      kp('gain', 'Color Limiter gain', 0, 24, 'dB'), kp('ceiling', 'Color Limiter ceiling', -24, 0, 'dB'), kp('release', 'Color Limiter release', 1, 1000, 'ms', true),
      kp('saturation', 'Color Limiter saturation', 0, 1), kp('color', 'Color Limiter color', -1, 1), kp('mix', 'Color Limiter dry/wet', 0, 1),
    ],
  },
  card,
  check: { card: 'color-limiter', heard: { ceiling: -24 } },
  presets: [
    ['Loud and Warm', { gain: 6, saturation: 0.5, color: -0.3 }],
    ['Bright Squash', { gain: 10, saturation: 0.7, color: 0.5, release: 40 }],
    ['Clean Ceiling', { gain: 3, saturation: 0, lookahead: 2 }],
    ['Drum Smash', { gain: 14, release: 20, saturation: 0.6, mix: 0.6 }],
  ],
});
