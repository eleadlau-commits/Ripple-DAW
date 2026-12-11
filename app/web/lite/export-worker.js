// Renders and encodes an export off the page's thread, so Workspace stays responsive.
import { renderTo, encode, peakOf, normalize } from './render.js';
import { renderStems } from './stems.js';

self.onmessage = async (e) => {
  // A job to render here (the master, or stems: { lanes, withFx, normalise }), or audio already
  // rendered (by the desktop engine) to encode.
  const { wasm, job, format, target, rendered, stems } = e.data;
  try {
    const mp3 = format.kind === 'mp3' ? await fetch(new URL('../ripple_mp3.wasm', import.meta.url)).then((r) => {
      if (!r.ok) throw new Error('the MP3 encoder is not built: run scripts/build-web.sh');
      return r.arrayBuffer();
    }) : null;
    if (stems) {
      const out = renderStems(wasm, job, stems.lanes, stems, (p) => self.postMessage({ type: 'progress', p: p * 0.9 }));
      const files = out.stems.map((s) => ({ lane: s.lane, peak: peakOf(s.left, s.right), ...encode(s.left, s.right, format, mp3) }));
      self.postMessage({ type: 'done', files }, files.map((f) => f.bytes.buffer));
      return;
    }
    if (rendered?.normalise) normalize(rendered.left, rendered.right);
    const { left, right, lufs, truePeak } = rendered || renderTo(wasm, job, target, (p) => self.postMessage({ type: 'progress', p }));
    const peak = (rendered?.normalise ? null : rendered?.peak) ?? peakOf(left, right);
    const out = encode(left, right, format, mp3);
    self.postMessage({ type: 'done', ...out, peak, lufs, truePeak }, [out.bytes.buffer]);
  } catch (err) {
    self.postMessage({ type: 'error', message: err.message });
  }
};
