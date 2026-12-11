// The browser's tree, keys, search and virtual list. node --test app/web/lite/browser-index.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { Tree, visibleRows, navigate, buildIndex, search, windowOf, scrollTo, isFolder } from './browser-index.js';

function sample() {
  const t = new Tree();
  t.add({ id: 'sounds', name: 'Sounds', parent: null, children: [] });
  t.add({ id: 'synth', name: 'Synth', parent: 'sounds', children: [] });
  t.add({ id: 'bass', name: 'Bass', parent: 'synth' });
  t.add({ id: 'pad', name: 'Pad', parent: 'synth' });
  t.add({ id: 'drums', name: 'Drum Rack', parent: 'sounds', children: [] });
  t.add({ id: 'kit', name: 'Ripple Kit', parent: 'drums' });
  t.add({ id: 'samples', name: 'Samples', parent: null, children: [] });
  t.add({ id: 'kick', name: 'Kick', parent: 'samples' });
  t.add({ id: 'bassloop', name: 'Deep Bassline 120', parent: 'samples' });
  return t;
}

test('rows show open folders\' children, depth first', () => {
  const t = sample();
  assert.deepEqual(visibleRows(t, null, new Set()).map((r) => r.id), ['sounds', 'samples']);
  const open = new Set(['sounds', 'synth']);
  assert.deepEqual(visibleRows(t, null, open).map((r) => [r.id, r.depth]), [['sounds', 0], ['synth', 1], ['bass', 2], ['pad', 2], ['drums', 1], ['samples', 0]]);
  assert.deepEqual(visibleRows(t, 'sounds', new Set()).map((r) => r.id), ['synth', 'drums']);
  assert.deepEqual(t.path('bass').map((n) => n.id), ['sounds', 'synth']);
});

test('arrow keys move, open and close as in Ableton', () => {
  const t = sample();
  const open = new Set(['sounds']);
  let rows = visibleRows(t, null, open); // sounds, synth, drums, samples
  assert.deepEqual(navigate(t, rows, 1, 'ArrowRight', open), { index: 1, open: 'synth' });
  open.add('synth');
  rows = visibleRows(t, null, open); // sounds, synth, bass, pad, drums, samples
  assert.deepEqual(navigate(t, rows, 1, 'ArrowRight', open), { index: 2 }, 'into an open folder');
  assert.deepEqual(navigate(t, rows, 2, 'ArrowRight', open), { index: 2 }, 'a preset stays');
  assert.deepEqual(navigate(t, rows, 3, 'ArrowLeft', open), { index: 1 }, 'out to its folder');
  assert.deepEqual(navigate(t, rows, 1, 'ArrowLeft', open), { index: 1, close: 'synth' });
  assert.deepEqual(navigate(t, rows, 0, 'ArrowUp', open), { index: 0 });
  assert.deepEqual(navigate(t, rows, 5, 'ArrowDown', open), { index: 5 });
  assert.deepEqual(navigate(t, rows, 2, 'ArrowDown', open), { index: 3 });
  assert.equal(navigate(t, rows, 2, 'x', open), null);
  assert.ok(isFolder({ lazy: true }) && !isFolder({}));
});

test('search: every word, best matches first, folders count', () => {
  const t = sample();
  const index = buildIndex(t);
  assert.deepEqual(search(index, 'bass'), ['bass', 'bassloop']);
  assert.deepEqual(search(index, 'BASS 120'), ['bassloop']);
  assert.deepEqual(search(index, 'synth pad'), ['pad'], 'a folder\'s name narrows');
  assert.deepEqual(search(index, 'kit'), ['kit']);
  assert.deepEqual(search(index, '  '), []);
  assert.deepEqual(search(index, 'zzz'), []);
  assert.equal(search(index, 'a', 2).length, 2);
});

test('search is fast with thousands of entries', () => {
  const t = new Tree();
  t.add({ id: 'p', name: 'Place', parent: null, children: [] });
  const words = ['kick', 'snare', 'bass', 'pad', 'vox', 'loop', 'fx', 'hat'];
  for (let f = 0; f < 50; f++) {
    t.add({ id: `f${f}`, name: `Folder ${f}`, parent: 'p', children: [] });
    for (let i = 0; i < 400; i++) t.add({ id: `s${f}-${i}`, name: `${words[i % 8]} ${words[(i * 3 + f) % 8]} ${i} take.wav`, parent: `f${f}` });
  }
  const t0 = performance.now();
  const index = buildIndex(t);
  const built = performance.now() - t0;
  assert.equal(index.ids.length, 20051);
  const t1 = performance.now();
  for (const q of ['b', 'ba', 'bas', 'bass', 'bass l', 'bass lo', 'bass loop']) search(index, q);
  const per = (performance.now() - t1) / 7;
  assert.ok(built < 1500, `index built in ${built.toFixed(0)} ms`);
  assert.ok(per < 60, `a keystroke's search took ${per.toFixed(1)} ms`);
  assert.ok(search(index, 'bass loop').length > 0);
});

test('the virtual list shows only the rows in view', () => {
  assert.deepEqual(windowOf(10000, 22, 0, 440, 5), [0, 25]);
  assert.deepEqual(windowOf(10000, 22, 2200, 440, 5), [95, 125]);
  assert.deepEqual(windowOf(3, 22, 0, 440), [0, 3]);
  assert.equal(scrollTo(0, 22, 100, 440), 0);
  assert.equal(scrollTo(30, 22, 0, 440), 31 * 22 - 440);
  assert.equal(scrollTo(10, 22, 0, 440), 0);
});

test('a folder is cleared and refilled; nodes go with their children', () => {
  const t = sample();
  t.clear('synth');
  assert.equal(t.get('bass'), null);
  assert.deepEqual(t.get('synth').children, []);
  t.remove('drums');
  assert.equal(t.get('kit'), null);
  assert.deepEqual(t.get('sounds').children, ['synth']);
});
