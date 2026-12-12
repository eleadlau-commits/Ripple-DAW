// Swap to similar and the background analysis's progress.
// node --test app/web/lite/swap.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createSwaps, swapOrder, SAME } from './swap.js';
import { createIndex, analyse, embed } from './similar.js';
import { createScanner } from './soundscan.js';
import { SOUNDS } from './kit.js';

// Vectors along a line: key i is i steps from the origin's.
const line = (n) => Array.from({ length: n }, (_, i) => ({ key: `s${i}`, vec: Float32Array.from([1, i * 0.1, Math.sin(i), 0.5]) }));

test('the order is the nearest first, without the sound itself or a copy of it', () => {
  const entries = [...line(8), { key: 'copy', vec: Float32Array.from([1, 0, 0, 0.5]) }];
  const idx = createIndex(entries);
  const order = swapOrder(idx, entries[0].vec, { self: 's0' });
  assert.ok(!order.includes('s0'), 'not itself');
  assert.ok(!order.includes('copy'), 'not the same sound under another name');
  assert.equal(order.length, 7);
  // best first: the scores fall along it
  const scores = idx.nearest(entries[0].vec, 9).filter((r) => order.includes(r.key));
  assert.deepEqual(scores.map((r) => r.key), order);
  for (let i = 1; i < scores.length; i++) assert.ok(scores[i - 1].score >= scores[i].score);
  assert.ok(scores[0].score < SAME);
  assert.deepEqual(swapOrder(null, entries[0].vec), []);
  assert.deepEqual(swapOrder(idx, entries[0].vec, { keep: (k) => k === 's3' }), ['s3']);
});

// A card's sample, as the song keeps it; take() is one undo step (the stack below).
function card() {
  const undo = [];
  const c = { media: 'origin', take: (m) => { undo.push(c.media); c.media = m; }, undo: () => { c.media = undo.pop(); } };
  return c;
}
// What a ‹ or › does (browser.js swapSimilar, without the loading).
function press(swaps, c, dir, order) {
  const at = swaps.at('pad', c.media, 'Origin');
  const n = swaps.step(at, dir, order.length);
  if (n == null) return null;
  const media = n < 0 ? swaps.origin('pad') : order[n];
  c.take(media);
  swaps.loaded('pad', media, n);
  return media;
}

test('swapping steps through the nearest neighbours in order, with undo', () => {
  const order = ['a', 'b', 'c', 'd'];
  const swaps = createSwaps();
  const c = card();
  assert.equal(press(swaps, c, -1, order), null, '‹ on the sound it began from does nothing');
  assert.equal(press(swaps, c, 1, order), 'a');
  assert.equal(press(swaps, c, 1, order), 'b');
  assert.equal(press(swaps, c, 1, order), 'c');
  assert.equal(press(swaps, c, -1, order), 'b', '‹ goes back one');
  // Ctrl+Z: back to c (the step before the ‹), and › goes on from there.
  c.undo();
  assert.equal(c.media, 'c');
  assert.equal(press(swaps, c, 1, order), 'd');
  assert.equal(press(swaps, c, 1, order), null, 'past the last: nothing');
  // Undo all the way: the origin; › starts again at the nearest.
  while (c.media !== 'origin') c.undo();
  assert.equal(press(swaps, c, 1, order), 'a');
  // ‹ from the nearest loads the sound it began from, by its name.
  assert.equal(press(swaps, c, -1, order), 'origin');
  assert.equal(swaps.originName('pad'), 'Origin');
});

test('another sample loaded there starts a new swapping from it', () => {
  const order = ['a', 'b'];
  const swaps = createSwaps();
  const c = card();
  press(swaps, c, 1, order);
  c.media = 'dropped';
  assert.equal(swaps.at('pad', c.media), -1);
  assert.equal(swaps.origin('pad'), 'dropped');
  // Each card has its own.
  assert.equal(swaps.at('other', 'x'), -1);
  assert.equal(swaps.origin('pad'), 'dropped');
  swaps.end('pad');
  assert.equal(swaps.origin('pad'), null);
});

test('the analysis reports its progress, sound by sound, and when it is through', async () => {
  const kept = [];
  const lib = { all: async () => [], put: async (_, r) => { kept.push(r.key); } };
  const seen = [];
  let updates = 0;
  const sc = createScanner({ lib, onUpdate: () => { updates++; }, onProgress: (p) => seen.push(p) });
  const sounds = ['kick', 'snare', 'hatClosed', 'rim'];
  const read = (k) => async () => ({ left: SOUNDS[k](), right: null, rate: 48000 });
  for (const k of sounds) sc.add(k, read(k));
  assert.deepEqual(sc.progress, { done: 0, total: 4 });
  const rec = await sc.want('rim', read('rim'));
  assert.equal(rec.f.length, embed(analyse(SOUNDS.rim())).length);
  while (sc.backlog || sc.progress.total) await new Promise((r) => setTimeout(r, 5));
  assert.deepEqual(seen.map((p) => p.done), [1, 2, 3, 4, 4]);
  assert.ok(seen.every((p) => p.total === 4));
  assert.deepEqual(sc.progress, { done: 0, total: 0 }, 'cleared once through');
  assert.equal(sc.size, 4);
  assert.deepEqual(kept.sort(), sounds.slice().sort());
  assert.ok(updates >= 1);
  // A sound already known is not queued again.
  sc.add('kick', read('kick'));
  assert.deepEqual(sc.progress, { done: 0, total: 0 });
});
