// The song held in Rust (ripple-song, core/song-wasm.js) and the page's copy of it (docs/song.md,
// phase 2). Rust's song is the song: it opens and saves the file (keeping every field, even
// those no app here knows), runs the commands and keeps the exact undo. `world` is the page's
// copy, which everything in the page reads (and lite.js's edits not yet ported to Rust write):
//
// - A Rust command (or an undo, a redo, a refused change taken back) is replayed on the copy
//   from the primitive ops Rust applied (`pull`): it costs what the edit cost.
// - An edit made on the copy in JS (`push`) is found by comparing the copy with what Rust holds,
//   kept here as each entry's JSON (the room's fields, each entry of the room's lists, each
//   item, link and comment), and handed to Rust as the generic exact commands (`set`, `unset`,
//   `insert`, `remove`, `splice`): nothing about any field is known here, so a field added to
//   core/lite.js needs no change in Rust.
//
// The copy is { format: 2, rooms: [room], items, links, comments }, as model.js's world.

const str = (v) => (v === undefined ? undefined : JSON.stringify(v));
// An entry of a list as JSON (undefined in a list is written as null).
const el = (v) => (v === undefined || typeof v === 'function' ? 'null' : JSON.stringify(v));
const LISTS = ['items', 'links', 'comments'];
const OWNERS = new Set(['tracks', 'returns', 'master', 'midi']);

// A command as JSON text, its value given as JSON text already (no second stringify).
const cmdText = (head, valueJson) => (valueJson === undefined ? JSON.stringify(head) : `${JSON.stringify(head).slice(0, -1)},"value":${valueJson}}`);

