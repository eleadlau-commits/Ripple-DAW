import test from 'node:test';
import assert from 'node:assert/strict';
import { snapBeat, shift, gridName } from './pianoroll.js';
import { noteName } from '../../../core/lite.js';

test('note names and the grid', () => {
  assert.equal(noteName(60), 'C3');
  assert.equal(noteName(69), 'A3');
  assert.equal(noteName(61), 'C#3');
  assert.equal(snapBeat(1.13, 0.25), 1.25);
  assert.equal(snapBeat(1.1, 0.25), 1);
  assert.deepEqual([4, 1, 0.5, 0.25, 0.0625, 1 / 3, 1 / 6].map(gridName), ['1 bar', '1/4', '1/8', '1/16', '1/64', '1/8T', '1/16T']);
});

test('shifting notes moves the selection as a block, on the keyboard and after zero', () => {
  const notes = [{ p: 126, t: 0.5, d: 1, v: 100 }, { p: 60, t: 2, d: 1, v: 100 }];
  const out = shift(notes, new Set([0]), -1, 5);
  assert.deepEqual(out[0], { p: 127, t: 0, d: 1, v: 100 });
  assert.equal(out[1], notes[1], 'unselected untouched');
});
