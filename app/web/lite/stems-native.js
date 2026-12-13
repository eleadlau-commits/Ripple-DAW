// Separate to Stems in the desktop app: the same Demucs, run by the app itself
// (engine/crates/ripple-plugin-stems: ONNX Runtime on every core but one) instead of ONNX
// Runtime Web in a worker. The app downloads the model the first time (and checks it), shares
// it with the Ripple Stems plug-in, and runs the same pipeline as demucs.js, so the stems are
// the same as the browser's. The page:
//   GET /stems/model           { present, size, name }: is the model here yet?
//   POST /stems?quality=&from=&to=  the recording as POST /sample's body; answers { job }.
//                               from/to (frames, optional): only that part of the stems comes
//                               back (the rest is context, demucs.js contextRange)
//   GET /stems?job=             { phase: 'download' | 'load' | 'run' | 'done' | 'error' | 'cancelled', share, error? }
//   GET /stems/result?job=      [frames: u32][4: u32] then drums, bass, other, vocals: left, right (f32 each)
//   DELETE /stems?job=          cancels it
import { packSample } from './native.js';
import { SOURCES } from './demucs.js';

// The files the desktop still needs for a separation: the model, unless the app has it.
export async function nativeMissing(get = fetch) {
  try {
    const m = await (await get('/stems/model')).json();
    return m.present ? [] : ['htdemucs'];
  } catch {
    return ['htdemucs'];
  }
}

// The packed stems as { drums: { left, right }, bass, other, vocals }.
export function unpackStems(buf) {
  const v = new DataView(buf);
  const n = v.getUint32(0, true), count = v.getUint32(4, true);
  if (buf.byteLength !== 8 + 8 * n * count || count !== SOURCES.length) throw new Error("the app's stems didn't come back whole");
  const out = {};
  SOURCES.forEach((name, s) => {
    const at = 8 + 8 * n * s;
    out[name] = { left: new Float32Array(buf.slice(at, at + 4 * n)), right: new Float32Array(buf.slice(at + 4 * n, at + 8 * n)) };
  });
  return out;
}

// Separates a recording in the app: { promise, cancel }. `progress({ phase, share })` as the
// worker reports it; the promise resolves with the stems, or null when cancelled.
// With `keep` [a, b) only those frames of the stems come back.
export function separateNative({ left, right, quality = 'fast', keep = null }, progress = () => {}, { get = fetch, every = 150 } = {}) {
  let job = null, stopped = false;
  const cancel = () => {
    stopped = true;
    if (job != null) get(`/stems?job=${job}`, { method: 'DELETE' }).catch(() => {});
  };
  const promise = (async () => {
    const part = keep ? `&from=${keep[0]}&to=${keep[1]}` : '';
    const r = await get(`/stems?quality=${encodeURIComponent(quality)}${part}`, { method: 'POST', body: packSample(left, right || left) });
    if (!r.ok) throw new Error(`the app couldn't start the separation (${r.status})`);
    job = (await r.json()).job;
    if (stopped) { cancel(); return null; }
    for (;;) {
      await new Promise((ok) => setTimeout(ok, every));
      if (stopped) return null;
      const s = await (await get(`/stems?job=${job}`)).json();
      if (s.phase === 'error') throw new Error(s.error || 'the separation failed');
      if (s.phase === 'cancelled') return null;
      if (s.phase === 'done') break;
      progress({ phase: s.phase, share: s.share || 0 });
    }
    const res = await get(`/stems/result?job=${job}`);
    if (!res.ok) throw new Error("the app's stems are gone");
    const out = unpackStems(await res.arrayBuffer());
    if (keep && out.vocals.left.length !== keep[1] - keep[0]) throw new Error("the app's stems aren't the part asked for");
    return out;
  })();
  return { promise, cancel };
}
