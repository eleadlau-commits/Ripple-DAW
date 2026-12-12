// The top bar that fits and the Bin that shows when it has something (layout.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { plan, binShown, GIVE_WAY, LABELS, SPARE } from './layout.js';

const items = (saves, hidden = []) => saves.map(([id, save, menu = true]) => ({ id, save, menu, hidden: hidden.includes(id) }));
const bar = items([['logo', 60, false], ['a', 40], ['b', 40], ['c', 80]]);

test('nothing gives way while the bar fits', () => {
  assert.deepEqual([...plan(bar, 900, 1000, 40)], []);
  assert.deepEqual([...plan(bar, 1000, 1000, 40)], []);
});

test('controls give way in order until the bar fits, the "⋯" button counted', () => {
  // The logo's 60 is enough, and it needs no menu.
  assert.deepEqual([...plan(bar, 1050, 1000, 40)], ['logo']);
  // 1100 - 60 - 40 = 1000, but the menu's button needs 40 more: b goes too.
  assert.deepEqual([...plan(bar, 1100, 1000, 40)], ['logo', 'a', 'b']);
  assert.deepEqual([...plan(bar, 5000, 1000, 40)], ['logo', 'a', 'b', 'c']);
});

test('what is not shown frees nothing and is skipped', () => {
  const some = items([['logo', 60, false], ['link', 0], ['a', 40]]);
  assert.deepEqual([...plan(some, 1100, 1000, 0)], ['logo', 'a']);
});

test('the last to go comes back first, once it fits again', () => {
  const was = items([['logo', 60, false], ['a', 40], ['b', 40], ['c', 80]], ['logo', 'a', 'b']);
  // The bar as it stands needs 900 of 1000: b (40) and a (40) come back, the menu's button with
  // them gone; the logo (60) doesn't fit.
  assert.deepEqual([...plan(was, 900, 1000, 40)], ['logo']);
  // Room for all.
  assert.deepEqual([...plan(was, 800, 1000, 40)], []);
  // No room for any: the same.
  assert.deepEqual([...plan(was, 959, 1000, 40)].sort(), ['a', 'b', 'logo']);
});

test('a control comes back only with a little to spare, so it never flaps', () => {
  const was = items([['logo', 57, false], ['a', 40]], ['logo']);
  assert.deepEqual([...plan(was, 1000 - 57, 1000, 40)], ['logo'], 'an exact fit stays put');
  assert.deepEqual([...plan(was, 1000 - 57 - SPARE, 1000, 40)], [], 'with room to spare it comes back');
});

test('a plan is stable: planning its own result changes nothing', () => {
  for (const need of [900, 1020, 1060, 1100, 1180, 1300]) {
    const first = plan(bar, need, 1000, 40);
    const saved = bar.filter((i) => first.has(i.id)).reduce((s, i) => s + i.save, 0);
    const again = plan(items(bar.map((i) => [i.id, i.save, i.menu]), [...first]), need - saved, 1000, 40);
    assert.deepEqual([...again].sort(), [...first].sort(), `need ${need}`);
  }
});

test('every control that can give way has a label in the menu', () => {
  for (const id of GIVE_WAY) if (id !== 'logo') assert.ok(LABELS[id], id);
  // The controls a new user needs first never give way.
  for (const id of ['play', 'rec', 'open', 'save', 'export', 'help-btn', 'browser-btn', 'session-btn', 'mixer-btn', 'palette-btn', 'master-vol']) assert.ok(!GIVE_WAY.includes(id), id);
});

test('the Bin shows when it holds something, after a hand-off from Flowstate, or when asked', () => {
  assert.equal(binShown(), false);
  assert.equal(binShown({ items: 0 }), false);
  assert.equal(binShown({ items: 2 }), true);
  assert.equal(binShown({ handoff: true }), true);
  assert.equal(binShown({ choice: 'show' }), true);
  assert.equal(binShown({ items: 3, choice: 'hide' }), false);
});
