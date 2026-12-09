import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stretchWith, detectWith } from './warp.js';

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
