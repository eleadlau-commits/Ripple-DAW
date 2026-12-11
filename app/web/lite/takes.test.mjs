import { test } from 'node:test';
import assert from 'node:assert/strict';
import { splitPasses } from './takes.js';

// A recording of `n` frames whose every frame holds its time on the timeline (in the pass's
// own count), so where each lands is easy to check.
const rec = (track, start, n, mark = 0) => {
  const left = Float32Array.from({ length: n }, (_, i) => mark + start + i);
  return { track, start, left, right: left.slice() };
};

test('without a loop, or with one recording, nothing changes', () => {
  const r = [rec(0, 0, 100)];
  assert.deepEqual(splitPasses(r, { start: 0, end: 0 }), { groups: [], plain: r });
  assert.deepEqual(splitPasses(r, { start: 0, end: 50_000 }).groups, []);
});

test('passes over the loop become takes of the loop\'s length', () => {
  const S = 48_000, E = 96_000, len = E - S;
  // No latency: pass 1 from the loop start, pass 2, and a partial third.
  const recs = [rec(2, S, len, 0), rec(2, S, len, 1e6), rec(2, S, 20_000, 2e6)];
  const { groups, plain } = splitPasses(recs, { start: S, end: E });
  assert.equal(plain.length, 0);
  assert.equal(groups.length, 1);
  const g = groups[0];
  assert.equal(g.track, 2);
  assert.equal(g.at, S);
  assert.equal(g.takes.length, 3);
  for (const t of g.takes) assert.equal(t.left.length, len);
  assert.equal(g.takes[1].left[0], 1e6 + S);
  assert.equal(g.takes[2].left[19_999], 2e6 + S + 19_999);
  assert.equal(g.takes[2].left[20_000], 0, 'a partial pass is padded with silence');
});

test('latency: what came in just after a wrap goes to the end of the pass before', () => {
  const S = 48_000, E = 96_000, len = E - S, d = 300;
  // Compensated: pass 1 starts d early too (recording began on the loop start).
  const recs = [rec(0, S - d, len, 0), rec(0, S - d, len, 1e6), rec(0, S - d, len, 2e6)];
  const { groups, plain } = splitPasses(recs, { start: S, end: E });
  assert.equal(plain.length, 0, 'the latency\'s worth before the first pass goes');
  const [a, b] = groups[0].takes;
  assert.equal(a.left[0], S, 'pass 1 starts on the loop start');
  assert.equal(a.left[len - d - 1], S + len - d - 1);
  assert.equal(a.left[len - d], 1e6 + S - d, 'and ends with the start of the next recording');
  assert.equal(b.left[0], 1e6 + S);
});

test('a recording begun inside the loop starts its first take where it began', () => {
  const S = 0, E = 48_000;
  const recs = [rec(1, 30_000, 18_000), rec(1, 0, 48_000, 1e6)];
  const { groups } = splitPasses(recs, { start: S, end: E });
  assert.equal(groups[0].takes.length, 2);
  assert.equal(groups[0].takes[0].left[29_999], 0);
  assert.equal(groups[0].takes[0].left[30_000], 30_000);
});

test('a pass with almost no sound (stopped right after a wrap) is dropped', () => {
  const S = 0, E = 48_000;
  const recs = [rec(0, 0, 48_000), rec(0, 0, 48_000, 1e6), rec(0, 0, 100, 2e6)];
  assert.equal(splitPasses(recs, { start: S, end: E }).groups[0].takes.length, 2);
  // One pass and a sliver: a plain recording on the loop.
  const one = splitPasses([rec(0, 0, 48_000), rec(0, 0, 100, 1e6)], { start: S, end: E });
  assert.equal(one.groups.length, 0);
  assert.equal(one.plain.length, 1);
  assert.equal(one.plain[0].start, 0);
});

test('recordings that are not wraps (a seek) stay plain', () => {
  const recs = [rec(0, 0, 48_000), rec(0, 200_000, 48_000)];
  const { groups, plain } = splitPasses(recs, { start: 0, end: 48_000 });
  assert.equal(groups.length, 0);
  assert.equal(plain.length, 2);
});

test('each track is split on its own', () => {
  const recs = [rec(0, 0, 48_000), rec(3, 0, 48_000), rec(0, 0, 48_000, 1e6), rec(3, 0, 48_000, 1e6)];
  const { groups } = splitPasses(recs, { start: 0, end: 48_000 });
  assert.deepEqual(groups.map((g) => [g.track, g.takes.length]), [[0, 2], [3, 2]]);
});

test('audio recorded before the loop stays a clip of its own', () => {
  const recs = [rec(0, 0, 96_000), rec(0, 48_000, 48_000, 1e6)];
  const { groups, plain } = splitPasses(recs, { start: 48_000, end: 96_000 });
  assert.equal(plain.length, 1);
  assert.equal(plain[0].start, 0);
  assert.equal(plain[0].left.length, 48_000);
  assert.equal(groups[0].takes[0].left[0], 48_000);
});
