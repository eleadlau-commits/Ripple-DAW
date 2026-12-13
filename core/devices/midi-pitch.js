// Pitch (engine src/kinds/midi_pitch.rs, MIDI code 41): transposes notes by up to four octaves
// either way and keeps them inside a range (Lowest and Range); outside it a note is blocked,
// folded by octaves into the range, or held at its edge. A note's own expression follows it.
// Its kind, card and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "Pitch" section of Ableton's public Live 12 manual (no code).

import { registerDevice, clamp } from './registry.js';
import generated, { settingsOf, LISTS } from './generated/midiPitch.js';
import { cardOf, st } from './kit6.js';
import { noteName } from '../notes.js';

export const PITCH_MODES = LISTS.mode;
const MODE_NAMES = { block: 'Block', fold: 'Fold', limit: 'Limit' };

export const midiPitchOf = settingsOf;

// Where a note of `pitch` goes, or null when it is blocked (midi_pitch.rs moved).
export function movedPitch(s, pitch) {
  const lo = s.lowest, hi = Math.min(127, s.lowest + s.range);
  let p = pitch + s.pitch;
  if (p < lo || p > hi) {
    if (s.mode === 'block') return null;
    if (s.mode === 'fold' && hi - lo >= 11) { while (p < lo) p += 12; while (p > hi) p -= 12; } else p = clamp(p, lo, hi);
  }
  return p >= 0 && p <= 127 ? p : null;
}

function card(kit) {
  return cardOf(kit, 'Pitch', 'midi-pitch', (x, k) => [
    kit.group('Pitch', k.num('Pitch', 'pitch', { min: -48, max: 48, step: 0.1, reset: 0, show: st }),
      k.num('Lowest', 'lowest', { min: 0, max: 127, step: 0.1, reset: 0, show: noteName }),
      k.num('Range', 'range', { min: 0, max: 127, step: 0.1, reset: 127, show: (v) => `${Math.round(v)} st` }),
      k.choice('Mode', 'mode', PITCH_MODES, MODE_NAMES, 'Outside the range: Block drops the note, Fold moves it by octaves into the range, Limit holds it at the edge')),
  ]);
}

export default registerDevice({
  ...generated,
  card,
});
