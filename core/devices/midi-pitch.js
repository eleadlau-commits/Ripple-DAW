// Pitch (engine src/kinds/midi_pitch.rs, MIDI code 41): transposes notes by up to four octaves
// either way and keeps them inside a range (Lowest and Range); outside it a note is blocked,
// folded by octaves into the range, or held at its edge. A note's own expression follows it.
// Its kind, card and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "Pitch" section of Ableton's public Live 12 manual (no code).

import { registerDevice, kp, num, clamp, pick } from './registry.js';
import { cardOf, st } from './kit6.js';

export const PITCH_MODES = ['block', 'fold', 'limit'];
const MODE_NAMES = { block: 'Block', fold: 'Fold', limit: 'Limit' };
const NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
export const noteName = (p) => `${NAMES[Math.round(p) % 12]}${Math.floor(Math.round(p) / 12) - 2}`;

export function midiPitchOf(x) {
  return {
    on: x?.on !== false,
    pitch: Math.round(clamp(num(x?.pitch, 0), -48, 48)),
    lowest: Math.round(clamp(num(x?.lowest, 0), 0, 127)),
    range: Math.round(clamp(num(x?.range, 127), 0, 127)),
    mode: pick(PITCH_MODES, x?.mode, 'block'),
  };
}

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
  key: 'midiPitch',
  about: 'Transposes notes by up to four octaves either way and keeps them inside a range. A note outside Lowest and Range is blocked, folded by octaves into the range, or held at its edge. Each note’s own expression goes with it.',
  kind: {
    code: 41, name: 'Pitch', role: 'midi', settings: (x) => midiPitchOf(x),
    // PitchSettings::from_floats order.
    layout: ['on', 'pitch', 'lowest', 'range', ['mode', PITCH_MODES]],
    params: [kp('pitch', 'Pitch transpose', -48, 48, 'st')],
  },
  card,
  check: { card: 'midi-pitch' },
  presets: [
    ['Octave Up', { pitch: 12 }],
    ['Octave Down', { pitch: -12 }],
    ['Bass Range', { lowest: 28, range: 24, mode: 'fold' }],
    ['Fifth Up', { pitch: 7 }],
  ],
});
