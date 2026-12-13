// Note names, one convention everywhere: Ableton Live's, where MIDI 60 (middle C) is C3, 36 is C1
// and 0 is C-2. Every view and card names notes through this file (core/lite.js re-exports it);
// it imports nothing, so core/devices can use it without a cycle. core/tests/notes.test.js
// checks that no other file makes its own.

export const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];

// The octave number Live gives a MIDI note: 60 → 3.
export const octaveOf = (n) => Math.floor(Math.round(n) / 12) - 2;

// A MIDI note's name: 60 → 'C3', 61 → 'C#3', 36 → 'C1', 0 → 'C-2'. Fractions round to the
// nearest note; nothing (null, NaN) names nothing.
export function noteName(n) {
  if (n == null || !Number.isFinite(Number(n))) return '';
  const r = Math.round(Number(n));
  return `${NOTE_NAMES[((r % 12) + 12) % 12]}${octaveOf(r)}`;
}

// A note from what was typed: 'C3' → 60, 'f#2', 'Db4', '60'; null for nothing, nonsense or a
// note outside 0..127.
export function parseNote(text) {
  const t = String(text ?? '').trim();
  if (!t) return null;
  if (/^\d+$/.test(t)) { const n = Number(t); return n <= 127 ? n : null; }
  const m = /^([a-g])([#b]?)(-?\d)$/i.exec(t);
  if (!m) return null;
  const base = { c: 0, d: 2, e: 4, f: 5, g: 7, a: 9, b: 11 }[m[1].toLowerCase()];
  const p = base + (m[2] === '#' ? 1 : m[2] === 'b' ? -1 : 0) + 12 * (Number(m[3]) + 2);
  return p >= 0 && p <= 127 ? p : null;
}
