import test from 'node:test';
import assert from 'node:assert/strict';
import * as N from './notes.js';

const n = (p, t, d = 1, v = 100) => ({ p, t, d, v });
const close = (a, b) => assert.ok(Math.abs(a - b) < 1e-9, `${a} ≈ ${b}`);

test('quantise pulls starts to the grid by the amount, keeping lengths', () => {
  const notes = [n(60, 0.1, 1), n(62, 1.4, 0.5), n(64, 2.05, 0.3)];
  const full = N.quantize(notes, new Set(), { grid: 0.5 });
  assert.deepEqual(full.map((x) => x.t), [0, 1.5, 2]);
  assert.deepEqual(full.map((x) => x.d), [1, 0.5, 0.3], 'lengths kept');
  const half = N.quantize(notes, new Set([1]), { grid: 0.5, amount: 0.5 });
  close(half[1].t, 1.45);
  assert.equal(half[0], notes[0], 'only the selection');
  assert.deepEqual(N.quantize(notes, new Set(), { grid: 0.5, amount: 0 }).map((x) => x.t), [0.1, 1.4, 2.05]);
});

test('quantise ends moves the end only, and never past the start', () => {
  const out = N.quantize([n(60, 0.1, 1), n(62, 1, 0.1)], new Set(), { grid: 0.5, start: false, end: true });
  close(out[0].t, 0.1);
  close(out[0].t + out[0].d, 1);
  close(out[1].d, 0.5, 'a short note grows to a grid step');
  const both = N.quantize([n(60, 0.2, 0.7)], new Set(), { grid: 0.5, start: true, end: true });
  assert.deepEqual([both[0].t, both[0].d], [0, 1]);
});

test('transpose is clamped to 0..127 as a block', () => {
  const notes = [n(120, 1), n(126, 1), n(10, 0.5)];
  const up = N.transpose(notes, new Set([0, 1]), 5);
  assert.deepEqual(up.map((x) => x.p), [121, 127, 10], 'stops at the top, chord intact');
  assert.deepEqual(N.transpose(notes, new Set([2]), -12).map((x) => x.p), [120, 126, 0]);
  const left = N.shift(notes, new Set([2]), -1, 0);
  assert.equal(left[2].t, 0, 'not before zero');
  assert.equal(N.shift(notes, new Set([0, 2]), -0.25, 0)[0].t, 0.75);
});

test('scale membership, snapping and steps', () => {
  const cMajor = { root: 0, mode: 'major' };
  assert.ok(N.inScale(60, cMajor));
  assert.ok(!N.inScale(61, cMajor));
  const aMinor = { root: 9, mode: 'minor' };
  assert.deepEqual([57, 59, 60, 62, 64, 65, 67].map((p) => N.inScale(p, aMinor)), Array(7).fill(true));
  assert.ok(!N.inScale(56, aMinor));
  assert.ok(N.inScale(56, { root: 9, mode: 'harmonic-minor' }));
  assert.equal(N.snapToScale(61, cMajor), 60, 'a tie goes down');
  assert.equal(N.snapToScale(66, { root: 0, mode: 'major-pentatonic' }), 67);
  assert.equal(N.stepScale(64, 1, cMajor), 65);
  assert.equal(N.stepScale(60, -1, cMajor), 59);
  assert.equal(N.stepScale(127, 1, cMajor), 127);
  const moved = N.transposeInScale([n(60, 0), n(64, 0)], new Set(), 1, cMajor, 2);
  assert.deepEqual(moved.map((x) => x.p), [64, 67], 'two degrees up: C E → E G');
  assert.equal(N.rowsOf([], 'scale', { root: 0, mode: 'major-pentatonic' }).length, 54);
  assert.deepEqual(N.rowsOf([n(64, 0), n(60, 1)], 'notes'), [64, 60]);
  assert.equal(N.rowsOf([], null).length, 128);
});

test('legato runs each note to the next start in the selection', () => {
  const notes = [n(60, 0, 0.25), n(64, 0, 0.25), n(62, 1, 0.25), n(65, 3, 0.5)];
  assert.deepEqual(N.legato(notes, new Set()).map((x) => x.d), [1, 1, 2, 0.5]);
  assert.deepEqual(N.legato(notes, new Set([0, 3])).map((x) => x.d), [3, 0.25, 0.25, 0.5]);
});

test('velocity: relative, set, clamped, and read back', () => {
  const notes = [n(60, 0, 1, 100), n(62, 1, 1, 120)];
  assert.deepEqual(N.addVelocity(notes, new Set(), 10).map((x) => x.v), [110, 127]);
  assert.deepEqual(N.addVelocity(notes, new Set([0]), -200).map((x) => x.v), [1, 120]);
  assert.deepEqual(N.setVelocity(notes, new Set([1]), 64).map((x) => x.v), [100, 64]);
  assert.deepEqual(N.velocityOf(notes, new Set()), { lo: 100, hi: 120 });
  assert.equal(N.velocityOf([], new Set()), null);
});

test('duplicate, reverse, invert, split and join', () => {
  const notes = [n(60, 0, 0.9), n(67, 1, 0.5)];
  const dup = N.duplicate(notes, new Set([0]), 0.25);
  assert.deepEqual(dup.notes[2], n(60, 1, 0.9), 'after the selection, rounded to the grid');
  assert.deepEqual([...dup.ids], [2]);
  assert.deepEqual(N.reverse(notes, new Set()).map((x) => [x.t, x.d]), [[0.6, 0.9], [0, 0.5]]);
  assert.deepEqual(N.invert(notes, new Set()).map((x) => x.p), [67, 60]);
  const s = N.split([n(60, 0.5, 1.25)], new Set(), 0.5);
  assert.deepEqual(s.notes.map((x) => [x.t, x.d]), [[0.5, 0.5], [1, 0.5], [1.5, 0.25]]);
  assert.equal(s.ids.size, 3);
  const j = N.join([...s.notes, n(72, 0, 1)], s.ids);
  assert.deepEqual(j.notes, [n(72, 0, 1), n(60, 0.5, 1.25)]);
  assert.deepEqual([...j.ids], [1]);
});

test('marquee picks the notes a box touches', () => {
  const notes = [n(60, 0, 1), n(64, 2, 1), n(72, 0.5, 0.25)];
  assert.deepEqual([...N.inBox(notes, 0.8, 2.1, 59, 65)], [0, 1]);
  assert.deepEqual([...N.inBox(notes, 3, 0, 72, 72)], [2]);
});
