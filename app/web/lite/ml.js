// The models behind Separate to Stems and Convert to MIDI, and where they come from. Nothing
// large is in the repository: Demucs (htdemucs as ONNX, tools/models/export_htdemucs.py) and
// ONNX Runtime Web are downloaded the first time they are needed, after asking once with their
// size, checked against the SHA-256 below and kept in the browser's (or WebView2's) cache
// storage, so they come from this computer from then on, offline too. Basic Pitch's model is
// small (230 kB) and ships with the app (models/basic-pitch.onnx).
//
// Where they are downloaded from: the app's own site (GitHub Pages, which the release workflow
// fills: .github/workflows/models.yml makes the Demucs model, ci.yml's pages job puts it and
// ONNX Runtime's two files under /models/). The page on that site reads them from its own
// origin; the desktop app and other hosts read them from the same address (Pages allows any
// origin). `localStorage['ripple:model-base']` points elsewhere (tests, a mirror).
//
// Works in the page and in the worker (no DOM).

export const ORT_VERSION = '1.31.1';

// Every file: its name under the base, size in bytes and SHA-256.
export const FILES = {
  ort: { name: 'ort.webgpu.bundle.min.mjs', size: 122491, sha256: 'c90275ffcd0e74e8929f527840ce9339399bfd45f11a74887e4b81a893907b70', what: `ONNX Runtime Web ${ORT_VERSION}` },
  ortWasm: { name: 'ort-wasm-simd-threaded.asyncify.wasm', size: 28747738, sha256: 'ca319e9539cd0f1e291cf56074760121eaf39650f5dbf84b6e52c07f4b2944ec', what: `ONNX Runtime Web ${ORT_VERSION}` },
  htdemucs: { name: 'htdemucs-v1.onnx', size: 174264731, sha256: 'c897e0cbb71a2bf5349bd928a74ed0ba8223fc367983dc0db9371cf9a6083b5e', what: 'Demucs v4 (htdemucs)' },
  basicPitch: { name: 'basic-pitch.onnx', size: 230444, sha256: '2c3c1d144bfa61ad236e92e169c13535c880469a12a047d4e73451f2c059a0ec', what: 'Basic Pitch', local: true },
};

// What each job needs.
export const NEEDS = {
  separate: ['ort', 'ortWasm', 'htdemucs'],
  harmony: ['ort', 'ortWasm', 'basicPitch'],
  melody: [],
  drums: [],
};

export const PAGES_BASE = 'https://eleadlau-commits.github.io/Ripple-DAW/models/';
const CACHE = 'ripple-models-v1';

// The base the downloaded files come from, given the page's location (and an override).
export function modelBase(href, override = null) {
  if (override) return new URL(override, href).href;
  const u = new URL(href);
  return u.hostname.endsWith('github.io') ? new URL('/Ripple-DAW/models/', u).href : PAGES_BASE;
}

// The URL of file `key`.
export function fileUrl(key, base) {
  const f = FILES[key];
  return f.local ? new URL(`./models/${f.name}`, import.meta.url).href : new URL(f.name, base).href;
}

// Bytes still to download for a job (files not cached yet), and what they are.
export async function missing(job, base) {
  const out = [];
  for (const key of NEEDS[job] || []) {
    if (FILES[key].local) continue;
    if (!(await cached(fileUrl(key, base)))) out.push(key);
  }
  return out;
}

async function cached(url) {
  try { return !!(await (await caches.open(CACHE)).match(url)); } catch { return false; }
}

export const megabytes = (n) => `${Math.max(1, Math.round(n / 1e6))} MB`;

export async function sha256(bytes) {
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  return [...d].map((b) => b.toString(16).padStart(2, '0')).join('');
}

// File `key`'s bytes (ArrayBuffer): from the cache, or downloaded, checked and cached.
// `progress(loaded, total)` while downloading.
export async function fetchFile(key, base, progress = () => {}) {
  const f = FILES[key];
  const url = fileUrl(key, base);
  let store = null;
  try { store = await caches.open(CACHE); } catch { /* no cache storage: download each time */ }
  const hit = await store?.match(url);
  if (hit) {
    const bytes = await hit.arrayBuffer();
    if (!f.sha256 || (await sha256(bytes)) === f.sha256) return bytes;
    await store.delete(url); // damaged: download it again
  }
  if (!f.local && !f.sha256) throw new Error(`${f.what} isn't published yet`);
  const res = await fetch(url, { cache: 'no-store' });
  if (!res.ok) throw new Error(`Couldn't download ${f.what} (${res.status})`);
  const total = Number(res.headers.get('content-length')) || f.size;
  let bytes;
  if (res.body?.getReader) {
    const reader = res.body.getReader();
    const parts = [];
    let loaded = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      parts.push(value);
      loaded += value.length;
      progress(loaded, total);
    }
    const all = new Uint8Array(loaded);
    let o = 0;
    for (const p of parts) { all.set(p, o); o += p.length; }
    bytes = all.buffer;
  } else {
    bytes = await res.arrayBuffer();
  }
  if (f.sha256 && (await sha256(bytes)) !== f.sha256) throw new Error(`${f.what} didn't download whole (its checksum is wrong); try again`);
  if (!f.local) await store?.put(url, new Response(bytes, { headers: { 'content-type': 'application/octet-stream' } }));
  return bytes;
}

// The people asked once per job (Separate to Stems, Convert Harmony) whether to download.
const OK_KEY = 'ripple:ml-ok';
export function agreed(job, storage = globalThis.localStorage) {
  try { return JSON.parse(storage?.getItem(OK_KEY) || '[]').includes(job); } catch { return false; }
}
export function agree(job, storage = globalThis.localStorage) {
  try { const list = JSON.parse(storage?.getItem(OK_KEY) || '[]'); if (!list.includes(job)) storage?.setItem(OK_KEY, JSON.stringify([...list, job])); } catch { /* private mode */ }
}
