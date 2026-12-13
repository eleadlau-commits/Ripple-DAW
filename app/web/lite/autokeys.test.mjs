import test from 'node:test';
import assert from 'node:assert/strict';
import { createAutoKeys } from './autokeys.js';

// M28 referee bug 2: a lane focused in one song must not take keys (or write) in the next.
function setup() {
  const writes = [];
  // Automation edits go through Rust's setAutomation (song.writeAutomation, M29 songtime).
  const song = { replaced: 1, room: { tempo: 120 }, undos: [], writeAutomation: (label) => { writes.push(label); return label; } };
  const track = () => ({ lane: 1, automation: { gain: [[1, 0.5]] }, gain: 0.8 });
  const ui = { auto: true, tracks: [track(), track()], autoKeys: new Map(), autoFocus: null, gridPx: 12 };
  const keys = createAutoKeys({
    ui, song, view: { pps: 100 }, toast: () => {}, autoKey: () => 'gain', selectLane: () => {},
    renderHeads: () => {}, lastKey: () => null, dirty: () => {},
    change: (label) => { writes.push(label); return label; },
  });
  return { song, ui, keys, writes };
}

test('a focus made before the song was replaced is dropped, its pending edit unwritten', () => {
  const { song, ui, keys, writes } = setup();
  keys.focus(1, 2.5);
  assert.deepEqual(keys.shown(), { lane: 1, at: 2.5, sel: null });
  ui.autoFocus.points = [[1, 0.5], [2.5, 0.9]]; // an edit pending
  ui.autoFocus.base = [[1, 0.5]];
  song.replaced++; // another song opened, a template, a version restored
  ui.tracks = [ui.tracks[0], ui.tracks[1]]; // the new song has a track on that lane too
  assert.equal(keys.shown(), null);
  assert.equal(ui.autoFocus, null);
  assert.equal(keys.commit(), null);
  keys.blur();
  assert.deepEqual(writes, [], 'nothing written onto the new song');
  const enter = keys.commands.find((c) => c.id === 'auto-key-enter');
  assert.equal(enter.when(), false, 'Enter is not the lane\'s any more');
});

test('a stale focus is dropped even when only commit() is called from outside', () => {
  const { song, ui, keys, writes } = setup();
  keys.focus(1, 2.5);
  ui.autoFocus.points = [[2.5, 0.9]];
  ui.autoFocus.base = [];
  song.replaced++;
  assert.equal(keys.commit(), null);
  assert.equal(ui.autoFocus, null);
  assert.deepEqual(writes, []);
});

test('in the same song, blur commits the pending edit', () => {
  const { ui, keys, writes } = setup();
  keys.focus(1, 2.5);
  ui.autoFocus.points = [[2.5, 0.9]];
  ui.autoFocus.base = [];
  keys.blur();
  assert.deepEqual(writes, ['Edit automation point']);
});
