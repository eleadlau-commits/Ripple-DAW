import test from 'node:test';
import assert from 'node:assert/strict';
import { packSample, unpackTakes, isNative } from './native.js';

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

test('outside the desktop app the browser engine is used', () => {
  assert.equal(isNative(), false);
});
