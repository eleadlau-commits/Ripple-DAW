// Renders and encodes an export off the page's thread, so Workspace stays responsive.
import { renderTo, encode, peakOf } from './render.js';

self.onmessage = async (e) => {
  // Either a job to render here, or audio already rendered (by the desktop engine) to encode.
  const { wasm, job, format, target, rendered } = e.data;
  try {
    const mp3 = format.kind === 'mp3' ? await fetch(new URL('../ripple_mp3.wasm', import.meta.url)).then((r) => {
      if (!r.ok) throw new Error('the MP3 encoder is not built: run scripts/build-web.sh');
      return r.arrayBuffer();
    }) : null;
    const { left, right, lufs, truePeak } = rendered || renderTo(wasm, job, target, (p) => self.postMessage({ type: 'progress', p }));
    const peak = rendered?.peak ?? peakOf(left, right);
    const out = encode(left, right, format, mp3);
    self.postMessage({ type: 'done', ...out, peak, lufs, truePeak }, [out.bytes.buffer]);
  } catch (err) {
    self.postMessage({ type: 'error', message: err.message });
  }
};
