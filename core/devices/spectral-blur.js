// Spectral Blur (engine src/kinds/spectral_blur.rs, code 71): smears a band of the spectrum
// (Freq 1 to Freq 2) over time into a reverb-like cloud at the sound's own pitches. Halo sets
// how long it holds (50 ms to 20 s), Residual keeps some of the band's own sound, Freeze holds
// the cloud. Its kind, card and factory presets (docs/devices.md), registered by one line in
// index.js. Ripple Spectral (the plug-in, docs/plugin.md) can wrap the same engine kind.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("Spectral Blur",
// Creative Extensions); Wishart, *Audible Design*; Zölzer (ed.), *DAFX*, ch. 7. See
// THIRD_PARTY.md.

import { registerDevice, kp, num, clamp } from './registry.js';
import { cardOf, pct, db, hz, ms } from './kit6.js';

export function spectralBlurOf(x) {
  const low = clamp(num(x?.low, 200), 20, 20000);
  return {
    on: x?.on !== false,
    low,
    high: clamp(num(x?.high, 8000), low, 20000),
    halo: clamp(num(x?.halo, 0.5), 0, 1),
    residual: clamp(num(x?.residual, 0), 0, 1),
    wet: clamp(num(x?.wet, 0), -24, 12),
    freeze: !!x?.freeze,
    mix: clamp(num(x?.mix, 0.5), 0, 1),
  };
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
  key: 'spectralBlur',
  about: 'Smears a band of the spectrum, from Freq 1 to Freq 2, over time into a reverb-like cloud at the sound’s own pitches. Halo sets how long it holds, from 50 ms to 20 s. Residual keeps some of the band’s own sound, and Freeze holds the cloud.',
  kind: {
    code: 71, name: 'Spectral Blur', role: 'audio', settings: (x) => spectralBlurOf(x),
    // BlurSettings::from_floats order.
    layout: ['on', 'low', 'high', 'halo', 'residual', 'wet', 'freeze', 'mix'],
    params: [
      kp('low', 'Spectral Blur freq 1', 20, 20000, 'Hz', true), kp('high', 'Spectral Blur freq 2', 20, 20000, 'Hz', true),
      kp('halo', 'Spectral Blur halo', 0, 1), kp('residual', 'Spectral Blur residual', 0, 1), kp('mix', 'Spectral Blur dry/wet', 0, 1),
    ],
  },
  card,
  check: { card: 'spectral-blur', heard: { mix: 1, wet: -24 } },
  presets: [
    ['Shimmer Wash', { low: 1500, high: 16000, halo: 0.7, mix: 0.4 }],
    ['Endless Pad', { halo: 0.95, mix: 0.6 }],
    ['Low Smear', { low: 40, high: 400, halo: 0.6, residual: 0.5 }],
    ['Vocal Halo', { low: 300, high: 6000, halo: 0.45, mix: 0.3 }],
  ],
});
