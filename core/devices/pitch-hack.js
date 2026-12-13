// Pitch Hack (engine src/kinds/pitch_hack.rs, code 73): a delay whose echoes are cut into grains,
// each transposed, sometimes jumped by an interval (Random) and sometimes played backwards
// (Reverse). Its kind, card and factory presets (docs/devices.md), registered by one line in
// index.js.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("Pitch Hack", Creative
// Extensions); Roads, *Microsound*, ch. 5. See THIRD_PARTY.md.

import { registerDevice } from './registry.js';
import generated, { settingsOf } from './generated/pitchHack.js';
import { cardOf, timeKnob, pct, st } from './kit6.js';

export const pitchHackOf = settingsOf;

function card(kit) {
  return cardOf(kit, 'Pitch Hack', 'pitch-hack', (x, k, { live, commit }) => [
    kit.group('Delay', timeKnob(kit, k.num, x, live, commit, 'Pitch Hack', 'Time', 'beats', 'ms', x.sync, 10, 2000),
      kit.buttons(k.flag('Sync', 'sync', 'A note value of the song’s tempo')),
      k.num('Feedback', 'feedback', { min: 0, max: 0.95, step: 0.005, reset: 0.3, show: pct }),
      k.num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct })),
    kit.group('Pitch', k.num('Transpose', 'transpose', { min: -36, max: 36, step: 0.05, reset: 0, show: st }),
      k.num('Interval', 'interval', { min: -24, max: 24, step: 0.05, reset: 12, show: st }),
      k.num('Random', 'random', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      k.num('Reverse', 'reverse', { min: 0, max: 1, step: 0.005, reset: 0, show: pct })),
  ]);
}

export default registerDevice({
  ...generated,
  card,
});
