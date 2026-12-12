// Before a song is mended (model.js mend, Flowstate's own and copied verbatim), the shapes mend
// takes for granted are made true, so a damaged file (a field of the wrong type, a hole in a
// list) opens instead of throwing part way. Only what is not of its shape is dropped; every
// field that is keeps its name and value. Found by core/tests/fuzz.test.js (M24 W6); the same
// guards belong in model.js itself (Flowstate's repo), after which this has nothing to do.

const plain = (x) => x != null && typeof x === 'object' && !Array.isArray(x);
const list = (x) => (Array.isArray(x) ? x.filter(plain) : []);

// `b`: unpack's { room, items, links, comments, files }. Returns the same, tidied (copies where
// something changed; the rest is shared).
export function tidyBundle(b) {
  const room = { ...b.room };
  // normRuler reads its fields off it.
  if (!plain(room.ruler)) delete room.ruler;
  for (const k of ['tags', 'markers', 'layers', 'sections']) if (room[k] != null) room[k] = list(room[k]);
  if (room.finished != null && !plain(room.finished)) room.finished = null;
  const items = list(b.items).map((i) => {
    const out = { ...i };
    // A memo's takes and a lyric's versions: mend picks the active one by id; mediaOf reads every
    // take of every item.
    for (const k of ['takes', 'versions']) if (out[k] != null) out[k] = list(out[k]);
    if (out.anchor != null && !plain(out.anchor)) out.anchor = null;
    return out;
  });
  return { ...b, room, items, links: list(b.links), comments: list(b.comments), files: plain(b.files) ? b.files : {} };
}
