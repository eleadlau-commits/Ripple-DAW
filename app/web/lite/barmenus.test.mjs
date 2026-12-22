import test from 'node:test';
import assert from 'node:assert/strict';
import { keepsNativeMenu, loopMenuItems, loopChange, loopShown, markerMenuItems } from './barmenus.js';

const el = (tag, type = null, attrs = {}) => ({ tagName: tag, getAttribute: (k) => (k === 'type' ? type : attrs[k] ?? null), closest(sel) { return /input/.test(sel) && tag === 'INPUT' ? this : /textarea/.test(sel) && tag === 'TEXTAREA' ? this : null; } });

test('only text fields keep the web view menu', () => {
  assert.equal(keepsNativeMenu(el('CANVAS')), false);
  assert.equal(keepsNativeMenu(el('IMG')), false);
  assert.equal(keepsNativeMenu(el('INPUT', 'text')), true);
  assert.equal(keepsNativeMenu(el('INPUT', null)), true);
  assert.equal(keepsNativeMenu(el('INPUT', 'checkbox')), false);
  assert.equal(keepsNativeMenu(el('TEXTAREA')), true);
  assert.equal(keepsNativeMenu(null), false);
});

test('the loop menu starts and ends the loop here or at the playhead', () => {
  const loop = { start: 4, end: 8, on: false, punchIn: false, punchOut: false };
  const ids = loopMenuItems({ at: 2, playhead: 6, loop }).filter((i) => !i.sep).map((i) => i.id);
  assert.deepEqual(ids, ['start-here', 'end-here', 'start-playhead', 'end-playhead', 'loop-selection', 'loop-toggle', 'punch-in', 'punch-out']);
  assert.deepEqual(loopChange('start-here', { at: 2, playhead: 6, loop }), { start: 2, end: 8, on: true });
  assert.deepEqual(loopChange('start-playhead', { at: 2, playhead: 6, loop }), { start: 6, end: 8, on: true });
  // Past the end: a new loop of `len` from there.
  assert.deepEqual(loopChange('start-playhead', { at: 2, playhead: 9, loop, len: 4 }), { start: 9, end: 13, on: true });
  assert.deepEqual(loopChange('end-here', { at: 10, playhead: 0, loop }), { start: 4, end: 10, on: true });
  assert.deepEqual(loopChange('end-here', { at: 3, playhead: 0, loop, len: 2 }), { start: 1, end: 3, on: true });
  assert.equal(loopChange('end-playhead', { at: 3, playhead: 0, loop }), null, 'no loop ends at 0');
  assert.deepEqual(loopChange('loop-selection', { at: 0, playhead: 0, loop, sel: { start: 1, end: 2 } }), { start: 1, end: 2, on: true });
  assert.equal(loopChange('loop-selection', { at: 0, playhead: 0, loop, sel: null }), null);
  assert.deepEqual(loopChange('loop-toggle', { loop }), { on: true });
  assert.deepEqual(loopChange('punch-in', { loop }), { punchIn: true });
  assert.equal(loopChange('punch-out', { loop: { start: 0, end: 0 } }), null, 'no brace, no punch');
  assert.ok(loopMenuItems({ at: 0, playhead: 0, loop: { start: 0, end: 0 } }).find((i) => i.id === 'punch-in').disabled);
});

test('the loop bar shows only when it is used', () => {
  assert.equal(loopShown({ start: 0, end: 4, on: true }), true);
  assert.equal(loopShown({ start: 0, end: 4, on: false }), false);
  assert.equal(loopShown({ start: 0, end: 4, on: false, punchIn: true }), true, 'its ends are the punch points');
  assert.equal(loopShown({ start: 0, end: 0, on: true }), false);
});

test('the section strip menu', () => {
  const none = markerMenuItems({});
  assert.ok(none.find((i) => i.id === 'rename').disabled && none.find((i) => i.id === 'delete').disabled);
  const m = markerMenuItems({ mark: { name: 'Verse', t: 2 }, next: 6 });
  assert.equal(m.find((i) => i.id === 'rename').label, 'Rename “Verse”');
  assert.ok(!m.find((i) => i.id === 'loop-section').disabled);
});
