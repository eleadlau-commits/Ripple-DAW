// node --test app/web/lite/stems-native.test.mjs
// The desktop's Separate to Stems as the page drives it (stems-native.js), against a stand-in
// for the app's /stems routes (engine/crates/ripple-desktop, ripple-plugin-stems's jobs).
import test from 'node:test';
import assert from 'node:assert/strict';
import { separateNative, unpackStems, nativeMissing } from './stems-native.js';

// The stand-in app: a job that reports load, run 50%, then done with stem s = (s + 1) / 10 of
// the recording's left side and its right side.
function app({ fail = false, part = false } = {}) {
  const calls = [];
  let polls = 0, frames = 0, left = null, cancelled = false;
  const get = async (url, opts = {}) => {
    const u = new URL(url, 'http://app');
    calls.push(`${opts.method || 'GET'} ${u.pathname}${u.search}`);
    const json = (v) => ({ ok: true, json: async () => v });
    if (u.pathname === '/stems/model') return json({ present: false, size: 174264731, name: 'htdemucs-v1.onnx' });
    if (u.pathname === '/stems' && opts.method === 'POST') {
      const b = opts.body;
      frames = new DataView(b).getUint32(0, true);
      left = new Float32Array(b, 4, frames).slice();
      const from = Number(u.searchParams.get('from')), to = Number(u.searchParams.get('to'));
      if (part && to > from) { left = left.slice(from, to); frames = to - from; }
      return json({ job: 7 });
    }
    if (u.pathname === '/stems' && opts.method === 'DELETE') { cancelled = true; return json({}); }
    if (u.pathname === '/stems') {
      polls++;
      if (cancelled) return json({ phase: 'cancelled', share: 0 });
      if (fail) return json({ phase: 'error', share: 0, error: 'ONNX Runtime couldn\'t be loaded' });
      return json(polls === 1 ? { phase: 'load', share: 0 } : polls === 2 ? { phase: 'run', share: 0.5 } : { phase: 'done', share: 1 });
    }
    if (u.pathname === '/stems/result') {
      const buf = new ArrayBuffer(8 + 4 * 8 * frames);
      const v = new DataView(buf);
      v.setUint32(0, frames, true); v.setUint32(4, 4, true);
      for (let s = 0; s < 4; s++) {
        const l = new Float32Array(buf, 8 + 8 * frames * s, frames), r = new Float32Array(buf, 8 + 8 * frames * s + 4 * frames, frames);
        for (let i = 0; i < frames; i++) { l[i] = left[i] * (s + 1) / 10; r[i] = -l[i]; }
      }
      return { ok: true, arrayBuffer: async () => buf };
    }
    return { ok: false, status: 404 };
  };
  return { get, calls };
}

test('the app separates: progress, then four stems by name', async () => {
  const { get, calls } = app();
  const left = Float32Array.from({ length: 100 }, (_, i) => Math.sin(i));
  const seen = [];
  const out = await separateNative({ left, right: left, quality: 'best' }, (p) => seen.push(p), { get, every: 1 }).promise;
  assert.deepEqual(Object.keys(out), ['drums', 'bass', 'other', 'vocals']);
  assert.ok(Math.abs(out.vocals.left[3] - left[3] * 0.4) < 1e-6);
  assert.ok(Math.abs(out.drums.right[3] + left[3] * 0.1) < 1e-6);
  assert.deepEqual(seen, [{ phase: 'load', share: 0 }, { phase: 'run', share: 0.5 }]);
  assert.equal(calls[0], 'POST /stems?quality=best');
  assert.equal(calls.at(-1), 'GET /stems/result?job=7');
});

test('a failure is an error; a cancel asks the app to stop and gives null', async () => {
  const bad = app({ fail: true });
  await assert.rejects(separateNative({ left: new Float32Array(10) }, () => {}, { get: bad.get, every: 1 }).promise, /ONNX Runtime/);
  const { get, calls } = app();
  const run = separateNative({ left: new Float32Array(10) }, () => run.cancel(), { get, every: 1 });
  assert.equal(await run.promise, null);
  assert.ok(calls.includes('DELETE /stems?job=7'));
});

test('the model is missing until the app has it; stems come back whole or not at all', async () => {
  assert.deepEqual(await nativeMissing(app().get), ['htdemucs']);
  assert.deepEqual(await nativeMissing(async () => ({ json: async () => ({ present: true }) })), []);
  assert.throws(() => unpackStems(new Uint32Array([10, 4]).buffer), /whole/);
});

test('a part: the app is asked for frames from..to and must hand back just that many', async () => {
  const { get, calls } = app();
  const left = Float32Array.from({ length: 100 }, (_, i) => Math.sin(i));
  // The stand-in app ignores the part, so what comes back is the whole: refused.
  await assert.rejects(separateNative({ left, right: left, keep: [10, 60] }, () => {}, { get, every: 1 }).promise, /part/);
  assert.equal(calls[0], 'POST /stems?quality=fast&from=10&to=60');
  // One that honours it: the part's frames, the stems the part's shares.
  const cut = app({ part: true });
  const out = await separateNative({ left, right: left, keep: [10, 60] }, () => {}, { get: cut.get, every: 1 }).promise;
  assert.equal(out.vocals.left.length, 50);
  assert.ok(Math.abs(out.vocals.left[0] - left[10] * 0.4) < 1e-6);
});
