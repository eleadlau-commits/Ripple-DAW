import { test } from 'node:test';
import assert from 'node:assert/strict';
import { deflateRawSync } from 'node:zlib';
import { readZip, packOf } from './pack.js';
import { zip, crc32 } from './zip.js';
import { makePreset } from './presets.js';

const enc = new TextEncoder();

// A ZIP with its entries deflated, as most tools write them (a data descriptor's sizes in the
// central directory only: the local header's are zero).
function deflatedZip(files) {
  const parts = [], central = [];
  let at = 0;
  for (const f of files) {
    const name = enc.encode(f.name), data = deflateRawSync(f.bytes);
    const local = new Uint8Array(30 + name.length);
    const dv = new DataView(local.buffer);
    dv.setUint32(0, 0x04034b50, true); dv.setUint16(4, 20, true); dv.setUint16(6, 8, true); dv.setUint16(8, 8, true);
    dv.setUint16(26, name.length, true);
    local.set(name, 30);
    const c = new Uint8Array(46 + name.length);
    const cv = new DataView(c.buffer);
    cv.setUint32(0, 0x02014b50, true); cv.setUint16(10, 8, true); cv.setUint32(16, crc32(f.bytes), true);
    cv.setUint32(20, data.length, true); cv.setUint32(24, f.bytes.length, true); cv.setUint16(28, name.length, true); cv.setUint32(42, at, true);
    c.set(name, 46);
    parts.push(local, data);
    central.push(c);
    at += local.length + data.length;
  }
  const cdSize = central.reduce((n, c) => n + c.length, 0);
  const end = new Uint8Array(22);
  const ev = new DataView(end.buffer);
  ev.setUint32(0, 0x06054b50, true); ev.setUint16(8, files.length, true); ev.setUint16(10, files.length, true); ev.setUint32(12, cdSize, true); ev.setUint32(16, at, true);
  const all = [...parts, ...central, end];
  const out = new Uint8Array(all.reduce((n, p) => n + p.length, 0));
  let o = 0;
  for (const p of all) { out.set(p, o); o += p.length; }
  return out;
}

const preset = makePreset('reverb', 'Big Hall', { size: 0.9 });
const files = [
  { name: 'Night Pack/pack.json', bytes: enc.encode(JSON.stringify({ name: 'Night Pack', author: 'Ripple' })) },
  { name: 'Night Pack/Presets/Reverb/Big Hall.json', bytes: enc.encode(JSON.stringify(preset)) },
  { name: 'Night Pack/Samples/Drums/kick.wav', bytes: new Uint8Array([1, 2, 3, 4]) },
  { name: 'Night Pack/Clips/Chords.json', bytes: enc.encode(JSON.stringify({ format: 'ripple-clip', name: 'Chords', notes: [{ p: 60, t: 0, d: 1, v: 90 }, { p: 'x' }], loop: 8 })) },
  { name: 'Night Pack/Clips/loop.wav', bytes: new Uint8Array([5, 6]) },
  { name: 'Night Pack/readme.txt', bytes: enc.encode('hello') },
  { name: 'Night Pack/Presets/broken.json', bytes: enc.encode('{') },
];

test('a deflated .zip and a stored one read the same', async () => {
  const a = await readZip(deflatedZip(files));
  const b = await readZip(zip(files));
  assert.deepEqual(a.map((f) => f.name), files.map((f) => f.name));
  for (let i = 0; i < files.length; i++) {
    assert.deepEqual([...a[i].bytes], [...files[i].bytes]);
    assert.deepEqual([...b[i].bytes], [...files[i].bytes]);
  }
  await assert.rejects(readZip(new Uint8Array(100)), /Not a .zip/);
});

test('a pack sorts its presets, samples and clips, keeping their folders', async () => {
  const p = packOf(await readZip(deflatedZip(files)));
  assert.equal(p.name, 'Night Pack');
  assert.equal(p.author, 'Ripple');
  const got = p.items.map((i) => [i.type, i.path.join('/'), i.name]);
  assert.deepEqual(got, [
    ['preset', 'Presets/Reverb', 'Big Hall'],
    ['sample', 'Samples/Drums', 'kick'],
    ['clip', 'Clips', 'Chords'],
    ['clip', 'Clips', 'loop'],
  ]);
  assert.equal(p.items[0].preset.kind, 'reverb');
  assert.deepEqual(p.items[2].clip, { kind: 'midi', name: 'Chords', notes: [{ p: 60, t: 0, d: 1, v: 90 }], loop: 8 });
  assert.equal(p.items[3].clip.kind, 'audio');
  assert.equal(p.skipped, 2, 'the text file and the broken preset');
  // Zipped without its folder: named after the file.
  const loose = packOf(files.slice(2, 3).map((f) => ({ ...f, name: f.name.replace('Night Pack/', '') })), 'drums.zip');
  assert.equal(loose.name, 'drums.zip');
  assert.deepEqual(loose.items[0].path, ['Samples', 'Drums']);
});
