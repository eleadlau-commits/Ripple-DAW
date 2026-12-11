import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stretchWith, detectWith, renderWith, transientsWith, changedRegion, splice, srcAt } from './warp.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));
const w = new WebAssembly.Instance(new WebAssembly.Module(wasm), {}).exports;

test('stretching keeps the level and changes the length', () => {
  const n = 48000;
  const left = new Float32Array(n).map((_, i) => 0.5 * Math.sin((2 * Math.PI * 440 * i) / 48000));
  const out = stretchWith(w, left, left, 1.5);
  assert.equal(out.left.length, 72000);
  const rms = (a) => Math.sqrt(a.reduce((s, x) => s + x * x, 0) / a.length);
  assert.ok(Math.abs(rms(out.left.subarray(4000, 68000)) - rms(left)) < 0.05);
});

test('a click track at 100 bpm reads as 100 bpm', () => {
  const n = 48000 * 8;
  const left = new Float32Array(n);
  for (let beat = 0; beat * 28800 < n; beat++) for (let i = 0; i < 600; i++) left[beat * 28800 + i] = Math.sin(i * 0.3) * Math.exp(-i / 120);
  assert.equal(Math.round(detectWith(w, left, left)), 100);
  assert.equal(detectWith(w, new Float32Array(n), new Float32Array(n)), null);
});

// Clicks (a decaying tone) at these frames.
function clicks(at, n) {
  const x = new Float32Array(n);
  for (const a of at) for (let i = 0; i < 1500 && a + i < n; i++) x[a + i] += Math.exp(-i / 300) * Math.sin((2 * Math.PI * 1800 * i) / 48000);
  return x;
}

test('transients are where the clicks start', () => {
  const at = [6000, 30500, 52000, 77777];
  const x = clicks(at, 96000);
  const found = [...transientsWith(w, x, x)];
  assert.equal(found.length, 4);
  found.forEach((f, i) => assert.ok(Math.abs(f - at[i]) <= 48, `${f} for ${at[i]}`));
});

test('a moved warp marker moves its hit, in every mode', () => {
  const at = [12000, 36000, 60000];
  const x = clicks(at, 96000);
  // The marker on the hit at 36000 dragged to 48000; the ones at 12000 and 60000 stay.
  const points = [[0, 0], [12000, 12000], [48000, 36000], [60000, 60000], [96000, 96000]];
  for (const mode of ['beats', 'tones', 'complex', 'repitch']) {
    const out = renderWith(w, x, x, { points, marks: at, mode, from: 0, to: 96000 });
    assert.equal(out.left.length, 96000);
    const hits = [...transientsWith(w, out.left, out.right)];
    const tol = mode === 'tones' ? 1200 : 480;
    for (const want of [12000, 48000, 60000]) assert.ok(hits.some((h) => Math.abs(h - want) <= tol), `${mode}: a hit at ${want} (${hits})`);
  }
});

test('only the part of a render that changed is made again', () => {
  const a = [[0, 0], [12000, 12000], [36000, 36000], [60000, 60000], [96000, 96000]];
  const b = [[0, 0], [12000, 12000], [48000, 36000], [60000, 60000], [96000, 96000]];
  const r = changedRegion(a, b, 1000);
  assert.deepEqual(r, { from: 11000, to: 61000 });
  assert.deepEqual(changedRegion(a, a), { from: 0, to: 0 });
  assert.equal(changedRegion(a, [[0, 0], [100000, 96000]]), null, 'a new length: all of it');
  assert.equal(srcAt(b, 30000), 24000);
  // Laid in with crossfades, the part in Beats matches rendering the whole.
  const x = clicks([12000, 36000, 60000], 96000);
  const opts = { marks: [12000, 36000, 60000], mode: 'beats' };
  const old = renderWith(w, x, x, { ...opts, points: a, from: 0, to: 96000 }).left;
  const whole = renderWith(w, x, x, { ...opts, points: b, from: 0, to: 96000 }).left;
  const part = renderWith(w, x, x, { ...opts, points: b, ...r }).left;
  const spliced = splice(old, part, r.from);
  for (let i = 0; i < 96000; i += 7) assert.ok(Math.abs(spliced[i] - whole[i]) < 1e-5, `frame ${i}`);
});

test('a map with thousands of points (a tempo ramp): the same answers, found quickly', () => {
  // A reference: the plain scan srcAt used to make.
  const scan = (pts, o) => {
    let i = 0;
    while (i < pts.length - 2 && pts[i + 1][0] <= o) i++;
    const [a, b] = [pts[i], pts[i + 1]];
    return a[1] + ((o - a[0]) * (b[1] - a[1])) / (b[0] - a[0]);
  };
  const a = Array.from({ length: 4000 }, (_, i) => [i * 300 + (i % 3) * 7, i * 290 + (i % 5) * 3]);
  for (const o of [-100, 0, 1, 299, 300, 301, 4500, 600000, 1199700, 1300000, 5e6]) assert.equal(srcAt(a, o), scan(a, o), `at ${o}`);
  assert.equal(srcAt(a.slice(0, 2), 50), scan(a.slice(0, 2), 50));
  const b = a.map((p, i) => (i === 2500 ? [p[0], p[1] + 2400] : p));
  // Best of 5, so a busy CI machine (or the first, unoptimised call) doesn't fail it.
  let r, took = Infinity;
  for (let k = 0; k < 5; k++) {
    const t0 = performance.now();
    r = changedRegion(a, b);
    took = Math.min(took, performance.now() - t0);
  }
  assert.deepEqual(r, { from: Math.floor(a[2499][0] - 4800), to: Math.ceil(a[2501][0] + 4800) });
  // A scan per breakpoint made this about 20 ms (a marker moved in a 4-minute warped clip).
  assert.ok(took < 8, `${took.toFixed(1)} ms`);
});
