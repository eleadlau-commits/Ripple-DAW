// Shortcuts you choose and the palette's search. node --test app/web/lite/keymap.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { Commands } from './commands.js';
import { normKey, fuzzyScore, rankCommands, overridesOf, cleanOverrides, exportKeys, importKeys, conflictsOf, pushRecent, loadOverrides, saveOverrides, loadRecent, saveRecent, matchedAt, RECENT_MAX, KEYS_STORE } from './keymap.js';

const memory = () => { const m = new Map(); return { getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => m.set(k, String(v)), removeItem: (k) => m.delete(k), m }; };

test('key names are put in one order', () => {
  assert.equal(normKey('shift+ctrl+z'), 'Ctrl+Shift+Z');
  assert.equal(normKey('Alt+Shift+ArrowUp'), 'Alt+Shift+ArrowUp');
  assert.equal(normKey('cmd+k'), 'Ctrl+K');
  assert.equal(normKey('Ctrl++'), 'Ctrl+=');
  assert.equal(normKey('Ctrl+,'), 'Ctrl+,');
  assert.equal(normKey('Hyper+K'), null);
  assert.equal(normKey(''), null);
  assert.equal(normKey(7), null);
});

test('fuzzy matching: letters in order, word starts and runs count most', () => {
  assert.equal(fuzzyScore('xyz', 'Undo'), null);
  assert.ok(fuzzyScore('und', 'Undo') > fuzzyScore('und', 'Fund the band') , 'a word start beats the middle of a word');
  assert.ok(fuzzyScore('sp', 'Split at the playhead') > fuzzyScore('sp', 'Session box up'), 'a run beats scattered letters');
  assert.ok(fuzzyScore('satp', 'Split at the playhead') != null, 'initials of words match');
  assert.ok(fuzzyScore('tl', 'Tempo lane') > fuzzyScore('tl', 'Metronome on or off'), 'word starts beat a letter run inside a word');
  assert.ok(fuzzyScore('mtrnm', 'Metronome on or off') > fuzzyScore('mtrnm', 'Mixer: every track, group, return and the master as channel strips'), 'letters close together beat word starts strewn along a long name');
  assert.deepEqual(matchedAt('pl', 'Split at the playhead'), [13, 14]);
});

const cmds = () => {
  const c = new Commands();
  for (const [id, name, keys] of [['undo', 'Undo', ['Ctrl+Z']], ['split', 'Split at the playhead', ['Ctrl+E']], ['play', 'Play or stop', ['Space']], ['bin', 'Delete the selected clips', ['Delete']], ['device-delete', 'Delete the picked device', ['Delete']], ['mixer', 'Mixer', []]]) c.add({ id, name, keys, run() {} });
  return c;
};

test('the palette ranks by match, recent ones lifted; nothing typed: recent first', () => {
  const c = cmds();
  assert.equal(rankCommands(c.list, 'spl')[0].id, 'split');
  assert.equal(rankCommands(c.list, 'ctrl+z')[0].id, 'undo', 'a key finds its command');
  assert.deepEqual(rankCommands(c.list, 'delete').map((x) => x.id).sort(), ['bin', 'device-delete']);
  assert.equal(rankCommands(c.list, 'delete', { recent: ['device-delete'] })[0].id, 'device-delete');
  assert.deepEqual(rankCommands(c.list, '', { recent: ['mixer', 'split'] }).slice(0, 2).map((x) => x.id), ['mixer', 'split']);
  assert.equal(rankCommands(c.list, 'qqq').length, 0);
  // What can't run now goes after what can.
  assert.equal(rankCommands(c.list, 'del', { available: (x) => x.id !== 'bin' })[0].id, 'device-delete');
});

test('recent: most recent first, no repeats, a dozen at most; kept in storage', () => {
  let r = [];
  for (let i = 0; i < 20; i++) r = pushRecent(r, `c${i}`);
  r = pushRecent(r, 'c15');
  assert.equal(r.length, RECENT_MAX);
  assert.equal(r[0], 'c15');
  assert.equal(r.filter((x) => x === 'c15').length, 1);
  const s = memory();
  saveRecent(r, s);
  assert.deepEqual(loadRecent(s), r);
  s.setItem('ripple-lite:recent-commands', '{bad');
  assert.deepEqual(loadRecent(s), []);
});

