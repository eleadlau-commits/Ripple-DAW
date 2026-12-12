// The person's own library, kept by this browser (IndexedDB, in the desktop app too: WebView2
// keeps it per user): presets, clips saved from songs, and the folders added to Places in the
// browser (File System Access handles), the browser's collections and tags (tags.js), the
// folders of the User Library, imported Packs (pack.js), and each sound's features for Show
// Similar and the tag filters (similar.js: { key, v, f, seconds, ... }). Records are { key, ... }; nothing
// here belongs to a song.

const DB = 'ripple-library';
const STORES = ['presets', 'clips', 'places', 'tags', 'folders', 'packs', 'features'];
const VERSION = 3; // 2: tags, folders, packs; 3: features

const req = (r) => new Promise((resolve, reject) => { r.onsuccess = () => resolve(r.result); r.onerror = () => reject(r.error); });

export function idbLibrary(name = DB) {
  let db = null;
  const open = () => {
    if (!db) {
      db = new Promise((resolve, reject) => {
        const r = indexedDB.open(name, VERSION);
        r.onupgradeneeded = () => { for (const s of STORES) if (!r.result.objectStoreNames.contains(s)) r.result.createObjectStore(s, { keyPath: 'key' }); };
        r.onsuccess = () => resolve(r.result);
        r.onerror = () => reject(r.error);
      });
    }
    return db;
  };
  const tx = async (store, mode) => (await open()).transaction(store, mode).objectStore(store);
  return {
    async all(store) { return req((await tx(store, 'readonly')).getAll()); },
    async put(store, rec) { await req((await tx(store, 'readwrite')).put(rec)); return rec; },
    async remove(store, key) { await req((await tx(store, 'readwrite')).delete(key)); },
  };
}

// The same, in memory (no IndexedDB: Node, or a browser that refuses it).
export function memoryLibrary() {
  const data = Object.fromEntries(STORES.map((s) => [s, new Map()]));
  return {
    async all(store) { return [...data[store].values()]; },
    async put(store, rec) { data[store].set(rec.key, rec); return rec; },
    async remove(store, key) { data[store].delete(key); },
  };
}

export const library = () => {
  try { if (typeof indexedDB !== 'undefined') return idbLibrary(); } catch { /* falls through */ }
  return memoryLibrary();
};