// Where two lists of JSON texts differ: equal heads `p` and tails `q`.
function ends(a, b) {
  let p = 0;
  while (p < a.length && p < b.length && a[p] === b[p]) p++;
  let q = 0;
  while (q < a.length - p && q < b.length - p && a[a.length - 1 - q] === b[b.length - 1 - q]) q++;
  return [p, q];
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

export class SongStore {
  // `rs`: a RustSong (core/song-wasm.js) just opened or made; its files are taken out of it
  // (the page keeps them: `files`).
  constructor(rs) {
    this.rs = rs;
    this.files = rs.takeFiles();
    const snap = JSON.parse(rs.snapshot());
    this.world = { format: 2, rooms: [snap.room], items: snap.items, links: snap.links, comments: snap.comments };
    this.rs.log(true);
    this.rs.changes(); // nothing from before
    this.cacheAll();
    this.touched = null;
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

  // ---- What Rust holds, as JSON ----

  cacheAll() {
    this.stale?.clear();
    this.roomJson = new Map();
    for (const [k, v] of Object.entries(this.room)) this.cacheKey(k, v);
    this.listJson = {};
    for (const l of LISTS) this.listJson[l] = this.world[l].map(el);
  }
  cacheKey(k, v) {
    if (v === undefined || typeof v === 'function') this.roomJson.delete(k);
    else this.roomJson.set(k, Array.isArray(v) ? v.map(el) : JSON.stringify(v));
  }

  // ---- Rust → the copy ----

  // Replays on the copy what Rust applied since last asked. Whether anything was.
  // Within one pull, an object copied on the way down (under the tracks, returns and master) is
  // copied once, and an entry of a room list touched by many ops is written as JSON once, at
  // the end (`stale`): a renumbering of 500 tracks costs the tracks, not tracks times ops.
  pull() {
    const ops = this.rs.changes();
    if (!ops.length) return false;
    this.fresh = new WeakSet();
    this.stale = new Map();
    try {
      for (const op of ops) this.replay(op);
    } finally {
      for (const k of [...this.stale.keys()]) this.flush(k);
      this.fresh = null;
      this.stale = null;
    }
    return true;
  }

  // The JSON kept of the room list field `k`'s entries that ops changed since (pull's `stale`).
  flush(k) {
    const idx = this.stale?.get(k);
    if (!idx) return;
    this.stale.delete(k);
    const c = this.roomJson.get(k), list = this.room[k];
    if (!Array.isArray(c) || !Array.isArray(list)) { this.cacheKey(k, list); return; }
    for (const i of idx) c[i] = el(list[i]);
  }

  replay(op) {
    const w = this.world;
    if (op.list === 'items') this.mark(false, op.op === 'listIns' ? op.value?.id : w.items[op.idx]?.id);
    if (op.r === 'items') this.mark(false, w.items[op.i]?.id);
    if (op.r === 'room') this.mark(op.path?.length ? op.path[0] : op.key || true);
    if (op.op === 'listIns') {
      w[op.list].splice(op.idx, 0, op.value);
      this.listJson[op.list].splice(op.idx, 0, el(op.value));
      return;
    }
    if (op.op === 'listDel') {
      w[op.list].splice(op.idx, 1);
      this.listJson[op.list].splice(op.idx, 1);
      return;
    }
    if (op.r === 'files' || op.r === 'head') return; // the page keeps the files; the head isn't the song
    const room = op.r === 'room';
    if (op.op === 'setRoot') {
      if (op.r === 'items') this.mark(false, op.value?.id);
      if (room) { w.rooms[0] = op.value; this.cacheAll(); return; }
      w[op.r][op.i] = op.value;
      this.listJson[op.r][op.i] = el(op.value);
      return;
    }
    let o = room ? w.rooms[0] : w[op.r][op.i];
    // Under the tracks, returns, master and MIDI clips, what an op changes is made anew (copied
    // on the way down, as lite.js's edits do): lite.js keeps their readings by the objects
    // (tracksOf, the MIDI clips' views).
    if (room && op.path.length && OWNERS.has(op.path[0])) {
      const fresh = this.fresh;
      for (const s of op.path) {
        const cur = o[s];
        if (fresh?.has(cur)) { o = cur; continue; }
        const c = Array.isArray(cur) ? cur.slice() : { ...cur };
        fresh?.add(c);
        o[s] = c;
        o = c;
      }
    } else for (const s of op.path) o = o[s];
    switch (op.op) {
      case 'put': o[op.key] = op.value; break;
      case 'del': delete o[op.key]; break;
      case 'putAt': putAt(o, op.key, op.value, op.pos); break;
      case 'arrSet': o[op.idx] = op.value; break;
      case 'arrIns': o.splice(op.idx, 0, op.value); break;
      case 'arrDel': o.splice(op.idx, 1); break;
      default: throw new Error(`unknown op ${op.op}`);
    }
    if (!room) { this.listJson[op.r][op.i] = el(w[op.r][op.i]); return; }
    // The room: the field it touched, or just the entry of a list field.
    const r = w.rooms[0];
    if (!op.path.length) { this.stale?.delete(op.key); this.cacheKey(op.key, r[op.key]); return; }
    const k = op.path[0], c = this.roomJson.get(k);
    if (!Array.isArray(c)) { this.stale?.delete(k); this.cacheKey(k, r[k]); return; }
    if (op.path.length === 1) {
      this.flush(k); // (the entries move: what is stale is written where it is first)
      if (op.op === 'arrIns') c.splice(op.idx, 0, el(op.value));
      else if (op.op === 'arrDel') c.splice(op.idx, 1);
      else if (op.op === 'arrSet') c[op.idx] = el(op.value);
      else this.cacheKey(k, r[k]);
    } else if (typeof op.path[1] === 'number') {
      if (!this.stale) { c[op.path[1]] = el(r[k][op.path[1]]); return; }
      let idx = this.stale.get(k);
      if (!idx) this.stale.set(k, (idx = new Set()));
      idx.add(op.path[1]);
    } else {
      this.stale?.delete(k);
      this.cacheKey(k, r[k]);
    }
  }

  // ---- The copy → Rust ----

  // What changed on the copy since Rust last had it: the commands (JSON texts) that make Rust
  // the same, and how to put the copy back (`undo`). Only the room's fields when `keys` is
  // given (an edit known to touch only those).
  diff(keys = null, lists = true) {
    const cmds = [];
    let moved = false;
    const undo = [];
    const room = this.room;
    const rc = this.roomJson;
    const names = keys || new Set([...rc.keys(), ...Object.keys(room)]);
    for (const k of names) {
      const v = room[k], was = rc.get(k);
      if (v === undefined || typeof v === 'function') {
        if (was === undefined) continue;
        cmds.push(cmdText({ cmd: 'unset', target: 'room', path: [k] }));
        undo.push(['room', k, was]);
        rc.delete(k);
        continue;
      }
      if (Array.isArray(v)) {
        const now = v.map(el);
        if (Array.isArray(was)) {
          const [p, q] = ends(was, now);
          const mo = was.length - p - q, mn = now.length - p - q;
          if (!mo && !mn) continue;
          undo.push(['room', k, was]);
          rc.set(k, now);
          if (mo === mn) {
            for (let i = p; i < p + mn; i++) if (was[i] !== now[i]) cmds.push(cmdText({ cmd: 'set', target: 'room', path: [k, i] }, now[i]));
          } else if (mo + mn < now.length) {
            moved = true;
            for (let i = 0; i < mo; i++) cmds.push(cmdText({ cmd: 'remove', target: 'room', path: [k], index: p }));
            for (let j = 0; j < mn; j++) cmds.push(cmdText({ cmd: 'insert', target: 'room', path: [k], index: p + j }, now[p + j]));
          } else {
            moved = true;
            cmds.push(cmdText({ cmd: 'set', target: 'room', path: [k] }, `[${now.join(',')}]`));
          }
          continue;
        }
        const s = `[${now.join(',')}]`;
        if (s === was) { rc.set(k, now); continue; }
        undo.push(['room', k, was]);
        rc.set(k, now);
        cmds.push(cmdText({ cmd: 'set', target: 'room', path: [k] }, s));
        continue;
      }
      const s = JSON.stringify(v);
      if (s === (Array.isArray(was) ? `[${was.join(',')}]` : was)) { if (Array.isArray(was)) rc.set(k, s); continue; }
      undo.push(['room', k, was]);
      rc.set(k, s);
      cmds.push(cmdText({ cmd: 'set', target: 'room', path: [k] }, s));
    }
    if (!keys && lists) {
      for (const l of LISTS) {
        const was = this.listJson[l], now = this.world[l].map(el);
        const [p, q] = ends(was, now);
        const mo = was.length - p - q, mn = now.length - p - q;
        if (!mo && !mn) continue;
        undo.push(['list', l, was]);
        this.listJson[l] = now;
        if (mo === mn) {
          for (let i = p; i < p + mn; i++) if (was[i] !== now[i]) cmds.push(cmdText({ cmd: 'set', target: { list: l, index: i }, path: [] }, now[i]));
        } else {
          moved = true;
          cmds.push(`{"cmd":"splice","list":"${l}","index":${p},"remove":${mo},"insert":[${now.slice(p, p + mn).join(',')}]}`);
        }
      }
    }
    if (undo.length) {
      for (const [kind, k, was] of undo) {
        if (kind === 'room') { this.mark(k); continue; }
        if (k !== 'items') continue;
        // The items that changed: as they are, and as they were.
        const now = this.listJson.items;
        const [p, q] = ends(was, now);
        for (let i = p; i < now.length - q; i++) this.mark(false, this.world.items[i]?.id);
        const same = was.length === now.length;
        for (let i = p; i < was.length - q; i++) if (!same || was[i] !== now[i]) this.mark(false, JSON.parse(was[i])?.id);
      }
    }
    return { cmds, undo, moved };
  }

  // Hands what changed on the copy to Rust (into the step under way, or `quiet`: as no undo
  // step). Whether anything had ('moved' when entries of a list moved: steps made before a
  // quiet one may then no longer apply where they did). With `stepIfMoved` (a label), a quiet
  // edit that moved entries of a list becomes an undo step of its own instead ('step'), so the
  // steps before it still apply: the history is kept (M28 referee bug 6).
  push({ keys = null, quiet = false, lists = true, stepIfMoved = null } = {}) {
    const { cmds, undo, moved } = this.diff(keys, lists);
    if (!cmds.length) return false;
    const text = cmds.length === 1 ? cmds[0] : `{"cmd":"batch","cmds":[${cmds.join(',')}]}`;
    const asStep = quiet && moved && stepIfMoved != null;
    this.rs.log(false); // the copy has it already
    try {
      if (asStep) {
        this.rs.begin(stepIfMoved);
        try { this.rs.applyText(text); } catch (e) { this.rs.abort(); throw e; }
        return this.rs.end() ? 'step' : true;
      }
      if (quiet) this.rs.applyQuiet(text);
      else this.rs.applyText(text);
    } catch (e) {
      // Rust refused it (it changed nothing): the copy goes back to what Rust has.
      this.putBack(undo);
      throw e;
    } finally {
      this.rs.log(true);
    }
    return moved ? 'moved' : true;
  }

  // Puts the copy back to what Rust holds after an edit in JS that isn't handed over (refused,
  // or it threw half way).
  discard() { this.putBack(this.diff().undo); }

  putBack(undo) {
    const room = this.room;
    for (const [kind, k, was] of undo.reverse()) {
      if (kind === 'room') {
        if (was === undefined) { delete room[k]; this.roomJson.delete(k); continue; }
        room[k] = JSON.parse(Array.isArray(was) ? `[${was.join(',')}]` : was);
        this.roomJson.set(k, was);
      } else {
        const now = this.listJson[k];
        const [p, q] = ends(was, now);
        this.world[k].splice(p, now.length - p - q, ...was.slice(p, was.length - q).map((s) => JSON.parse(s)));
        this.listJson[k] = was;
      }
    }
  }

  // ---- Steps ----

  begin(label) { this.rs.begin(label); }
  // Whether the step became an undo step.
  end() { return this.rs.end(); }
  // The step under way taken back (the copy too).
  abort() { this.rs.abort(); this.pull(); }
  // Runs a Rust command (or a list of them, as one) in the step under way, the copy following.
  apply(cmd) {
    try {
      return this.rs.apply(Array.isArray(cmd) ? { cmd: 'batch', cmds: cmd } : cmd);
    } finally {
      this.pull();
    }
  }
  // A command (or list of them) that makes no undo step: what the song keeps without asking (a
  // plug-in's settings read before saving).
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
