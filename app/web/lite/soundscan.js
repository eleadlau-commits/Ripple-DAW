// The browser's sound analysis, on the page's side: a queue of sounds to analyse (similar.js
// analyse()) in the ML worker (ml-worker.js message 'features'), one at a time and the wanted
// one first, and the records, kept in the library (library.js store 'features') for what stays
// where it is (samples, packs, your clips) and in memory for what belongs to this song.
// Without a worker (it failed to start) the page analyses them itself, between frames.

import { FEATURE_VERSION, MAX_SECONDS, analyse } from './similar.js';

// Audio file bytes as { left, right, rate } (the page's decoder: any format it plays).
export async function decodeBytes(bytes) {
  const Ctx = globalThis.OfflineAudioContext || globalThis.webkitOfflineAudioContext;
  if (!Ctx) throw new Error('No audio decoder here');
  const ctx = new Ctx(1, 1, 48000);
  const copy = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
  return fromBuffer(await ctx.decodeAudioData(copy));
}

// An AudioBuffer (or a part of it, in seconds) as { left, right, rate }, at most MAX_SECONDS.
export function fromBuffer(buf, from = 0, len = Infinity) {
  const rate = buf.sampleRate;
  const a = Math.max(0, Math.floor(from * rate));
  const b = Math.min(buf.length, a + Math.ceil(Math.min(len, MAX_SECONDS) * rate));
  const left = buf.getChannelData(0).slice(a, b);
  const right = buf.numberOfChannels > 1 ? buf.getChannelData(1).slice(a, b) : null;
  return { left, right, rate };
}

// onUpdate(): records were added (now and then, not after each). onProgress({ done, total }):
// after each sound of a batch (the sounds queued since the queue was last empty), and once with
// done === total when the batch is through.
export function createScanner({ lib, workerUrl = new URL('./ml-worker.js', import.meta.url), onUpdate = () => {}, onProgress = () => {} }) {
  const recs = new Map(); // key → record
  const queue = []; // [{ key, read, persist }]
  const queued = new Set(); // their keys
  const waits = new Map(); // key → [resolve]
  const failed = new Set();
  let worker = null, noWorker = false, running = false;
  const batch = { done: 0, total: 0 };
  let seq = 0;
  const pending = new Map(); // worker message id → { resolve, reject }

  const ready = (async () => {
    for (const r of await lib.all('features').catch(() => [])) if (r?.v === FEATURE_VERSION && Array.isArray(r.f)) recs.set(r.key, r);
  })();

  function startWorker() {
    if (worker || noWorker) return worker;
    try {
      worker = new Worker(workerUrl, { type: 'module' });
      worker.onmessage = (e) => {
        const p = pending.get(e.data?.id);
        if (!p) return;
        pending.delete(e.data.id);
        if (e.data.type === 'features') p.resolve(e.data.rec); else p.reject(new Error(e.data.message));
      };
      worker.onerror = () => { noWorker = true; worker = null; for (const p of pending.values()) p.reject(new Error('worker')); pending.clear(); };
    } catch { noWorker = true; worker = null; }
    return worker;
  }

  // `audio`: { left, right, rate }, or { factory } (a kit.js sound, made in the worker).
  function inWorker(audio) {
    const here = async () => {
      if (!audio.factory) return analyse(audio.left, audio.right, audio.rate);
      const { SOUNDS, beat } = await import('./kit.js');
      return analyse(audio.factory === 'beat' ? beat() : SOUNDS[audio.factory](), null, 48000);
    };
    const w = startWorker();
    if (!w) return Promise.resolve().then(here);
    const id = ++seq;
    return new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject });
      if (audio.factory) { w.postMessage({ type: 'features', id, factory: audio.factory }); return; }
      const transfer = [audio.left.buffer, ...(audio.right ? [audio.right.buffer] : [])];
      w.postMessage({ type: 'features', id, left: audio.left, right: audio.right, rate: audio.rate }, transfer);
    }).catch(here);
  }

  async function pump() {
    if (running) return;
    running = true;
    await ready;
    let changed = 0, last = performance.now();
    while (queue.length) {
      const job = queue.shift();
      queued.delete(job.key);
      batch.done++;
      if (recs.has(job.key) || failed.has(job.key)) { settle(job.key); continue; }
      try {
        const audio = await job.read();
        const rec = { key: job.key, ...(await inWorker(audio)) };
        recs.set(job.key, rec);
        if (job.persist) lib.put('features', rec).catch(() => {});
        changed++;
      } catch {
        failed.add(job.key);
      }
      settle(job.key);
      onProgress({ ...batch });
      // Tell the browser now and then (not after each of a thousand).
      if (changed && (performance.now() - last > 400 || !queue.length || waits.size)) { onUpdate(); changed = 0; last = performance.now(); }
      await new Promise((r) => setTimeout(r, 0));
    }
    if (changed) onUpdate();
    running = false;
    if (batch.total) onProgress({ done: batch.total, total: batch.total });
    batch.done = batch.total = 0;
  }

  function settle(key) {
    const list = waits.get(key);
    if (!list) return;
    waits.delete(key);
    for (const r of list) r(recs.get(key) || null);
  }

  return {
    ready,
    get: (key) => recs.get(key) || null,
    has: (key) => recs.has(key),
    get size() { return recs.size; },
    get backlog() { return queue.length; },
    // The batch under way: { done, total } (both 0 when the queue is empty).
    get progress() { return { ...batch }; },
    // Asks for `key`'s record, read by read() (→ { left, right, rate }) if it isn't known.
    // `first` puts it at the front. Resolves with the record (null if it can't be read).
    want(key, read, { first = false, persist = true } = {}) {
      if (recs.has(key)) return Promise.resolve(recs.get(key));
      if (failed.has(key)) return Promise.resolve(null);
      if (queued.has(key)) {
        const at = first ? queue.findIndex((j) => j.key === key) : -1;
        if (at > 0) queue.unshift(...queue.splice(at, 1));
      } else {
        queued.add(key);
        batch.total++;
        if (first) queue.unshift({ key, read, persist }); else queue.push({ key, read, persist });
      }
      const p = new Promise((resolve) => { if (!waits.has(key)) waits.set(key, []); waits.get(key).push(resolve); });
      pump();
      return p;
    },
    // Queues `key` without waiting for it.
    add(key, read, persist = true) {
      if (recs.has(key) || failed.has(key) || queued.has(key)) return;
      queued.add(key);
      batch.total++;
      queue.push({ key, read, persist });
      pump();
    },
    stop() { worker?.terminate(); worker = null; },
  };
}
