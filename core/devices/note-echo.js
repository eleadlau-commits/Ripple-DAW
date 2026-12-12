// Note Echo (engine src/kinds/note_echo.rs, MIDI code 42): repeats each note as MIDI, a delay
// time apart (a note value of the tempo when synced), each quieter by Feedback and moved by
// Pitch, until it falls below the floor or Repeats run out. Thru lets the played note sound as
// well. Its kind, card and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "Note Echo" section of Ableton's public Live 12 manual (no code).

import { registerDevice, kp, num, clamp } from './registry.js';
import { cardOf, timeKnob, pct, st } from './kit6.js';

export function noteEchoOf(x) {
  return {
    on: x?.on !== false,
    sync: x?.sync !== false,
    beats: clamp(num(x?.beats, 0.5), 1 / 32, 8),
    ms: clamp(num(x?.ms, 250), 1, 4000),
    feedback: clamp(num(x?.feedback, 0.6), 0, 1),
    pitch: Math.round(clamp(num(x?.pitch, 0), -24, 24)),
    repeats: Math.round(clamp(num(x?.repeats, 4), 1, 16)),
    thru: x?.thru !== false,
    floor: clamp(num(x?.floor, 0.05), 0, 1),
  };
}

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
  key: 'noteEcho',
  about: 'Repeats each note as MIDI, a set time apart (a note value when synced). Each repeat is quieter by Feedback and can move in pitch, until it falls below the floor or the repeats run out. Thru lets the note you played sound as well.',
  kind: {
    code: 42, name: 'Note Echo', role: 'midi', settings: (x) => noteEchoOf(x),
    // EchoSettings::from_floats order.
    layout: ['on', 'sync', 'beats', 'ms', 'feedback', 'pitch', 'repeats', 'thru', 'floor'],
    params: [kp('feedback', 'Note Echo feedback', 0, 1), kp('floor', 'Note Echo floor', 0, 1)],
  },
  card,
  check: { card: 'note-echo' },
  presets: [
    ['Eighth Echoes', { beats: 0.5, feedback: 0.7, repeats: 6 }],
    ['Dotted Bounce', { beats: 0.75, feedback: 0.6 }],
    ['Rising Octaves', { beats: 0.25, pitch: 12, repeats: 3, feedback: 0.8 }],
    ['Fifths Down', { beats: 0.5, pitch: -7, repeats: 4 }],
  ],
});
