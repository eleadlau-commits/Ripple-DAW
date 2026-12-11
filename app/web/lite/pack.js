// Packs, as Live's: a folder of presets, samples and clips made to be shared, imported from a
// .zip into the person's library (library.js store 'packs') and browsed under Packs.
//
// The format is a plain folder (zipped to pass around):
//   My Pack/
//     pack.json            optional: { "name": "My Pack", "author": "...", "version": "1.0" }
//     Presets/…/*.json     Ripple presets (presets.js, format 'ripple-preset')
//     Samples/…/*.wav      audio files (wav, aif, flac, mp3, ogg), previewed and loaded as samples
//     Clips/…/*.json       MIDI clips: { "format": "ripple-clip", "name", "loop" (beats),
//                          "notes": [{ p, t, d, v }] (beats) }; audio files here load as clips
// Any other folder is kept as it is, its files sorted by what they are. The .zip may hold the
// folder or its contents. Reading ZIPs follows PKWARE's APPNOTE.TXT (the central directory),
// with deflated entries inflated by the browser's DecompressionStream.
// node --test app/web/lite/pack.test.mjs

import { decodePreset } from './presets.js';

export const PACK_AUDIO = /\.(wav|aiff?|flac|mp3|ogg|m4a)$/i;
const MAX_FILES = 5000;

async function inflate(bytes) {
  const ds = new DecompressionStream('deflate-raw');
  const out = new Response(new Blob([bytes]).stream().pipeThrough(ds));
  return new Uint8Array(await out.arrayBuffer());
}

// A ZIP's files: [{ name, bytes }] (folders left out). Stored and deflated entries; throws on
// anything else, or on something that isn't a ZIP.
export async function readZip(bytes) {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  // The end of central directory record: the last PK\5\6, within the last 64 KB + 22 bytes.
  let end = -1;
  for (let i = bytes.length - 22; i >= Math.max(0, bytes.length - 22 - 0xffff); i--) {
    if (dv.getUint32(i, true) === 0x06054b50) { end = i; break; }
  }
  if (end < 0) throw new Error('Not a .zip file');
  const count = dv.getUint16(end + 10, true);
  let at = dv.getUint32(end + 16, true);
  const dec = new TextDecoder();
  const files = [];
  for (let k = 0; k < count && k < MAX_FILES; k++) {
    if (dv.getUint32(at, true) !== 0x02014b50) throw new Error('This .zip is damaged');
    const method = dv.getUint16(at + 10, true);
    const size = dv.getUint32(at + 20, true);
    const nameLen = dv.getUint16(at + 28, true), extraLen = dv.getUint16(at + 30, true), commentLen = dv.getUint16(at + 32, true);
    const local = dv.getUint32(at + 42, true);
    const name = dec.decode(bytes.subarray(at + 46, at + 46 + nameLen)).replace(/\\/g, '/');
    at += 46 + nameLen + extraLen + commentLen;
    if (name.endsWith('/') || name.startsWith('__MACOSX/') || /(^|\/)\.[^/]*$/.test(name)) continue;
    const start = local + 30 + dv.getUint16(local + 26, true) + dv.getUint16(local + 28, true);
    const raw = bytes.subarray(start, start + size);
    if (method === 0) files.push({ name, bytes: raw.slice() });
    else if (method === 8) files.push({ name, bytes: await inflate(raw) });
    else throw new Error(`This .zip uses a compression Ripple can't read (${method})`);
  }
  return files;
}

// What a pack holds, from its files ([{ name: path, bytes }]): { name, author, items: [{ path
// (folders, as a list), name, type: 'preset' | 'sample' | 'clip', preset?, clip?, file? }] }.
// Files it can't use are counted in `skipped`.
export function packOf(files, fallbackName = 'Pack') {
  const list = files.filter((f) => f.name && !f.name.endsWith('/'));
  // The folder they all sit in, if they do: the pack's own folder.
  const first = list[0]?.name.split('/');
  // (A pack zipped without its folder starts with Presets, Samples or Clips.)
  const shared = first && first.length > 1 && list.every((f) => f.name.startsWith(`${first[0]}/`));
  const root = shared && (!/^(presets|samples|clips)$/i.test(first[0]) || list.some((f) => f.name === `${first[0]}/pack.json`)) ? `${first[0]}/` : '';
  const text = (b) => new TextDecoder().decode(b);
  let meta = {};
  const info = list.find((f) => f.name === `${root}pack.json`);
  if (info) { try { meta = JSON.parse(text(info.bytes)) || {}; } catch { meta = {}; } }
  const items = [];
  let skipped = 0;
  for (const f of list) {
    const rel = f.name.slice(root.length);
    if (rel === 'pack.json') continue;
    const parts = rel.split('/').filter(Boolean);
    const file = parts.pop();
    const stemName = file.replace(/\.[a-z0-9]{2,4}$/i, '');
    if (PACK_AUDIO.test(file)) {
      const clip = parts[0]?.toLowerCase() === 'clips';
      items.push({ path: parts, name: stemName, type: clip ? 'clip' : 'sample', file, bytes: f.bytes, ...(clip ? { clip: { kind: 'audio', name: stemName } } : {}) });
      continue;
    }
    if (/\.json$/i.test(file)) {
      let x;
      try { x = JSON.parse(text(f.bytes)); } catch { skipped++; continue; }
      if (x?.format === 'ripple-preset') {
        try { items.push({ path: parts, name: x.name || stemName, type: 'preset', file, preset: decodePreset(x) }); } catch { skipped++; }
        continue;
      }
      if (x?.format === 'ripple-clip' && Array.isArray(x.notes)) {
        const notes = x.notes.filter((n) => Number.isFinite(n?.p) && Number.isFinite(n?.t) && Number.isFinite(n?.d)).map((n) => ({ p: Math.round(n.p), t: n.t, d: n.d, v: Number.isFinite(n.v) ? n.v : 100 }));
        const loop = Number.isFinite(x.loop) && x.loop > 0 ? x.loop : Math.max(4, Math.ceil(Math.max(0, ...notes.map((n) => n.t + n.d)) / 4) * 4);
        items.push({ path: parts, name: x.name || stemName, type: 'clip', file, clip: { kind: 'midi', name: x.name || stemName, notes, loop } });
        continue;
      }
    }
    skipped++;
  }
  const name = String(meta.name || root.replace(/\/$/, '') || fallbackName).slice(0, 80);
  return { name, author: typeof meta.author === 'string' ? meta.author.slice(0, 80) : '', items, skipped };
}
