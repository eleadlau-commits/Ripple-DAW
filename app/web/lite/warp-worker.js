// Runs warp.js's stretch and tempo detection off the page's thread.
import { stretchWith, detectWith } from './warp.js';

let w = null;
self.onmessage = (e) => {
  const m = e.data;
  if (m.type === 'init') { w = new WebAssembly.Instance(new WebAssembly.Module(m.wasm), {}).exports; return; }
  try {
    if (m.type === 'stretch') {
      const out = stretchWith(w, m.left, m.right, m.factor);
      self.postMessage({ ref: m.ref, ...out }, [out.left.buffer, out.right.buffer]);
    } else if (m.type === 'detect') {
      self.postMessage({ ref: m.ref, bpm: detectWith(w, m.left, m.right) });
    }
  } catch (err) {
    self.postMessage({ ref: m.ref, error: err.message });
  }
};
