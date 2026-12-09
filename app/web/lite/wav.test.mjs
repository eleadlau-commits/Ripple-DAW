// node --test app/web/lite/wav.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { wavFloat32, same } from './wav.js';

const f32 = (bytes, at) => new DataView(bytes.buffer).getFloat32(at, true);
const u16 = (bytes, at) => new DataView(bytes.buffer).getUint16(at, true);
const u32 = (bytes, at) => new DataView(bytes.buffer).getUint32(at, true);

test('mono float WAV at 48 kHz', () => {
  const b = wavFloat32(new Float32Array([0.5, -0.25]));
  assert.equal(String.fromCharCode(...b.slice(0, 4)), 'RIFF');
  assert.equal(u16(b, 20), 3, 'IEEE float');
  assert.equal(u16(b, 22), 1);
  assert.equal(u32(b, 24), 48000);
  assert.equal(u16(b, 34), 32);
  assert.equal(u32(b, 40), 8);
  assert.equal(b.length, 52);
  assert.equal(f32(b, 44), 0.5);
  assert.equal(f32(b, 48), -0.25);
});

test('stereo interleaves left and right', () => {
  const b = wavFloat32(new Float32Array([0.1, 0.2]), new Float32Array([-1, -0.5]));
  assert.equal(u16(b, 22), 2);
  assert.equal(u32(b, 28), 48000 * 8);
  assert.deepEqual([44, 48, 52, 56].map((at) => Math.round(f32(b, at) * 100) / 100), [0.1, -1, 0.2, -0.5]);
});

test('same() spots a mono recording', () => {
  assert.equal(same(new Float32Array([1, 2]), new Float32Array([1, 2])), true);
  assert.equal(same(new Float32Array([1, 2]), new Float32Array([1, 3])), false);
});

test('16 and 24-bit PCM, little-endian, two channels', async () => {
  const { wavPcm } = await import('./wav.js');
  const b16 = wavPcm(new Int32Array([1, -2]), new Int32Array([3, 32767]), 16);
  assert.equal(u16(b16, 20), 1);
  assert.equal(u16(b16, 34), 16);
  assert.deepEqual([...new Int16Array(b16.buffer, 44, 4)], [1, 3, -2, 32767]);
  const b24 = wavPcm(new Int32Array([-1]), new Int32Array([0x123456]), 24);
  assert.equal(b24.length, 44 + 6);
  assert.deepEqual([...b24.slice(44)], [0xff, 0xff, 0xff, 0x56, 0x34, 0x12]);
});
