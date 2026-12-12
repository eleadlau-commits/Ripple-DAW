import { test } from 'node:test';
import assert from 'node:assert/strict';
import { COLLECTIONS, normTag, markOf, toggleColor, addTag, removeTag, allTags, parseQuery, matches, filterIds, isBlank } from './tags.js';

test('tags are kept in one spelling', () => {
  assert.equal(normTag('  #Warm Pads! '), 'warm-pads');
  assert.equal(normTag('###'), '');
  assert.equal(normTag('Bässe'), 'bässe');
  assert.equal(normTag('x'.repeat(50)).length, 32);
});

test('collections toggle with 1 to 7, 0 clears them, and records stay valid', () => {
  assert.equal(COLLECTIONS.length, 7);
  let r = markOf(null, 'fp-Bass');
  assert.ok(isBlank(r));
  r = toggleColor(r, 3);
  r = toggleColor(r, 1);
  assert.deepEqual(r.colors, [1, 3]);
  r = toggleColor(r, 3);
  assert.deepEqual(r.colors, [1]);
  assert.deepEqual(toggleColor(r, 0).colors, []);
  assert.deepEqual(markOf({ key: 'a', colors: [9, 2, 2, '4'], tags: ['B', 'a', 'a', ''] }), { key: 'a', colors: [2, 4], tags: ['a', 'b'] });
});

test('tags are added once, removed, and counted across the library', () => {
  let a = addTag(markOf(null, 'a'), 'Warm');
  a = addTag(a, 'warm');
  a = addTag(a, 'bass');
  assert.deepEqual(a.tags, ['bass', 'warm']);
  const b = addTag(markOf(null, 'b'), 'warm');
  assert.deepEqual(removeTag(a, '#Bass').tags, ['warm']);
  const marks = new Map([['a', a], ['b', b]]);
  assert.deepEqual(allTags(marks), [{ tag: 'warm', count: 2 }, { tag: 'bass', count: 1 }]);
});

test('a search with #tags filters by them; collections filter too', () => {
  assert.deepEqual(parseQuery('pad #Warm #dark  soft'), { text: 'pad soft', tags: ['warm', 'dark'] });
  assert.deepEqual(parseQuery('#'), { text: '#', tags: [] });
  const marks = new Map([
    ['a', markOf({ key: 'a', tags: ['warm', 'dark'], colors: [1] })],
    ['b', markOf({ key: 'b', tags: ['warm'], colors: [2] })],
  ]);
  assert.ok(matches(marks.get('a'), { tags: ['warm', 'dark'] }));
  assert.ok(!matches(marks.get('b'), { tags: ['warm', 'dark'] }));
  assert.ok(!matches(undefined, { tags: ['warm'] }));
  assert.deepEqual(filterIds(['c', 'b', 'a'], marks, { tags: ['warm'] }), ['b', 'a']);
  assert.deepEqual(filterIds(['c', 'b', 'a'], marks, { color: 1 }), ['a']);
});

test('tag filters: any within a group, every group', async () => {
  const { TAG_GROUPS, groupOf, passesFilters, filterCounts } = await import('./tags.js');
  assert.equal(groupOf('kick'), 'type');
  assert.equal(groupOf('loop'), 'form');
  assert.equal(groupOf('warm'), 'character');
  assert.equal(groupOf('mine'), null);
  assert.ok(TAG_GROUPS.every((g) => g.tags.length));
  const kick = ['one-shot', 'kick'], loop = ['loop', 'drums'], bass = ['one-shot', 'bass', 'warm'];
  assert.ok(passesFilters(kick, []));
  assert.ok(passesFilters(kick, ['kick', 'snare']), 'kick or snare');
  assert.ok(!passesFilters(loop, ['kick', 'snare']));
  assert.ok(passesFilters(bass, new Set(['bass', 'one-shot'])), 'a bass and a one-shot');
  assert.ok(!passesFilters(bass, ['bass', 'loop']));
  assert.ok(!passesFilters(kick, ['bass', 'warm']));
  assert.ok(passesFilters(['mine', 'kick'], ['mine']), 'your own tags filter too');
  const counts = filterCounts([kick, loop, bass], ['one-shot']);
  assert.equal(counts.get('kick'), 1);
  assert.equal(counts.get('drums'), 0, 'a loop is not a one-shot');
  assert.equal(counts.get('loop'), 1, 'its own group does not narrow it');
});
