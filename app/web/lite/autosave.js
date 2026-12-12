// Autosave and crash recovery. While the song has unsaved changes it is kept in IndexedDB
// (the browser's and the desktop app's own storage, never the song's file): about 30 s after a
// change, and at once when the page is hidden or closed. A save to the file (Ctrl+S) clears it.
// Opening Workspace again after a crash, or after leaving with unsaved changes, brings the
// newest kept song back by itself with a "Recovered" note when the page opens empty
// (recoveryPlan), and offers it ("Recover unsaved changes") when another song is opening;
// nothing is ever replaced without asking.
//
// Cheap on purpose: the song's text is small (its rooms and items, a few hundred kB at most)
// and is written when the page is idle; audio files are written once each, one per idle turn,
// and never again (a media id always names the same audio).
//
// Records: { key: `${session}:${roomId}`, session, roomId, title, savedAt, room, items, links,
// comments, media: [ids] }; files: media id → { mime, data } (base64, as the song keeps them).
// A session is one open page; it holds a Web Lock while open, so another page never offers
// (or deletes) a live page's record.
//
// Project versions (Save Version, as a versioned project folder keeps "Song 1", "Song 2"...):
// named snapshots of the song, kept in the same store until deleted. A version holds what a
// record holds (the song's text and its media ids) under its own id; its files share the
// files store, so a version costs its text and only the audio added since. Versions:
// { id, roomId, name, savedAt, title, room, items, links, comments, media }.
//
// In the desktop app versions are files in the song's own folder instead (Versions/, as the
// house rule has it: one folder per project, so copying the folder takes its versions along):
// each version is `<when> <name>.version.json` (the same fields, with mimes: { media id →
// mime }, its id `file:<file name>`), and each recording it plays `<media id>.media`, written
// once and shared by the versions that play it. Versions kept in IndexedDB before move there.

import { fromBase64, toBase64 } from '../../../core/bundle.js';

export const EVERY = 30_000; // ms after a change
const KEEP = 8; // records kept at most (the newest)
export const MAX_VERSIONS = 100; // versions kept per song at most (the oldest go first)

