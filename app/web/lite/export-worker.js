// Renders and encodes an export off the page's thread, so Lite stays responsive.
import { render, normalize, encode, peakOf } from './render.js';

self.onmessage = async (e) => {
  const { wasm, job, format, normalize: norm } = e.data;
  try {
    const mp3 = format.kind === 'mp3' ? await fetch(new URL('../ripple_mp3.wasm', import.meta.url)).then((r) => {
      if (!r.ok) throw new Error('the MP3 encoder is not built: run scripts/build-web.sh');
      return r.arrayBuffer();
    }) : null;
    const { left, right } = render(wasm, job, (p) => self.postMessage({ type: 'progress', p }));
    const peak = peakOf(left, right);
    if (norm) normalize(left, right);
    const out = encode(left, right, format, mp3);
    self.postMessage({ type: 'done', ...out, peak }, [out.bytes.buffer]);
  } catch (err) {
    self.postMessage({ type: 'error', message: err.message });
  }
};
