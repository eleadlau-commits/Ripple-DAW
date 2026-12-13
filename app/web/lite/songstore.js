// The song held in Rust (ripple-song, core/song-wasm.js) and the page's read-only mirror of it
// (docs/song.md, "The API a client uses"). Rust's song is the song: it opens and saves the file
// (keeping every field, even those no app here knows), runs the commands and keeps the exact
// undo. `world` is the page's mirror, which everything in the page reads, and nothing in the
// page writes: every edit is a Rust command (song.js command, change + rust, live), and the
// mirror follows the primitive ops Rust applied (`pull`): a command, an undo or a redo costs
// the page what the edit cost. (M31: the generic JSON-diff path that handed edits made on the
// copy to Rust is gone.)
//
// The mirror is copy-on-write below the room: an op makes every object on its path anew (once
// per pull), so an object a view holds never changes under it, and lite.js's readings kept by
// object (tracksOf, the MIDI clips' views) stay right. The room object and the world object
// keep their identity.
//
// Strict (tests, dev: `?strict` in the page's address, always in Node unless
// RIPPLE_SONG_STRICT=0): the mirror is frozen, and the world and room objects refuse writes, so
// an edit that reaches the mirror outside a command fails loudly where it is made.
//
// The mirror is { format: 2, rooms: [room], items, links, comments }, as model.js's world.

const LISTS = ['items', 'links', 'comments'];

// Whether mirrors are strict unless asked otherwise.
export const STRICT_DEFAULT = (() => {
  try {
    if (typeof process !== 'undefined' && process.versions?.node) return process.env.RIPPLE_SONG_STRICT !== '0';
    if (globalThis.RIPPLE_SONG_STRICT != null) return !!globalThis.RIPPLE_SONG_STRICT;
    return typeof location !== 'undefined' && new URLSearchParams(location.search).has('strict');
  } catch {
    return false;
  }
})();

function deepFreeze(v) {
  if (v === null || typeof v !== 'object' || Object.isFrozen(v)) return v;
  Object.freeze(v);
  if (Array.isArray(v)) { for (const x of v) deepFreeze(x); } else { for (const k in v) deepFreeze(v[k]); }
  return v;
}

// Puts `key` at position `pos` among an object's keys (Rust's PutAt: a deleted field put back
// where it was).
function putAt(o, key, value, pos) {
  const all = Object.entries(o);
  if (pos >= all.length) { o[key] = value; return; }
  for (const [k] of all) delete o[k];
  all.splice(pos, 0, [key, value]);
  for (const [k, v] of all) o[k] = v;
}

const refuse = (what) => {
  throw new TypeError(`The song's mirror is read-only: ${what} is an edit outside a Rust command (song.command, song.change with song.rust, song.live; docs/song.md)`);
};

export class SongStore {
  // `rs`: a RustSong (core/song-wasm.js) just opened or made; its files are taken out of it
  // (the page keeps them: `files`).
  constructor(rs, { strict = STRICT_DEFAULT } = {}) {
    this.rs = rs;
    this.strict = !!strict;
    this.files = rs.takeFiles();
    const snap = JSON.parse(rs.snapshot());
    // The mirror as the store writes it (`w`, `w.rooms[0]` its room) and as the page reads it.
    this.w = { format: 2, rooms: null, items: snap.items, links: snap.links, comments: snap.comments };
    this.writing = 0;
    if (this.strict) {
      for (const l of LISTS) deepFreeze(this.w[l]);
      const store = this;
      const guard = (name) => ({
        set(t, k, v) { if (!store.writing) refuse(`${name}.${String(k)} = …`); t[k] = v; return true; },
        deleteProperty(t, k) { if (!store.writing) refuse(`delete ${name}.${String(k)}`); delete t[k]; return true; },
        defineProperty(t, k, d) { if (!store.writing) refuse(`defining ${name}.${String(k)}`); return Reflect.defineProperty(t, k, d); },
        setPrototypeOf() { refuse(`${name}'s prototype`); },
      });
      this.roomGuard = guard('room');
      this.world = new Proxy(this.w, guard('world'));
    } else {
      this.world = this.w;
    }
    this.setRoom(snap.room);
    this.rs.log(true);
    this.rs.changes(); // nothing from before
    this.touched = null;
  }

  // The room as the store writes it, and as the mirror shows it.
  setRoom(room) {
    this.rawRoom = room;
    if (this.strict) {
      for (const k in room) deepFreeze(room[k]);
      this.w.rooms = Object.freeze([new Proxy(room, this.roomGuard)]);
    } else {
      this.w.rooms = [room];
    }
  }

