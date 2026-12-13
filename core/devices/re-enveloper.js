// Re-Enveloper (engine src/kinds/re_enveloper.rs, code 72): reshapes each of three bands'
// envelopes. Above 0 a band's E/C sharpens its attacks and shortens its tails (expands), below
// 0 it softens them and holds them longer (compresses). Attack and Release set the quick
// follower, Sensitivity the slow one. Its kind, card and factory presets (docs/devices.md),
// registered by one line in index.js.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("Re-Enveloper",
// Creative Extensions); Zölzer (ed.), *DAFX*, ch. 4. See THIRD_PARTY.md.

import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf } from './generated/reEnveloper.js';
import { cardOf, db, ms, hz, signed, pct } from './kit6.js';

const BANDS = ['low', 'mid', 'high'];

// The manifest's fields, with the high band held above the low one (the page's own rule).
export function reEnveloperOf(x) {
  const s = settingsOf(x);
  s.high = clamp(num(x?.high, 2500), s.low * 1.5, 16000);
  return s;
}

// A band's gain for its quick and slow levels (re_enveloper.rs reshape_gain).
export function reshapeGain(quick, slow, amount) {
  if (quick < 1e-7 || slow < 1e-7 || amount === 0) return 1;
  return clamp((quick / slow) ** (2 * amount), 1 / 16, 16);
}

function card(kit) {
  return cardOf(kit, 'Re-Enveloper', 're-enveloper', (x, k) => [
    kit.group('Bands', k.num('Low', 'low', { min: 30, max: 2000, step: 0.02, reset: 250, show: hz, log: true }),
      k.num('High', 'high', { min: 45, max: 16000, step: 0.02, reset: 2500, show: hz, log: true }),
      k.num('Attack', 'attack', { min: 0.1, max: 200, step: 0.03, reset: 2, show: ms, log: true }),
      k.num('Release', 'release', { min: 5, max: 2000, step: 0.03, reset: 60, show: ms, log: true }),
      k.num('Sensitivity', 'sensitivity', { min: 20, max: 2000, step: 0.03, reset: 300, show: ms, log: true })),
    kit.group('E/C', ...BANDS.map((b) => k.num(b[0].toUpperCase() + b.slice(1), `${b}Amount`, { min: -1, max: 1, step: 0.005, reset: 0, show: signed }))),
    kit.group('Gain', ...BANDS.map((b) => k.num(b[0].toUpperCase() + b.slice(1), `${b}Gain`, { min: -24, max: 24, step: 0.1, reset: 0, show: db })),
      k.num('Output', 'output', { min: -24, max: 24, step: 0.1, reset: 0, show: db }),
      k.num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct })),
  ], {
    title: 'Each band’s E/C: up sharpens hits, down holds tails',
    draw: (c, s, kt) => {
      const g = c.getContext('2d');
      const W = c.width, H = c.height;
      g.clearRect(0, 0, W, H);
      g.fillStyle = '#22262f';
      g.fillRect(0, H / 2, W, 1);
      BANDS.forEach((b, i) => {
        const v = s[`${b}Amount`];
        g.fillStyle = kt.on(s, v >= 0 ? '#ffb454' : '#5fb3ff');
        const x0 = (i + 0.2) * (W / 3), w = 0.6 * (W / 3);
        g.fillRect(x0, v >= 0 ? H / 2 - (v * H) / 2.2 : H / 2, w, Math.max(1, (Math.abs(v) * H) / 2.2));
      });
    },
  });
}

export default registerDevice({
  ...generated,
  kind: {
    ...generated.kind,
    settings: (x) => reEnveloperOf(x),
  },
  card,
});
