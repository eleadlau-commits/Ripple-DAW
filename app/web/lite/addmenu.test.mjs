// The "+" popover's rules (addmenu.js) and the splitter's (splitter.js).
import test from 'node:test';
import assert from 'node:assert/strict';
import '../../../core/devices/index.js';
import * as L from '../../../core/lite.js';
import { AUDIO_CATEGORIES, audioCategory, categoriesOf, inCategory, filterEntries, pushRecent, readRecents, RECENT_MAX, moveIndex, placePopover } from './addmenu.js';
import { clampHeight, readHeights, MIN, KEEP } from './splitter.js';
import { truncated } from './fulltitle.js';

test('every audio effect and the rack has a category, once', () => {
  for (const k of [...L.AUDIO_KINDS, 'rack']) assert.notEqual(audioCategory(k), 'Other', `${k} (${L.DEVICE_KINDS[k].name}) needs a category in addmenu.js`);
  const listed = AUDIO_CATEGORIES.flatMap(([, ks]) => ks);
  assert.equal(new Set(listed).size, listed.length, 'no kind in two categories');
  for (const k of listed) assert.ok(k === 'rack' || L.AUDIO_KINDS.includes(k), `${k} is an audio effect`);
});

const entries = [...L.AUDIO_KINDS, 'rack'].map((k) => ({ key: k, name: L.DEVICE_KINDS[k].name, category: audioCategory(k) }));

test('typing filters: a name that starts with it first', () => {
  assert.equal(filterEntries(entries, 'rev')[0].key, 'reverb');
  assert.ok(filterEntries(entries, 'rev').some((e) => e.key === 'hybrid'), 'Hybrid Reverb, by a word');
  assert.equal(filterEntries(entries, 'REV')[0].key, 'reverb', 'case is ignored');
  assert.equal(filterEntries(entries, 'eq 8').length, 0);
  assert.equal(filterEntries(entries, 'eq eight')[0].key, 'eq8');
  assert.equal(filterEntries(entries, 'comp')[0].key, 'comp');
  assert.ok(filterEntries(entries, 'dynamics').some((e) => e.key === 'limiter'), 'a category name finds its devices');
  assert.deepEqual(filterEntries(entries, 'zzzz'), []);
  assert.equal(filterEntries(entries, '  ').length, entries.length);
});

test('categories are listed in order, their devices by name', () => {
  const cats = categoriesOf([...entries, { key: 'synth', name: 'Synth', category: 'Instruments' }, { key: 'midiArp', name: 'Arpeggiator', category: 'MIDI effects' }]);
  assert.equal(cats[0], 'Instruments');
  assert.equal(cats[1], 'Dynamics');
  assert.equal(cats.at(-1), 'MIDI effects');
  const dyn = inCategory(entries, 'Dynamics').map((e) => e.name);
  assert.deepEqual(dyn, [...dyn].sort((a, b) => a.localeCompare(b)));
});

test('recent devices: newest first, no repeats, a few', () => {
  let r = [];
  for (const k of ['reverb', 'delay', 'reverb', 'comp']) r = pushRecent(r, k);
  assert.deepEqual(r, ['comp', 'reverb', 'delay']);
  for (let i = 0; i < 10; i++) r = pushRecent(r, `k${i}`);
  assert.equal(r.length, RECENT_MAX);
  assert.deepEqual(readRecents('not json'), []);
  assert.deepEqual(readRecents('{"a":1}'), []);
  assert.deepEqual(readRecents('["a",3,"b"]'), ['a', 'b']);
});

test('the arrow keys wrap through the list', () => {
  assert.equal(moveIndex(-1, 'ArrowDown', 3), 0);
  assert.equal(moveIndex(2, 'ArrowDown', 3), 0);
  assert.equal(moveIndex(0, 'ArrowUp', 3), 2);
  assert.equal(moveIndex(-1, 'ArrowUp', 3), 2);
  assert.equal(moveIndex(1, 'End', 3), 2);
  assert.equal(moveIndex(1, 'Home', 3), 0);
  assert.equal(moveIndex(0, 'ArrowDown', 0), -1);
});

test('the popover sits above the "+" in the bottom panel, on screen', () => {
  const p = placePopover({ left: 1500, top: 800, bottom: 830 }, 440, 460, 1600, 900);
  assert.ok(p.left + 440 <= 1600 - 8, 'pulled back from the right edge');
  assert.equal(p.maxHeight, 460);
  assert.equal(p.top, 800 - 4 - 460);
  const low = placePopover({ left: 10, top: 400, bottom: 430 }, 440, 460, 1366, 768);
  assert.ok(low.top >= 8 && low.top + low.maxHeight <= 400 && low.maxHeight < 460, 'shorter, still above');
  const top = placePopover({ left: 10, top: 60, bottom: 90 }, 440, 460, 1366, 768);
  assert.equal(top.top, 94, 'below when there is more room there');
  assert.ok(top.top + top.maxHeight <= 768);
});

test('the splitter keeps the panel and the timeline usable', () => {
  assert.equal(clampHeight(50, 900), MIN);
  assert.equal(clampHeight(300, 900), 300);
  assert.equal(clampHeight(5000, 900, 52), 900 - 52 - KEEP);
  assert.equal(clampHeight(400, 200), MIN, 'a tiny window still gets the smallest panel');
  assert.equal(clampHeight('x', 900), MIN);
  assert.deepEqual(readHeights('{"devices":260.4,"roll":30,"other":5}'), { devices: 260 });
  assert.deepEqual(readHeights('nope'), {});
  assert.deepEqual(readHeights(null), {});
});

test('a label is cut short when its text is wider than its box', () => {
  assert.ok(truncated(120, 80));
  assert.ok(!truncated(80, 80));
  assert.ok(!truncated(81, 80), 'a pixel of rounding is not');
});
