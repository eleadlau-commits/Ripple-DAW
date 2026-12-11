// Autosave and crash recovery. While the song has unsaved changes it is kept in IndexedDB
// (the browser's and the desktop app's own storage, never the song's file): about 30 s after a
// change, and at once when the page is hidden or closed. A save to the file (Ctrl+S) clears it.
// Opening Workspace again after a crash, or after leaving with unsaved changes, offers what was
// kept ("Recover unsaved changes"); nothing is ever replaced without asking.
//
// Cheap on purpose: the song's text is small (its rooms and items, a few hundred kB at most)
// and is written when the page is idle; audio files are written once each, one per idle turn,
// and never again (a media id always names the same audio).
//
// Records: { key: `${session}:${roomId}`, session, roomId, title, savedAt, room, items, links,
// comments, media: [ids] }; files: media id → { mime, data } (base64, as the song keeps them).
// A session is one open page; it holds a Web Lock while open, so another page never offers
// (or deletes) a live page's record.

export const EVERY = 30_000; // ms after a change
const KEEP = 8; // records kept at most (the newest)

// The store, in IndexedDB. Each method returns a promise.
export function idbStore(name = 'ripple-autosave') {
  let db = null;
  const open = () => db || (db = new Promise((resolve, reject) => {
    const req = indexedDB.open(name, 1);
    req.onupgradeneeded = () => {
      req.result.createObjectStore('records', { keyPath: 'key' });
      req.result.createObjectStore('files');
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  }));
  const run = async (store, mode, fn) => {
    const d = await open();
    return new Promise((resolve, reject) => {
      const tx = d.transaction(store, mode);
      const req = fn(tx.objectStore(store));
      tx.oncomplete = () => resolve(req?.result);
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error);
    });
  };
  return {
    records: () => run('records', 'readonly', (s) => s.getAll()),
    putRecord: (r) => run('records', 'readwrite', (s) => s.put(r)),
    deleteRecord: (key) => run('records', 'readwrite', (s) => s.delete(key)),
    fileKeys: () => run('files', 'readonly', (s) => s.getAllKeys()),
    file: (id) => run('files', 'readonly', (s) => s.get(id)),
    putFile: (id, f) => run('files', 'readwrite', (s) => s.put(f, id)),
    deleteFile: (id) => run('files', 'readwrite', (s) => s.delete(id)),
  };
}

// The same, in memory (tests, and where IndexedDB is missing).
export function memoryStore() {
  const records = new Map(), files = new Map();
  const copy = (x) => (x == null ? x : structuredClone(x));
  return {
    records: async () => [...records.values()].map(copy),
    putRecord: async (r) => { records.set(r.key, copy(r)); },
    deleteRecord: async (key) => { records.delete(key); },
    fileKeys: async () => [...files.keys()],
    file: async (id) => copy(files.get(id)),
    putFile: async (id, f) => { files.set(id, copy(f)); },
    deleteFile: async (id) => { files.delete(id); },
  };
}

// The sessions of other pages that are open now (they hold their lock), or null when this
// browser can't tell (then every other session's record counts as left behind).
export async function liveSessions() {
  try {
    const q = await navigator.locks.query();
    return new Set(q.held.map((l) => l.name).filter((n) => n.startsWith('ripple-autosave:')).map((n) => n.slice(16)));
  } catch {
    return null;
  }
}

// Holds this page's lock for as long as it is open.
export function holdSession(session) {
  try { navigator.locks.request(`ripple-autosave:${session}`, () => new Promise(() => {})); } catch { /* no Web Locks */ }
}

