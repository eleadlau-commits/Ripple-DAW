// Tests' edits made with core/lite.js's functions (node tests: songsetup.mjs; the browser
// checks: ripple.testEdit): the page's song is a read-only mirror of Rust's (songstore.js), so
// a JS oracle's edit is made on a copy and handed to Rust whole as one undoable step (`replace`:
// the fewest edits that make the song the copy). For tests whose subject is something else
// (the engine's sync, a view, undo); never on the page's own path. Resolves with what `fn`
// returned.
export async function jsEdit(song, label, fn) {
  const w = JSON.parse(JSON.stringify({ format: 2, rooms: song.world.rooms, items: song.world.items, links: song.world.links, comments: song.world.comments }));
  const out = fn(w, song.roomId);
  const plain = JSON.parse(JSON.stringify({ room: w.rooms[0], items: w.items, links: w.links, comments: w.comments }));
  await song.command(label, { cmd: 'replace', ...plain });
  return out;
}
