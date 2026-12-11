// Runs warp.js's stretch, warp renders, detection and auto-warp off the page's thread. Recordings given
// with an id are kept for the next request about them.
import { stretchWith, detectWith, renderWith, transientsWith, autoWarpWith } from './warp.js';
import { WASM_ENV } from './wasmenv.js';

let w = null;
const kept = new Map(); // id → { left, right }
let staged = null; // the id whose audio is in the module now
self.onmessage = (e) => {
  const m = e.data;
  if (m.type === 'init') { w = new WebAssembly.Instance(new WebAssembly.Module(m.wasm), WASM_ENV).exports; return; }
  try {
    if (m.id != null && m.left) kept.set(m.id, { left: m.left, right: m.right });
    const src = m.id != null ? kept.get(m.id) : m;
    if (!src) throw new Error('No such recording in the warp worker');
    if (m.type === 'stretch') {
      staged = null;
      const out = stretchWith(w, m.left, m.right, m.factor);
      self.postMessage({ ref: m.ref, ...out }, [out.left.buffer, out.right.buffer]);
    } else if (m.type === 'detect') {
      staged = null;
      self.postMessage({ ref: m.ref, bpm: detectWith(w, m.left, m.right) });
    } else if (m.type === 'render') {
      const out = renderWith(w, src.left, src.right, m.opts, staged === m.id);
      staged = m.id;
      self.postMessage({ ref: m.ref, ...out }, [out.left.buffer, out.right.buffer]);
    } else if (m.type === 'transients') {
      staged = null;
      const marks = transientsWith(w, src.left, src.right);
      self.postMessage({ ref: m.ref, marks }, [marks.buffer]);
    } else if (m.type === 'autowarp') {
      staged = null;
      self.postMessage({ ref: m.ref, markers: autoWarpWith(w, src.left, src.right, m.opts) });
    }
  } catch (err) {
    self.postMessage({ ref: m.ref, error: err.message });
  }
};
