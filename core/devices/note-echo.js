// Note Echo (engine src/kinds/note_echo.rs, MIDI code 42): repeats each note as MIDI, a delay
// time apart (a note value of the tempo when synced), each quieter by Feedback and moved by
// Pitch, until it falls below the floor or Repeats run out. Thru lets the played note sound as
// well. Its kind, card and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "Note Echo" section of Ableton's public Live 12 manual (no code).

import { registerDevice } from './registry.js';
import generated, { settingsOf } from './generated/noteEcho.js';
import { cardOf, timeKnob, pct, st } from './kit6.js';

export const noteEchoOf = settingsOf;

// The echoes of one note (note_echo.rs echo_count): each { k, beats after, velocity, pitch }.
export function echoesOf(s, pitch, velocity) {
  const out = [];
  let v = velocity;
  for (let k = 1; k <= s.repeats; k += 1) {
    v *= s.feedback;
    const p = pitch + k * s.pitch;
    if (v < Math.max(s.floor, 1 / 127) || p < 0 || p > 127) break;
    out.push({ k, beats: k * s.beats, velocity: v, pitch: p });
  }
  return out;
}

function card(kit) {
  return cardOf(kit, 'Note Echo', 'note-echo', (x, k, { live, commit }) => [
    kit.group('Echo', timeKnob(kit, k.num, x, live, commit, 'Note Echo', 'Time', 'beats', 'ms', x.sync, 1, 4000),
      k.num('Feedback', 'feedback', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      k.num('Pitch', 'pitch', { min: -24, max: 24, step: 0.1, reset: 0, show: st }),
      k.num('Repeats', 'repeats', { min: 1, max: 16, step: 0.1, reset: 4, show: (v) => `${Math.round(v)}` }),
      k.num('Floor', 'floor', { min: 0, max: 1, step: 0.005, reset: 0.05, show: pct }),
      kit.buttons(k.flag('Sync', 'sync', 'A note value of the song’s tempo'), k.flag('Thru', 'thru', 'The played note sounds too, not only its echoes'))),
  ]);
}

export default registerDevice({
  ...generated,
  card,
});
