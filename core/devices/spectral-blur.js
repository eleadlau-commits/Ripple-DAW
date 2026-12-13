// Spectral Blur (engine src/kinds/spectral_blur.rs, code 71): smears a band of the spectrum
// (Freq 1 to Freq 2) over time into a reverb-like cloud at the sound's own pitches. Halo sets
// how long it holds (50 ms to 20 s), Residual keeps some of the band's own sound, Freeze holds
// the cloud. Its kind, card and factory presets (docs/devices.md), registered by one line in
// index.js. Ripple Spectral (the plug-in, docs/plugin.md) can wrap the same engine kind.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("Spectral Blur",
// Creative Extensions); Wishart, *Audible Design*; Zölzer (ed.), *DAFX*, ch. 7. See
// THIRD_PARTY.md.

import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf } from './generated/spectralBlur.js';
import { cardOf, pct, db, hz, ms } from './kit6.js';

// The manifest's fields, with the high band held above the low one (the page's own rule).
export function spectralBlurOf(x) {
  const s = settingsOf(x);
  s.high = clamp(num(x?.high, 8000), s.low, 20000);
  return s;
}

// The blur's time constant, seconds (spectral_blur.rs halo_seconds).
export const haloSeconds = (halo) => 0.05 * 400 ** clamp(halo, 0, 1);

function card(kit) {
  return cardOf(kit, 'Spectral Blur', 'spectral-blur', (x, k) => [
    kit.group('Band', k.num('Freq 1', 'low', { min: 20, max: 20000, step: 0.02, reset: 200, show: hz, log: true }),
      k.num('Freq 2', 'high', { min: 20, max: 20000, step: 0.02, reset: 8000, show: hz, log: true }),
      k.num('Halo', 'halo', { min: 0, max: 1, step: 0.005, reset: 0.5, show: (v) => ms(1000 * haloSeconds(v)) })),
    kit.group('Mix', k.num('Residual', 'residual', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      k.num('Wet Gain', 'wet', { min: -24, max: 12, step: 0.1, reset: 0, show: db }),
      k.num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      kit.buttons(k.flag('Freeze', 'freeze', 'Hold the cloud as it is and take in no more sound'))),
  ], {
    title: 'The band it blurs, across the spectrum',
    draw: (c, s, kt) => {
      const g = c.getContext('2d');
      const W = c.width, H = c.height;
      kt.grid(g, W, H, true);
      const a = kt.xOfFreq(s.low) * W, b = kt.xOfFreq(s.high) * W;
      g.fillStyle = kt.on(s, 'rgba(120, 200, 255, 0.35)', 'rgba(90,96,112,0.3)');
      g.fillRect(a, H * (1 - 0.3 - 0.6 * s.halo), Math.max(2, b - a), H);
    },
  });
}

export default registerDevice({
  ...generated,
  kind: {
    ...generated.kind,
    settings: (x) => spectralBlurOf(x),
  },
  card,
});
