// Color Limiter (engine src/kinds/color_limiter.rs, code 75): a look-ahead limiter with colour.
// Gain pushes into the Ceiling, Saturation rounds the peaks before the limiter catches them,
// Color tilts which end breaks up first. Its kind, card and factory presets (docs/devices.md),
// registered by one line in index.js.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("Color Limiter",
// Creative Extensions); Lemire, "Streaming maximum-minimum filter using no more than three
// comparisons per element" (2006) for the running minimum. See THIRD_PARTY.md.

import { registerDevice } from './registry.js';
import generated, { settingsOf } from './generated/colorLimiter.js';
import { cardOf, drawCurve, pct, db, ms, signed } from './kit6.js';

export const LOOKAHEADS = [1.5, 3, 6];
const LOOK_NAMES = LOOKAHEADS.map((v) => `${v} ms`);

export const colorLimiterOf = settingsOf;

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
  ...generated,
  card,
});