test('commands move to other keys, back to their defaults, and the key map follows', () => {
  const c = cmds();
  const press = (key, extra = {}) => ({ key, code: key === ' ' ? 'Space' : '', ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...extra });
  let ran = '';
  c.get('split').run = () => { ran = 'split'; };
  c.setKeys('split', ['Ctrl+Shift+E', 'Alt+S']);
  assert.equal(c.key(press('e', { ctrlKey: true })), false, 'the old key does nothing now');
  assert.equal(c.key(press('S', { altKey: true })), true);
  assert.equal(ran, 'split');
  assert.deepEqual(overridesOf(c.list), { split: ['Ctrl+Shift+E', 'Alt+S'] });
  c.applyOverrides({});
  assert.deepEqual(c.get('split').keys, ['Ctrl+E']);
  assert.deepEqual(overridesOf(c.list), {});
  // Taking every key off is kept too (an empty list differs from the default).
  c.setKeys('undo', []);
  assert.deepEqual(overridesOf(c.list), { undo: [] });
  assert.equal(c.byKey.get('Ctrl+Z'), undefined);
});

test('conflicts: the other commands on a key', () => {
  const c = cmds();
  assert.deepEqual(conflictsOf(c.list, 'play', 'Delete').map((x) => x.id), ['bin', 'device-delete']);
  assert.deepEqual(conflictsOf(c.list, 'bin', 'Delete').map((x) => x.id), ['device-delete']);
  assert.deepEqual(conflictsOf(c.list, 'play', 'Ctrl+Q'), []);
});

test('a command of another registry (the piano roll) is changed there', () => {
  const roll = new Commands();
  roll.add({ id: 'quantize', name: 'Quantise', keys: ['Ctrl+U'], run() {} });
  const c = new Commands();
  c.add({ id: 'roll-quantize', name: 'Piano roll: Quantise', ref: { commands: roll, id: 'quantize' }, run() {} });
  assert.deepEqual(c.get('roll-quantize').keys, ['Ctrl+U']);
  assert.equal(c.byKey.get('Ctrl+U'), undefined, 'its keys work in the roll, not everywhere');
  c.setKeys('roll-quantize', ['Q']);
  assert.equal(roll.byKey.get('Q').id, 'quantize');
  assert.equal(roll.byKey.get('Ctrl+U'), undefined);
  assert.deepEqual(overridesOf(c.list), { 'roll-quantize': ['Q'] });
  c.applyOverrides({});
  assert.equal(roll.byKey.get('Ctrl+U').id, 'quantize');
});

test('saved on this computer; export and import as JSON, unknown commands left out', () => {
  const s = memory();
  saveOverrides({ split: ['Alt+S'] }, s);
  assert.deepEqual(loadOverrides(s), { split: ['Alt+S'] });
  saveOverrides({}, s);
  assert.equal(s.m.has(KEYS_STORE), false, 'nothing kept when nothing changed');
  s.setItem(KEYS_STORE, 'not json');
  assert.deepEqual(loadOverrides(s), {});
  const ids = new Set(['split', 'undo']);
  const text = exportKeys({ split: ['alt+s', 'Alt+S'], undo: [] });
  const { overrides, dropped } = importKeys(text.replace('"undo"', '"gone"'), ids);
  assert.deepEqual(overrides, { split: ['Alt+S'] });
  assert.equal(dropped, 1);
  assert.throws(() => importKeys('{}', ids), /not a Ripple Workspace shortcuts file/);
  assert.throws(() => importKeys('nope', ids), /not JSON/);
  assert.deepEqual(cleanOverrides({ split: ['Bad+K', 'Ctrl+K'], undo: 'Ctrl+Z' }, ids), { split: ['Ctrl+K'] });
});