// opts: { store, session, song: { dirty, roomId, autosaveState() → record fields, files },
// now, setTimer(fn, ms) → handle, clearTimer, idle(fn): runs fn when the page is idle,
// live(): the open sessions (liveSessions) }
export class Autosave {
  constructor(opts) {
    this.store = opts.store;
    this.session = opts.session;
    this.song = opts.song;
    this.now = opts.now || (() => Date.now());
    this.setTimer = opts.setTimer || ((fn, ms) => setTimeout(fn, ms));
    this.clearTimer = opts.clearTimer || ((h) => clearTimeout(h));
    this.idle = opts.idle || ((fn) => (typeof requestIdleCallback === 'function' ? requestIdleCallback(() => fn(), { timeout: 2000 }) : setTimeout(fn, 0)));
    this.live = opts.live || liveSessions;
    this.every = opts.every ?? EVERY;
    this.timer = null;
    this.written = new Set(); // media ids already in the store
    this.writing = Promise.resolve();
    this.key = null; // this session's record now
  }

  // The song changed: keep it within `every` ms (one timer, however many changes come).
  changed() {
    if (this.timer != null || !this.song.dirty) return;
    this.timer = this.setTimer(() => {
      this.timer = null;
      this.idle(() => this.flush());
    }, this.every);
  }

  // Keeps the song now (page hidden or closing, or the timer). Resolves when it is stored.
  flush() {
    if (this.timer != null) { this.clearTimer(this.timer); this.timer = null; }
    this.writing = this.writing.then(() => this.write()).catch((e) => console.warn('autosave:', e));
    return this.writing;
  }

  async write() {
    if (!this.song.dirty || !this.song.roomId) return;
    const s = this.song.autosaveState();
    // Files first, each once: a record never names a file the store lacks.
    for (const id of s.media) {
      if (this.written.has(id)) continue;
      const f = this.song.files[id];
      if (f) await this.store.putFile(id, f);
      this.written.add(id);
    }
    const key = `${this.session}:${this.song.roomId}`;
    await this.store.putRecord({ ...s, key, session: this.session, roomId: this.song.roomId, savedAt: this.now() });
    this.key = key;
    await this.prune();
  }

  // The song was saved to its file (or deliberately left): its kept copy goes.
  async saved() {
    if (this.timer != null) { this.clearTimer(this.timer); this.timer = null; }
    await this.writing;
    const key = this.song.roomId ? `${this.session}:${this.song.roomId}` : this.key;
    if (key) await this.store.deleteRecord(key);
    this.key = null;
    await this.sweep();
  }

  // What other pages left behind (crashed, or closed with unsaved changes), newest first.
  async pending() {
    const live = await this.live();
    const all = await this.store.records();
    return all.filter((r) => r.session !== this.session && !live?.has(r.session)).sort((a, b) => b.savedAt - a.savedAt);
  }

  // A record's song as { room, items, links, comments, files } for Song.open (via bundle.pack).
  async load(record) {
    const files = {};
    for (const id of record.media || []) {
      const f = await this.store.file(id);
      if (f) files[id] = f;
    }
    return { room: record.room, items: record.items, links: record.links || [], comments: record.comments || [], files };
  }

  async discard(record) {
    await this.store.deleteRecord(record.key);
    await this.sweep();
  }

  // Only the newest KEEP records stay.
  async prune() {
    const all = (await this.store.records()).sort((a, b) => b.savedAt - a.savedAt);
    if (all.length <= KEEP) return;
    for (const r of all.slice(KEEP)) await this.store.deleteRecord(r.key);
    await this.sweep();
  }

  // Files no record names any more go.
  async sweep() {
    const used = new Set((await this.store.records()).flatMap((r) => r.media || []));
    for (const id of await this.store.fileKeys()) {
      if (used.has(id)) continue;
      await this.store.deleteFile(id);
      this.written.delete(id);
    }
  }
}

// "Today 14:32", "Yesterday 09:05", or "Dec 3, 18:40".
export function when(t, now = Date.now()) {
  const d = new Date(t), today = new Date(now);
  const hm = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((day(today) - day(d)) / 86_400_000);
  if (days === 0) return `today at ${hm}`;
  if (days === 1) return `yesterday at ${hm}`;
  return `${d.toLocaleDateString([], { month: 'short', day: 'numeric' })} at ${hm}`;
}
