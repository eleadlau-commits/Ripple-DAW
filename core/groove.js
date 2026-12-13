// The groove pool as the page reads it (Live's Groove Pool). The arithmetic and every edit are
// Rust's (engine/crates/ripple-song: src/groove.rs, src/cmd/groove.rs); this asks ripple_song.wasm
// its questions and names the commands. The page's song module hands it the loaded module
// (useGrooveMaths) as it starts; until then grooves play straight.
//
// Saved: room.groove { amount, grooves: { [id]: { timing, random, velocity, base?, quantize? } },
// custom?: [{ id, name, len, hits: [[beat, velocity]], base }] }; a MIDI clip's or slot's
// `groove`, an audio clip's (memo item's) `groove`: a groove's id (isGrooveId).
//
// Commands (song.command(label, { cmd, ... })): setGroovePool { amount?, groove?, changes? },
// addGroove { name, len, hits, base? ... }, importGroove { text, name? },
// extractGroove { id, hits?, levels? }, renameGroove { groove, name }, removeGroove { groove },
// setClipGroove { id, groove ('' none) }, commitGroove { id, hits? } (docs/song.md).

let lib = null;
export function useGrooveMaths(l) { lib = l; }
export const hasGrooveMaths = () => !!lib;

// The built-in swings and the custom grooves' ids (lite.rs and lite.js keep a clip's groove
// only when it is one).
const BUILTIN = new Set([8, 16].flatMap((d) => [54, 58, 62, 66, 71].map((p) => `swing${d}-${p}`)));
export function isGrooveId(g) {
  return typeof g === 'string' && (BUILTIN.has(g) || (/^groove-[A-Za-z0-9-]+$/.test(g) && g.length <= 40));
}

// Base's choices (Live's): [beats, name].
export const GROOVE_BASES = [[1, '1/4'], [0.5, '1/8'], [1 / 3, '1/8T'], [0.25, '1/16'], [1 / 6, '1/16T'], [0.125, '1/32']];

const ask = (q) => lib.groove(q);
const kept = new WeakMap(); // pool object → its list

// The pool (`room.groove`): { amount, grooves: [{ id, name, builtin, base, quantize, timing,
// random, velocity, len, hits }] }, built-in swings first.
export function grooveList(pool) {
  if (!lib) return { amount: 1, grooves: [] };
  const key = pool && typeof pool === 'object' ? pool : null;
  if (key && kept.has(key)) return kept.get(key);
  const out = ask({ q: 'list', pool: pool ?? null });
  if (key) kept.set(key, out);
  return out;
}

// A clip's notes (beats) as they play under its groove; `b0` the song beat its beat 0 is on.
export function playedNotes(notes, groove, pool, b0 = 0) {
  if (!lib || !groove || !notes?.length) return notes;
  return ask({ q: 'notes', notes, groove, pool: pool ?? null, b0 });
}

// A warped audio clip's [beat, frame] points as they play under its groove: its transients
// (`hits`, frames) move with the groove; `beat0` the song beat of the recording's beat 0.
export function playedPoints(points, hits, beat0, groove, pool) {
  if (!lib || !groove) return points;
  return ask({ q: 'points', points, hits: Array.from(hits || []), beat0, groove, pool: pool ?? null });
}

// A groove's file (.agr: Ripple's own groove format, since Live's isn't published).
export function grooveFile(pool, groove) {
  return ask({ q: 'file', pool: pool ?? null, groove });
}
