import test from 'node:test';
import assert from 'node:assert/strict';
import { packSample, unpackTakes, readTakes, isNative, NativeLink } from './native.js';

test('a sample goes up as frames, then left, then right', () => {
  const buf = packSample(new Float32Array([0.5, -0.5]), new Float32Array([0.25, 1]));
  const v = new DataView(buf);
  assert.equal(v.getUint32(0, true), 2);
  assert.deepEqual([...new Float32Array(buf, 4, 4)], [0.5, -0.5, 0.25, 1]);
});

test('takes come down with their track and start', () => {
  const n = 3;
  const buf = new ArrayBuffer(4 + 16 + 8 * n);
  const v = new DataView(buf);
  v.setUint32(0, 1, true);
  v.setUint32(4, 2, true);
  v.setFloat64(8, 4800, true);
  v.setUint32(16, n, true);
  new Float32Array(buf, 20, 2 * n).set([1, 2, 3, 4, 5, 6]);
  const [t] = unpackTakes(buf);
  assert.equal(t.track, 2);
  assert.equal(t.start, 4800);
  assert.deepEqual([...t.left], [1, 2, 3]);
  assert.deepEqual([...t.right], [4, 5, 6]);
  assert.equal(unpackTakes(new Uint32Array([0]).buffer).length, 0);
});

test('takes come down with why a recording lost audio (gaps-found 5)', async () => {
  const text = new TextEncoder().encode(JSON.stringify({ dropped: 0, missed: 40, note: 'Nothing was recorded' }));
  const buf = new ArrayBuffer(4 + 4 + text.length);
  const v = new DataView(buf);
  v.setUint32(0, 0, true);
  v.setUint32(4, text.length, true);
  new Uint8Array(buf, 8).set(text);
  assert.deepEqual(readTakes(buf), { takes: [], about: { dropped: 0, missed: 40, note: 'Nothing was recorded' } });
  // An app without the trailer: nothing more.
  assert.deepEqual(readTakes(new Uint32Array([0]).buffer).about, {});
  // The end of a recording asks the app to end it with the hand-out.
  const asked = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = async (url) => { asked.push(url); return { arrayBuffer: async () => buf }; };
  try {
    const link = new NativeLink({ tracks: 4 });
    const got = await link.takes({ end: true });
    assert.deepEqual([got.takes, got.note], [[], 'Nothing was recorded']);
    await link.takes();
    assert.deepEqual(asked, ['/takes?end=1', '/takes']);
  } finally {
    globalThis.fetch = realFetch;
  }
});

test('outside the desktop app the browser engine is used', () => {
  assert.equal(isNative(), false);
});

test("the app's own MIDI input: targets sent once per change, notes handed on, no MIDI is null", () => {
  const link = new NativeLink({ tracks: 4 });
  const out = [];
  link.send = (m) => out.push(m);
  link.seq = 0;
  link.receive({ type: 'status', seq: 0, position: 0, peaks: [], master: [0, 0], reductions: [], returns: [0, 0] });
  assert.equal(link.nativeMidi(), false, 'no MIDI in the app: Web MIDI');
  link.receive({ type: 'status', seq: 0, position: 0, peaks: [], master: [0, 0], reductions: [], returns: [0, 0], midi: { devices: 1 } });
  assert.equal(link.nativeMidi(), true);
  link.midiTargets([2]);
  link.midiTargets([2]);
  link.midiTargets([]);
  assert.deepEqual(out, [{ type: 'miditargets', tracks: [2] }, { type: 'miditargets', tracks: [] }]);
  const heard = [];
  link.onMidiIn = (m) => heard.push(m.pitch);
  link.receive({ type: 'midiin', pitch: 64, velocity: 90, t: 1.5 });
  assert.deepEqual(heard, [64]);
});

test('a render that plays hardware asks the app for a real-time render, and Cancel stops it (M23 bug 2)', async () => {
  const link = new NativeLink({ tracks: 4 });
  const out = [];
  link.send = (m) => out.push(m);
  const seen = [];
  const done = link.renderKeep([], 0, 4800, (p) => seen.push(p), [2], { realtime: true });
  assert.deepEqual(out[0], { type: 'render', messages: [], start: 0, frames: 4800, stems: [2], realtime: true });
  link.receive({ type: 'renderprogress', p: 0.5 });
  link.cancelRender();
  assert.deepEqual(out[1], { type: 'rendercancel' });
  link.receive({ type: 'render', error: 'cancelled' });
  await assert.rejects(done, { message: 'cancelled' });
  assert.deepEqual(seen, [0.5]);
  assert.equal(link.onRenderProgress, null, 'progress let go of');
  // An offline one says nothing of real time.
  const off = link.renderKeep([], 0, 10);
  assert.equal(out[2].realtime, undefined);
  link.receive({ type: 'render', frames: 10 });
  assert.equal(await off, 10);
});
