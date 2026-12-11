import test from 'node:test';
import assert from 'node:assert/strict';
import { glide } from './midimap.js';

test('a mapped control glides to its value in a few frames, and lands on it', () => {
  let x = 0;
  const seen = [];
  for (let i = 0; i < 20 && x !== 1; i++) { x = glide(x, 1, 1 / 60); seen.push(x); }
  assert.equal(x, 1, 'it lands exactly');
  assert.ok(seen.length > 2 && seen.length < 12, `${seen.length} frames`);
  assert.ok(seen.every((v, i) => i === 0 || v > seen[i - 1]), 'always towards it');
  assert.equal(glide(0.5, 0.5, 0.016), 0.5);
  assert.ok(glide(1, 0, 0.001) > 0.9, 'a short frame moves a little');
});