  // What changed since last asked, for the engine's sync: { room: whether the room did (but
  // for when it was last changed, `updated`, which every edit stamps), ids: the items that
  // did (added, changed or taken away) } (links and comments aren't heard).
  takeTouched() { const t = this.touched || { room: false, ids: new Set() }; this.touched = null; return t; }
  mark(room, id) {
    const t = (this.touched ||= { room: false, ids: new Set() });
    if (room && room !== 'updated') t.room = true;
    if (id != null) t.ids.add(id);
  }

  get room() { return this.world.rooms[0]; }

  close() { this.rs.close(); this.rs = null; }

  // ---- Rust → the mirror ----

  // Replays on the mirror what Rust applied since last asked. Whether anything was. Within one
  // pull an object copied on the way down is copied once (a renumbering of 500 tracks costs
  // the tracks, not tracks times ops).
  pull() {
    const ops = this.rs.changes();
    if (!ops.length) return false;
    this.fresh = new Set();
    this.writing++;
    try {
      for (const op of ops) this.replay(op);
    } finally {
      this.writing--;
      if (this.strict) for (const o of this.fresh) Object.freeze(o);
      this.fresh = null;
    }
    return true;
  }

  // `x` copied unless this pull made it (a list or an object).
  own(x) {
    if (this.fresh.has(x)) return x;
    const c = Array.isArray(x) ? x.slice() : { ...x };
    this.fresh.add(c);
    return c;
  }
  // The world's list `l`, made this pull's own.
  list(l) {
    const a = this.w[l];
    if (this.fresh.has(a) || !this.strict) return a; // (not strict: kept, and spliced in place)
    return (this.w[l] = this.own(a));
  }

  replay(op) {
    const w = this.w;
    const value = this.strict ? deepFreeze(op.value) : op.value;
    if (op.list === 'items') this.mark(false, op.op === 'listIns' ? value?.id : w.items[op.idx]?.id);
    if (op.r === 'items') this.mark(false, w.items[op.i]?.id);
    if (op.r === 'room') this.mark(op.path?.length ? op.path[0] : op.key || true);
    if (op.op === 'listIns') { this.list(op.list).splice(op.idx, 0, value); return; }
    if (op.op === 'listDel') { this.list(op.list).splice(op.idx, 1); return; }
    if (op.r === 'files' || op.r === 'head') return; // the page keeps the files; the head isn't the song
    const room = op.r === 'room';
    if (op.op === 'setRoot') {
      if (op.r === 'items') this.mark(false, value?.id);
      if (room) { this.setRoom({ ...value }); return; }
      this.list(op.r)[op.i] = value;
      return;
    }
    let o;
    if (room) o = this.rawRoom;
    else {
      const l = this.list(op.r);
      o = l[op.i] = this.own(l[op.i]);
    }
    for (const s of op.path) o = o[s] = this.own(o[s]);
    switch (op.op) {
      case 'put': o[op.key] = value; break;
      case 'del': delete o[op.key]; break;
      case 'putAt': putAt(o, op.key, value, op.pos); break;
      case 'arrSet': o[op.idx] = value; break;
      case 'arrIns': o.splice(op.idx, 0, value); break;
      case 'arrDel': o.splice(op.idx, 1); break;
      default: throw new Error(`unknown op ${op.op}`);
    }
    // A room field written whole: frozen as it is put (its parts already are).
    if (room && !op.path.length && this.strict && value && typeof value === 'object') Object.freeze(value);
  }

  // ---- Steps ----

  begin(label) { this.rs.begin(label); }
  // Whether the step became an undo step.
  end() { return this.rs.end(); }
  // The step under way taken back (the mirror too).
  abort() { this.rs.abort(); this.pull(); }
  // Where the open step is (a live gesture's), and what it made since taken back.
  stepMark() { return this.rs.mark(); }
  rollback(mark) { const r = this.rs.rollback(mark); this.pull(); return r; }
  // Runs a Rust command (or a list of them, as one) in the step under way, the mirror following.
  apply(cmd) {
    try {
      return this.rs.apply(Array.isArray(cmd) ? { cmd: 'batch', cmds: cmd } : cmd);
    } finally {
      this.pull();
    }
  }
  // A command (or list of them) that makes no undo step: what the song keeps without asking (a
  // plug-in's settings read before saving, a tempo followed from outside, the render matrix).
  applyQuiet(cmd) {
    try {
      return this.rs.applyQuiet(Array.isArray(cmd) ? { cmd: 'batch', cmds: cmd } : cmd);
    } finally {
      this.pull();
    }
  }
  undo() { const label = this.rs.undo(); this.pull(); return label; }
  redo() { const label = this.rs.redo(); this.pull(); return label; }
  history() { return this.rs.history(); }
  clearHistory() { this.rs.clearHistory(); }

  // The song as a .ripple file, with these files ({ id: { mime, data } }).
  save(files) { return this.rs.saveWith(JSON.stringify(files)); }
}
