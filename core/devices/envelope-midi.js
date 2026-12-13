// Envelope MIDI (engine src/kinds/envelope_midi.rs, MIDI code 45): a MIDI modulator with an
// ADSR envelope that the notes start and let go. Its value moves the parameters it is mapped to
// and can send a CC; Velocity scales it by how hard a note is played, Retrigger starts it again
// at each new note (else only from silence). The notes pass through. Its kind, card and factory
// presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "Envelope MIDI" section of Ableton's public Live 12 manual (no code).

import { registerDevice } from './registry.js';
import generated, { settingsOf } from './generated/envelopeMidi.js';
import { modMapsOf } from '../sound4.js';
import { cardOf, pct, ms, ccName } from './kit6.js';

// The manifest's fields, and the modulator's mappings (the page's own list).
export const envelopeMidiOf = (x) => ({ ...settingsOf(x), maps: modMapsOf(x?.maps) });

// The envelope at `t` ms after a note starts, held for `hold` ms (envelope_midi.rs's Adsr: a
// straight attack, then decay and release falling as exponentials, to within 1% over their time: e^-4.6).
export function envelopeAt(s, t, hold) {
  const stage = (u) => {
    if (u < s.attack) return s.attack > 0 ? u / s.attack : 1;
    return s.sustain + (1 - s.sustain) * Math.exp((-4.6 * (u - s.attack)) / s.decay);
  };
  if (t <= hold) return stage(t);
  return stage(hold) * Math.exp((-4.6 * (t - hold)) / s.release);
}

function card(kit) {
  const time = { min: 0, max: 20000, step: 0.03, show: ms, log: true };
  return cardOf(kit, 'Envelope MIDI', 'envelope-midi', (x, k, { commit, t }) => [
    kit.group('Envelope', k.num('Attack', 'attack', { ...time, min: 0.1, reset: 10 }),
      k.num('Decay', 'decay', { ...time, min: 1, reset: 300 }),
      k.num('Sustain', 'sustain', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      k.num('Release', 'release', { ...time, min: 1, reset: 400 }),
      k.num('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      k.num('CC', 'cc', { min: 0, max: 127, step: 0.1, reset: 0, show: ccName }),
      kit.buttons(k.flag('Retrigger', 'retrigger', 'Start again at each new note, not only from silence'))),
    kit.mapList(x, commit, t, 'Envelope MIDI'),
  ], {
    title: 'Its shape for a note held half the picture',
    draw: (c, s, kt) => {
      const g = c.getContext('2d');
      const W = c.width, H = c.height, r = devicePixelRatio;
      const total = 2 * (s.attack + s.decay) + s.release;
      const hold = s.attack + s.decay;
      kt.grid(g, W, H, false);
      kt.line(g, W, (fx) => envelopeAt(s, fx * total, hold), (v) => H - 3 * r - v * (H - 6 * r), kt.on(s, '#5fe0a8'));
    },
  });
}

export default registerDevice({
  ...generated,
  kind: {
    ...generated.kind,
    settings: (x) => envelopeMidiOf(x),
  },
  card,
});