// The store, in IndexedDB. Each method returns a promise.
export function idbStore(name = 'ripple-autosave') {
  let db = null;
  const open = () => db || (db = new Promise((resolve, reject) => {
    const req = indexedDB.open(name, 2);
    req.onupgradeneeded = (e) => {
      // 1: records and files; 2: project versions.
      if (e.oldVersion < 1) {
        req.result.createObjectStore('records', { keyPath: 'key' });
        req.result.createObjectStore('files');
      }
      if (e.oldVersion < 2) req.result.createObjectStore('versions', { keyPath: 'id' });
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
    versions: () => run('versions', 'readonly', (s) => s.getAll()),
    putVersion: (v) => run('versions', 'readwrite', (s) => s.put(v)),
    deleteVersion: (id) => run('versions', 'readwrite', (s) => s.delete(id)),
  };
}

// The same, in memory (tests, and where IndexedDB is missing).
export function memoryStore() {
  const records = new Map(), files = new Map(), versions = new Map();
  const copy = (x) => (x == null ? x : structuredClone(x));
  return {
    versions: async () => [...versions.values()].map(copy),
    putVersion: async (v) => { versions.set(v.id, copy(v)); },
    deleteVersion: async (id) => { versions.delete(id); },
    records: async () => [...records.values()].map(copy),
    putRecord: async (r) => { records.set(r.key, copy(r)); },
    deleteRecord: async (key) => { records.delete(key); },
    fileKeys: async () => [...files.keys()],
    file: async (id) => copy(files.get(id)),
    putFile: async (id, f) => { files.set(id, copy(f)); },
    deleteFile: async (id) => { files.delete(id); },
  };
}

// The song's own folder in the desktop app (`folder` of it, Versions by default), through the
// app's /project requests: { list() → names, read(name) → bytes | null, write(name, bytes),
// remove(name) }. Each returns a promise.
export function projectFolder(title, folder = 'Versions') {
  const q = (name) => `/project?song=${encodeURIComponent(title || 'Untitled')}&folder=${folder}${name == null ? '' : `&name=${encodeURIComponent(name)}`}`;
  const ok = async (r) => { if (!r.ok) throw new Error(await r.text()); return r; };
  return {
    list: async () => (await ok(await fetch(q()))).json(),
    read: async (name) => { const r = await fetch(q(name)); return r.ok ? new Uint8Array(await r.arrayBuffer()) : null; },
    write: async (name, bytes) => { await ok(await fetch(q(name), { method: 'PUT', body: bytes })); },
    remove: async (name) => { await fetch(q(name), { method: 'DELETE' }); },
  };
}

// A folder in memory (tests): `files` name → bytes.
export function memoryFolder(files = new Map()) {
  return {
    files,
    list: async () => [...files.keys()].sort(),
    read: async (name) => (files.has(name) ? files.get(name).slice() : null),
    write: async (name, bytes) => { files.set(name, new Uint8Array(bytes)); },
    remove: async (name) => { files.delete(name); },
  };
}

const VERSION_EXT = '.version.json';
const MEDIA_EXT = '.media';
const mediaFile = (id) => `${String(id).replace(/[^A-Za-z0-9._-]+/g, '_')}${MEDIA_EXT}`;
const pad = (n) => String(n).padStart(2, '0');
// "2026-12-11 14-32-05 Before the chorus.version.json" (sorts by when; safe on Windows).
function versionFile(v) {
  const d = new Date(v.savedAt);
  const when = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}-${pad(d.getMinutes())}-${pad(d.getSeconds())}`;
  const name = v.name.replace(/[<>:"/\\|?*\u0000-\u001f]+/g, ' ').replace(/\s+/g, ' ').trim().replace(/\.+$/, '').slice(0, 60);
  return `${when} ${name || 'Version'} ${Math.random().toString(36).slice(2, 6)}${VERSION_EXT}`;
}
const utf8 = (text) => new TextEncoder().encode(text);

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
// live(): the open sessions (liveSessions), folder(): the song's Versions folder now
// (projectFolder, in the desktop app) or null (versions stay in the store) }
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
    this.folder = opts.folder || (() => null);
    this.parsed = new Map(); // a version file's name → its version, read once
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

  // ---- Project versions ----

  // Keeps the song as it is now as a version named `name` (a default name when empty):
  // resolves with the version (without its text). Files first, each once, as a record's. In
  // the desktop app it goes into the song's Versions folder (the store if that fails).
  async saveVersion(name = '') {
    if (!this.song.roomId) return null;
    await this.writing;
    const s = this.song.autosaveState();
    const mine = await this.versions();
    const n = mine.length + 1;
    const v = {
      ...s, id: `${this.song.roomId}:${this.now()}:${Math.random().toString(36).slice(2, 8)}`,
      roomId: this.song.roomId, name: String(name || '').trim().slice(0, 80) || `Version ${n}`, savedAt: this.now(),
    };
    const folder = this.folder();
    if (folder) {
      try {
        const info = await this.writeToFolder(folder, v, this.song.files);
        await this.pruneVersions(mine, info);
        return info;
      } catch (e) {
        console.warn('versions: the song folder could not be written, kept in the app instead:', e);
      }
    }
    for (const id of s.media) {
      if (this.written.has(id)) continue;
      const f = this.song.files[id];
      if (f) await this.store.putFile(id, f);
      this.written.add(id);
    }
    await this.store.putVersion(v);
    await this.pruneVersions(mine, versionInfo(v));
    return versionInfo(v);
  }

  // The oldest versions go past MAX_VERSIONS (`mine`: those there were before `added`).
  async pruneVersions(mine, added) {
    const all = [...mine, added].sort((a, b) => b.savedAt - a.savedAt);
    for (const old of all.slice(MAX_VERSIONS)) await this.deleteVersion(old.id);
  }

  // Writes version `v` into `folder`: each recording it plays not there yet, then its text.
  // `files`: media id → { mime, data }. Resolves with its versionInfo.
  async writeToFolder(folder, v, files) {
    const there = new Set(await folder.list());
    const mimes = {};
    for (const id of v.media || []) {
      const f = files[id];
      if (!f) continue;
      mimes[id] = f.mime;
      if (!there.has(mediaFile(id))) await folder.write(mediaFile(id), fromBase64(f.data));
    }
    const name = versionFile(v);
    // As text now: the song's room and items are the live ones, which change on.
    const text = JSON.stringify({ ...v, id: `file:${name}`, mimes });
    const kept = JSON.parse(text);
    await folder.write(name, utf8(text));
    this.parsed.set(name, kept);
    return versionInfo(kept);
  }

  // The versions in `folder` (each file read once), all songs'.
  async folderVersions(folder) {
    const names = (await folder.list()).filter((n) => n.endsWith(VERSION_EXT));
    const out = [];
    for (const name of names) {
      if (!this.parsed.has(name)) {
        try {
          const bytes = await folder.read(name);
          const v = bytes && JSON.parse(new TextDecoder().decode(bytes));
          if (v && typeof v === 'object') this.parsed.set(name, { ...v, id: `file:${name}` });
        } catch { /* not a version: left alone */ }
      }
      if (this.parsed.has(name)) out.push(this.parsed.get(name));
    }
    return out;
  }

  // Versions this song kept in the store before it had a folder move into it (once a page).
  async moveToFolder(folder, roomId) {
    this.moved ||= new Set();
    if (this.moved.has(roomId) || !this.store.versions) return;
    this.moved.add(roomId);
    const old = (await this.store.versions()).filter((v) => v.roomId === roomId);
    if (!old.length) return;
    for (const v of old) {
      const files = {};
      for (const id of v.media || []) { const f = await this.store.file(id); if (f) files[id] = f; }
      await this.writeToFolder(folder, v, files);
      await this.store.deleteVersion(v.id);
    }
    await this.sweep();
  }

  // The open song's versions, newest first: { id, name, savedAt, title } each.
  async versions(roomId = this.song.roomId) {
    const folder = this.folder();
    let fromFolder = [];
    if (folder) {
      try {
        await this.moveToFolder(folder, roomId);
        fromFolder = await this.folderVersions(folder);
      } catch (e) {
        console.warn('versions: the song folder could not be read:', e);
      }
    }
    const kept = this.store.versions ? await this.store.versions() : [];
    return [...fromFolder, ...kept].filter((v) => v.roomId === roomId).sort((a, b) => b.savedAt - a.savedAt).map(versionInfo);
  }

  // A version's song as { room, items, links, comments, files }, as load() gives a record's.
  async loadVersion(id) {
    if (String(id).startsWith('file:')) {
      const folder = this.folder();
      const v = folder && (await this.folderVersions(folder)).find((x) => x.id === id);
      if (!v) return null;
      const files = {};
      for (const m of v.media || []) {
        const bytes = await folder.read(mediaFile(m));
        if (bytes) files[m] = { mime: v.mimes?.[m] || 'audio/wav', data: toBase64(bytes) };
      }
      return { room: v.room, items: v.items, links: v.links || [], comments: v.comments || [], files, name: v.name, savedAt: v.savedAt };
    }
    const v = (await this.store.versions()).find((x) => x.id === id);
    return v ? { ...(await this.load(v)), name: v.name, savedAt: v.savedAt } : null;
  }

  async deleteVersion(id) {
    if (String(id).startsWith('file:')) {
      const folder = this.folder();
      if (!folder) return;
      const name = String(id).slice(5);
      await folder.remove(name);
      this.parsed.delete(name);
      // Recordings no version in the folder plays any more go too.
      const used = new Set((await this.folderVersions(folder)).flatMap((v) => v.media || []).map(mediaFile));
      for (const n of await folder.list()) if (n.endsWith(MEDIA_EXT) && !used.has(n)) await folder.remove(n);
      return;
    }
    await this.store.deleteVersion(id);
    await this.sweep();
  }

  // Files no record or version names any more go.
  async sweep() {
    const versions = this.store.versions ? await this.store.versions() : [];
    const used = new Set([...(await this.store.records()), ...versions].flatMap((r) => r.media || []));
    for (const id of await this.store.fileKeys()) {
      if (used.has(id)) continue;
      await this.store.deleteFile(id);
      this.written.delete(id);
    }
  }
}

// Crash recovery at start (M24 W6): what to do with what a crashed or killed page (or app)
// left, the newest record first. `opening`: the page was opened with a song of its own (?demo,
// Flowstate's hand-off); `untouched`: the song open now is a new, unchanged one.
//   'restore' it at once, with a "Recovered" note (nothing is replaced: the page holds only an
//             empty new song);
//   'offer'   it ("Recover unsaved changes?"), as another song is open or opening;
//   'none'    there is nothing to recover.
export function recoveryPlan({ pending = [], opening = false, untouched = true } = {}) {
  if (!pending.length) return 'none';
  return !opening && untouched ? 'restore' : 'offer';
}

// What a version list shows of a version.
const versionInfo = (v) => ({ id: v.id, name: v.name, savedAt: v.savedAt, title: v.title });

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
