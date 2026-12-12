// The engine's worker threads in the browser (M23). When the page is cross-origin isolated
// (SharedArrayBuffer), the engine runs from ripple_wasm_threads.wasm on shared memory, with Web
// Workers (engine-thread.js) as its worker pool: tracks that don't hear each other render side
// by side, and the ones nothing live reaches several blocks ahead, as on the desktop. Otherwise,
// or if anything here fails, it stays on the AudioWorklet's one thread (ripple_wasm.wasm), as
// before. The mix is bit for bit the same either way, within each build.
//
// GitHub Pages can't send the isolation headers: a small service worker (coi-sw.js) adds them,
// and the page is reloaded once so it takes hold. Not for a page Flowstate opened (it needs its
// opener), the desktop app (its engine is native), or ?nothreads; on localhost only with ?threads.
import { threadsMemory } from './wasi-threads.js';

// The most workers asked for, and how many blocks the tracks go ahead (128-frame blocks: about
// 10.7 ms, as the desktop's ripple_engine::ahead::default_depth).
export const MAX_WORKERS = 7;
export const DEPTH = 4;

const params = () => new URLSearchParams(globalThis.location?.search || '');

// Whether the page can share memory with workers (and isn't told not to).
export function canThread(g = globalThis) {
  return g.crossOriginIsolated === true && typeof g.SharedArrayBuffer === 'function' && typeof g.Worker === 'function' && !params().has('nothreads');
}

// Workers for a computer of `cores` (one left for the page, one is the audio thread).
export function workersFor(cores) {
  return Math.max(1, Math.min(MAX_WORKERS, (cores || 2) - 2));
}

// What the worklet needs to run the threads build: { module, memory, workers, depth }, or null
// (one thread).
export async function threadsOption(base = '') {
  if (!canThread()) return null;
  try {
    const r = await fetch(`${base}ripple_wasm_threads.wasm`);
    if (!r.ok) return null;
    const module = await WebAssembly.compile(await r.arrayBuffer());
    return { module, memory: threadsMemory(), workers: workersFor(navigator.hardwareConcurrency), depth: DEPTH };
  } catch (e) {
    console.warn('Ripple: one engine thread:', e);
    return null;
  }
}

// Answers the worklet's 'spawn' messages for `option` by starting a worker; true if `m` was one.
export function spawner(base, option) {
  const started = [];
  const answer = (m) => {
    if (m?.type !== 'spawn' || !option) return false;
    const w = new Worker(new URL(`${base}engine-thread.js`, globalThis.location.href), { type: 'module' });
    w.onerror = (e) => console.error('Ripple engine thread:', e.message);
    w.postMessage({ module: option.module, memory: option.memory, tid: m.tid, arg: m.arg });
    started.push(w);
    return true;
  };
  answer.workers = started;
  return answer;
}

// Registers coi-sw.js where the page should be isolated and isn't yet, and reloads once when it
// takes hold. What it did: 'isolated', 'skip', 'tried' or 'registering'.
export function isolate(g = globalThis) {
  if (g.crossOriginIsolated) return 'isolated';
  const nav = g.navigator?.serviceWorker;
  const q = params();
  if (!nav || !g.isSecureContext || q.has('from') || q.has('nothreads') || g.chrome?.webview) return 'skip';
  if (/^(localhost|127\.0\.0\.1|\[::1\])$/.test(g.location.hostname) && !q.has('threads')) return 'skip';
  // Once per tab: where it can't take hold, the page isn't reloaded again and again.
  if (g.sessionStorage?.getItem('ripple-coi')) return 'tried';
  g.sessionStorage?.setItem('ripple-coi', '1');
  const url = new URL('../coi-sw.js', import.meta.url);
  nav.register(url, { scope: new URL('./', url).pathname }).then((reg) => {
    const reload = () => { if (!g.crossOriginIsolated) g.location.reload(); };
    if (nav.controller) reload();
    else nav.addEventListener('controllerchange', reload, { once: true });
    return reg;
  }).catch((e) => console.warn('Ripple: no cross-origin isolation:', e));
  return 'registering';
}

if (typeof window !== 'undefined') isolate();
