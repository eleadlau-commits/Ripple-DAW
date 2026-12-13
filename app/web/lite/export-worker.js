// Renders and encodes an export off the page's thread, so Workspace stays responsive.
// The renderers are imported once the message handler is set: their imports load the song's
// Rust module first (core/song-lib.js, a top-level await), and a message that came meanwhile
// would find no handler.
const ready = Promise.all([import('./render.js'), import('./stems.js')]);

self.onmessage = async (e) => {
  const [{ renderTo, encode, peakOf, normalize }, { renderStems }] = await ready;
  // A job to render here (the master, or stems: { lanes, withFx, normalise }), or audio already
  // rendered (by the desktop engine) to encode.
  const { wasm, job, format, target, rendered, stems, raw } = e.data;
  try {
    if (raw) {
      // A freeze: the stems as rendered (no encoding), for the page to keep as WAV.
      const out = renderStems(wasm, job, raw.lanes, {}, (p) => self.postMessage({ type: 'progress', p }));
      self.postMessage({ type: 'done', stems: out.stems }, out.stems.flatMap((s) => [s.left.buffer, s.right.buffer]));
      return;
    }
    const mp3 = format.kind === 'mp3' ? await fetch(new URL('../ripple_mp3.wasm', import.meta.url)).then((r) => {
      if (!r.ok) throw new Error('the MP3 encoder is not built: run scripts/build-web.sh');
      return r.arrayBuffer();
    }) : null;
    if (stems) {
      // With `master` (a render matrix's range) the master's file comes first: from the same
      // pass as the stems, or rendered to its loudness target on its own.
      const lufs = stems.master && target?.kind === 'lufs';
      const progress = (p) => self.postMessage({ type: 'progress', p: p * (lufs ? 0.45 : 0.9) });
      const out = stems.lanes.length || !lufs ? renderStems(wasm, job, stems.lanes, { ...stems, master: stems.master && !lufs }, progress) : { stems: [] };
      const files = [];
      if (stems.master) {
        const m = lufs ? renderTo(wasm, job, target, (p) => self.postMessage({ type: 'progress', p: 0.45 + p * 0.45 })) : out.master;
        if (!lufs && (target?.kind === 'peak' || stems.normalise)) normalize(m.left, m.right);
        files.push({ lane: 'master', peak: peakOf(m.left, m.right), lufs: m.lufs, truePeak: m.truePeak, ...encode(m.left, m.right, format, mp3) });
      }
      files.push(...out.stems.map((s) => ({ lane: s.lane, peak: peakOf(s.left, s.right), ...encode(s.left, s.right, format, mp3) })));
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
