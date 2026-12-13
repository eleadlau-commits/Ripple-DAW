// node --test app/web/lite/ml.test.mjs
// The ML jobs as the worker runs them, with the networks mocked (no download), where the
// models come from, and notes placed in a clip through its warp and the tempo map.
import test from 'node:test';
import assert from 'node:assert/strict';
import { runJob } from './ml-jobs.js';
import { modelBase, fileUrl, FILES, NEEDS, PAGES_BASE, agreed, agree, sha256 } from './ml.js';
import { noteInClip } from './convert.js';
import { readFileSync } from 'node:fs';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';

test('separate (mocked network): four stems as long as the clip that add up to it', async () => {
  const n = 48000 * 3;
  const left = Float32Array.from({ length: n }, (_, i) => 0.4 * Math.sin(i * 0.02));
  const right = Float32Array.from({ length: n }, (_, i) => 0.3 * Math.sin(i * 0.03));
  const seen = [];
  const out = await runJob({ job: 'separate', left, right, mock: true }, (p) => seen.push(p.phase));
  assert.deepEqual(Object.keys(out).sort(), ['bass', 'drums', 'other', 'vocals']);
  for (let i = 3000; i < n - 3000; i += 997) {
    const s = out.vocals.left[i] + out.drums.left[i] + out.bass.left[i] + out.other.left[i];
    assert.ok(Math.abs(s - left[i]) < 2e-3, `sample ${i}`);
  }
  assert.ok(seen.includes('run') && !seen.includes('download'));
});

test('separate a part (the worker\'s job, as the page sends it): only the part comes back', async () => {
  const n = 48000 * 3;
  const left = Float32Array.from({ length: n }, (_, i) => 0.4 * Math.sin(i * 0.02));
  const out = await runJob({ job: 'separate', left, right: left, mock: true, keep: [48000, 96000] });
  for (const k of ['bass', 'drums', 'other', 'vocals']) assert.equal(out[k].left.length, 48000);
  for (let i = 0; i < 48000; i += 997) {
    const s = out.vocals.left[i] + out.drums.left[i] + out.bass.left[i] + out.other.left[i];
    assert.ok(Math.abs(s - left[48000 + i]) < 1e-5, `sample ${i}`);
  }
});

test('harmony (mocked network), melody and drums give notes', async () => {
  const n = 48000 * 2;
  const x = Float32Array.from({ length: n }, (_, i) => 0.3 * Math.sin((2 * Math.PI * 220 * i) / 48000));
  const h = await runJob({ job: 'harmony', left: x, right: x, mock: true });
  assert.deepEqual(h.notes.map((v) => v.p), [60, 64, 67]);
  const m = await runJob({ job: 'melody', left: x, right: x });
  assert.deepEqual([...new Set(m.notes.map((v) => v.p))], [57]);
  const d = await runJob({ job: 'drums', left: new Float32Array(n), right: null });
  assert.deepEqual(d.notes, []);
});

test('the models come from the app site, checked; Basic Pitch ships with the app', async () => {
  assert.equal(modelBase('https://eleadlau-commits.github.io/Ripple-DAW/app/web/?demo'), 'https://eleadlau-commits.github.io/Ripple-DAW/models/');
  assert.equal(modelBase('http://127.0.0.1:5173/app/web/'), PAGES_BASE);
  assert.equal(modelBase('http://localhost:8000/app/web/', '/models/'), 'http://localhost:8000/models/');
  assert.equal(fileUrl('ortWasm', PAGES_BASE), `${PAGES_BASE}ort-wasm-simd-threaded.asyncify.wasm`);
  assert.match(fileUrl('basicPitch', PAGES_BASE), /app\/web\/lite\/models\/basic-pitch\.onnx$/);
  const bytes = readFileSync(new URL('./models/basic-pitch.onnx', import.meta.url));
  assert.equal(bytes.length, FILES.basicPitch.size);
  assert.equal(await sha256(bytes), FILES.basicPitch.sha256);
  for (const k of Object.keys(FILES)) assert.match(FILES[k].sha256, /^([0-9a-f]{64})$/, `${k} has its checksum pinned`);
  assert.deepEqual(NEEDS.melody, []);
  assert.deepEqual(NEEDS.drums, []);
});

test('asked once per job', () => {
  const m = new Map();
  const store = { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v) };
  assert.equal(agreed('separate', store), false);
  agree('separate', store);
  assert.equal(agreed('separate', store), true);
  assert.equal(agreed('harmony', store), false);
});

test('notes land in the clip through its warp and the tempo map', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Notes' }, 1000);
  L.setTempo?.(w, room.id, { bpm: 120 });
  const a = M.makeItem(w, room.id, { kind: 'memo', media: 'ma', mime: 'audio/wav', seconds: 8, at: 2, lane: 0 }, 1100);
  L.trimClip(w, a.id, { start: 1, end: 5 });
  const tm = L.tempoMapOf(M.roomOf(w, room.id));
  const bpm = L.tempoOf(M.roomOf(w, room.id)).bpm;
  const c = L.clipsOf(w, room.id)[0];
  // Unwarped: second 1.5 of the recording plays 0.5 s after the clip starts.
  const n = noteInClip(c, tm, { t: 1.5, d: 1, p: 60, v: 90 });
  assert.ok(Math.abs(n.t - (0.5 * bpm) / 60) < 1e-3, `${n.t}`);
  assert.ok(Math.abs(n.d - bpm / 60) < 1e-3);
  assert.equal(noteInClip(c, tm, { t: 0.5, d: 0.2, p: 60, v: 90 }), null, 'before the trim');
  assert.equal(noteInClip(c, tm, { t: 5.5, d: 0.2, p: 60, v: 90 }), null, 'after it');
  // Warped at half the song's tempo: the recording plays twice as fast, so a second in is half a second in.
  L.setWarp(w, a.id, { on: true, bpm: bpm / 2 });
  const cw = L.clipsOf(w, room.id)[0];
  const nw = noteInClip(cw, tm, { t: 2, d: 0.5, p: 62, v: 90 });
  assert.ok(Math.abs(nw.t - (0.5 * bpm) / 60) < 1e-3, `${nw.t}`);
});
