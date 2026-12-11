// Warping: time-stretch, warp-map renders and transient and tempo detection through ripple_wasm,
// off the page's thread. The plain functions take a wasm instance so Node can test them;
// createWarper runs them in warp-worker.js.

const MODES = { beats: 0, tones: 1, complex: 2, repitch: 3 };

function stage(w, left, right) {
  const n = left.length;
  const ptr = w.rl_warp_in(n); // may grow the memory: take the buffer after
  const input = new Float32Array(w.memory.buffer, ptr, n * 2);
  input.set(left, 0);
  input.set(right, n);
}

const out = (w, frames) => {
  const ch = (c) => { const p = w.rl_warp_out(c); return new Float32Array(w.memory.buffer, p, frames).slice(); };
  return { left: ch(0), right: ch(1) };
};

export function stretchWith(w, left, right, factor) {
  stage(w, left, right);
  return out(w, w.rl_stretch(factor));
}

export function detectWith(w, left, right) {
  stage(w, left, right);
  const bpm = w.rl_detect_tempo();
  return bpm > 0 ? bpm : null;
}

// Frames from..to of a warped clip's audio: `points` [[out, src], ...] in frames (the clip's
// time map), `marks` the hits (frames), `mode` 'beats' | 'tones' | 'complex' | 'repitch',
// `envelope` 0..1 (Beats). `staged`: the recording is already in the module.
export function renderWith(w, left, right, { points, marks = [], mode = 'tones', from, to, envelope = 1 }, staged = false) {
  if (!staged) stage(w, left, right);
  const pp = w.rl_warp_points_ptr(points.length);
  new Float64Array(w.memory.buffer, pp, points.length * 2).set(points.flat());
  const mp = w.rl_warp_marks_ptr(marks.length);
  new Float64Array(w.memory.buffer, mp, marks.length).set(marks);
  return out(w, w.rl_warp_render(MODES[mode] ?? 1, from, to, envelope));
}

// The hits in a recording, frames (a Uint32Array).
export function transientsWith(w, left, right) {
  stage(w, left, right);
  const n = w.rl_transients();
  return new Uint32Array(w.memory.buffer, w.rl_transients_ptr(), n).slice();
}

// One worker; requests queue in it. Recordings for render() and transients() are handed over
// once per id and kept there.
export function createWarper(wasm) {
  let worker = null;
  let ref = 0;
  const waiting = new Map();
  const given = new Set();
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
    const transfer = [];
    const m = { ...msg, ref: ++ref };
    if (left) {
      m.left = left.slice();
      m.right = right.slice();
      transfer.push(m.left.buffer, m.right.buffer);
    }
    return new Promise((resolve, reject) => {
      waiting.set(m.ref, { resolve, reject });
      worker.postMessage(m, transfer);
    });
  };
  // The recording goes along only the first time.
  const keep = (id, left, right) => {
    if (given.has(id)) return [null, null];
    given.add(id);
    return [left, right];
  };
  return {
    stretch: (left, right, factor) => ask({ type: 'stretch', factor }, left, right).then((d) => ({ left: d.left, right: d.right })),
    detect: (left, right) => ask({ type: 'detect' }, left, right).then((d) => d.bpm),
    render: (id, left, right, opts) => ask({ type: 'render', id, opts }, ...keep(id, left, right)).then((d) => ({ left: d.left, right: d.right })),
    transients: (id, left, right) => ask({ type: 'transients', id }, ...keep(id, left, right)).then((d) => d.marks),
  };
}

// The source frame a time map ([[out, src], ...]) plays at output frame o (on past its ends).
export function srcAt(pts, o) {
  if (pts.length < 2) return o;
  // The last stretch starting at or before o (the first and last run on past the ends), by
  // binary search: a map under a tempo ramp has a point every eighth of a beat.
  let i = 0, hi = pts.length - 2;
  while (i < hi) { const m = (i + hi + 1) >> 1; if (pts[m][0] <= o) i = m; else hi = m - 1; }
  const [a, b] = [pts[i], pts[i + 1]];
  return a[1] + ((o - a[0]) * (b[1] - a[1])) / (b[0] - a[0]);
}

// The output frames a clip's render must be made again for when its time map goes from `a`
// to `b`: { from, to } (equal: nothing changed), padded by `pad` frames so the new part can be
// laid in with crossfades where nothing changed; null when the whole needs making (the length
// changed, or most of it would).
export function changedRegion(a, b, pad = 4800) {
  const end = b[b.length - 1][0];
  if (Math.abs(a[a.length - 1][0] - end) > 0.5) return null;
  const xs = [...new Set([...a.map((p) => p[0]), ...b.map((p) => p[0])])].sort((x, y) => x - y);
  let lo = -1, hi = -1;
  xs.forEach((x, i) => {
    if (Math.abs(srcAt(a, x) - srcAt(b, x)) > 0.01) { if (lo < 0) lo = i; hi = i; }
  });
  if (lo < 0) return { from: 0, to: 0 };
  // The change runs from the breakpoint before the first that differs to the one after the last.
  const from = Math.max(0, Math.floor((xs[lo - 1] ?? 0) - pad));
  const to = Math.min(Math.round(end), Math.ceil((xs[hi + 1] ?? end) + pad));
  if (to - from > 0.6 * end) return null;
  return { from, to };
}

// `whole` with `part` laid in from frame `from`, crossfading over `fade` frames at each end.
export function splice(whole, part, from, fade = 256) {
  const out = whole.slice();
  const n = part.length;
  for (let i = 0; i < n && from + i < out.length; i++) {
    const k = from + i;
    const g = Math.min(1, (i + 1) / fade, (n - i) / fade);
    out[k] = out[k] * (1 - g) + part[i] * g;
  }
  return out;
}
