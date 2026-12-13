// Tests' set-up of a song (node --test app/web/lite/*.test.mjs): the page's song is a read-only
// mirror of Rust's (songstore.js), so a test that builds its song with core/lite.js's functions
// builds it on a copy and hands it over whole (song.adopt: a fresh Rust song, no history), as
// opening a file would. Edits a test checks (their steps, undo) are Rust commands.
export function setUp(song, fn) {
  const w = JSON.parse(JSON.stringify({ format: 2, rooms: song.world.rooms, items: song.world.items, links: song.world.links, comments: song.world.comments }));
  const out = fn(w, song.roomId);
  song.adopt(w);
  return out;
}

// A JS oracle's edit (`fn(world, roomId)`, core/lite.js's functions: random-song.js EDITS) made
// on a copy and handed to Rust whole as one undoable step (`replace`: the fewest edits that make
// the song the copy), for tests whose subject is undo, redo and the engine's sync, not the edit.
// Resolves with what `fn` returned.
export async function jsEdit(song, label, fn) {
  const w = JSON.parse(JSON.stringify({ format: 2, rooms: song.world.rooms, items: song.world.items, links: song.world.links, comments: song.world.comments }));
  const out = fn(w, song.roomId);
  const plain = JSON.parse(JSON.stringify({ room: w.rooms[0], items: w.items, links: w.links, comments: w.comments }));
  await song.command(label, { cmd: 'replace', ...plain });
  return out;
}

// random-song.js EDITS as the page makes them: the track edits that renumber (insert, delete,
// move, group, ungroup) as their Rust commands (whose answers renumber what the engine holds in
// one step: song.js relaneNow), the rest through jsEdit.
const lanesOf = (song) => song.tracks().length;
const anyLane = (song, R) => R.int(Math.max(1, lanesOf(song)));
const TRACK_EDITS = {
  'insert audio track': (song, R) => ({ cmd: 'insertTrack', lane: anyLane(song, R) }),
  'insert MIDI track': (song, R) => ({ cmd: 'insertTrack', lane: anyLane(song, R), midi: true }),
  'delete track': (song, R) => lanesOf(song) > 2 && { cmd: 'deleteTracks', lanes: [anyLane(song, R)] },
  'move tracks': (song, R) => ({ cmd: 'moveTracks', lanes: [anyLane(song, R)], to: anyLane(song, R) }),
  'group tracks': (song, R) => { const a = anyLane(song, R); return { cmd: 'groupTracks', lanes: [a, a + 1].filter((l) => l < lanesOf(song)) }; },
  'ungroup': (song) => { const g = song.tracks().findIndex((t) => t.group); return g >= 0 && { cmd: 'ungroup', lane: g }; },
};
export async function randomEdit(song, [name, fn], R) {
  const f = TRACK_EDITS[name];
  if (!f) return jsEdit(song, name, (w, r) => fn(w, r, R));
  const c = f(song, R);
  return c ? song.command(name, c) : null;
}
