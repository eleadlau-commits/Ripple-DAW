// Warping: time-stretch (same pitch) and tempo detection through ripple_wasm, off the page's
// thread. The plain functions take a wasm instance so Node can test them; createWarper runs
// them in warp-worker.js.

export function stretchWith(w, left, right, factor) {
  const n = left.length;
  const ptr = w.rl_warp_in(n); // may grow the memory: take the buffer after
  const input = new Float32Array(w.memory.buffer, ptr, n * 2);
  input.set(left, 0);
  input.set(right, n);
  const frames = w.rl_stretch(factor);
  const out = (ch) => { const p = w.rl_warp_out(ch); return new Float32Array(w.memory.buffer, p, frames).slice(); };
  return { left: out(0), right: out(1) };
}

export function detectWith(w, left, right) {
  const n = left.length;
  const ptr = w.rl_warp_in(n); // may grow the memory: take the buffer after
  const input = new Float32Array(w.memory.buffer, ptr, n * 2);
  input.set(left, 0);
  input.set(right, n);
  const bpm = w.rl_detect_tempo();
  return bpm > 0 ? bpm : null;
}

// One worker; requests queue in it. stretch() and detect() copy the audio they are given.
export function createWarper(wasm) {
  let worker = null;
  let ref = 0;
  const waiting = new Map();
  const ask = (msg, left, right) => {
    if (!worker) {
      worker = new Worker(new URL('./warp-worker.js', import.meta.url), { type: 'module' });
      worker.onmessage = (e) => {
        const done = waiting.get(e.data.ref);
        waiting.delete(e.data.ref);
        if (e.data.error) done?.reject(new Error(e.data.error));
        else done?.resolve(e.data);
      };
      worker.postMessage({ type: 'init', wasm });
    }
    const l = left.slice();
    const r = right.slice();
    return new Promise((resolve, reject) => {
      waiting.set(++ref, { resolve, reject });
      worker.postMessage({ ...msg, ref, left: l, right: r }, [l.buffer, r.buffer]);
    });
  };
  return {
    stretch: (left, right, factor) => ask({ type: 'stretch', factor }, left, right).then((d) => ({ left: d.left, right: d.right })),
    detect: (left, right) => ask({ type: 'detect' }, left, right).then((d) => d.bpm),
  };
}
