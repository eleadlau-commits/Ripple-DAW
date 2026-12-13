// node --test app/web/lite/quietedits.test.mjs
// M28 referee bug 6: an edit made outside any step (a plug-in's settings read back) that moved
// entries of a list used to drop the whole undo history silently. Now it becomes a step of its
// own and the history is kept; and when Rust can't take a step back, the person is told.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { Song, QUIET_STEP } from './song.js';

const quiet = () => new Proxy({ native: false, timing: undefined, pluginAutomation: undefined }, { get: (t, k) => (k in t ? t[k] : () => undefined) });

function inStep(song, what) {
  const copy = JSON.stringify({ room: song.room, items: song.world.items, links: song.world.links, comments: song.world.comments });
  assert.equal(copy, song.store.rs.snapshot(), `${what}: the page's copy is Rust's song`);
  const h = song.store.history();
  assert.deepEqual([song.undos.length, song.redos.length], [h.undo, h.redo], `${what}: the page's steps are Rust's`);
}

test('an edit outside any step that moves a list keeps the history, as a step of its own', async () => {
  const song = new Song(quiet());
  song.newSong('Quiet');
  const plain = song.save().text;
  await song.change('Name', (w, r) => L.setTrack(w, r, 0, { name: 'Keys' }));
  await song.change('Words', (w, r) => M.makeItem(w, r, { kind: 'words', text: 'one' }));
  await song.change('More', (w, r) => M.makeItem(w, r, { kind: 'words', text: 'two' }));
  assert.equal(song.undos.length, 3);
  // Outside any step: an item taken out of the middle of the list (entries move).
  const gone = song.world.items.findIndex((i) => i.text === 'one');
  song.world.items.splice(gone, 1);
  assert.equal(song.keepQuiet(), true);
  assert.deepEqual(song.undos.map((s) => s.label), ['Name', 'Words', 'More', QUIET_STEP], 'the history is kept');
  inStep(song, 'kept');
  // Every step still takes back exactly.
  for (let i = 0; i < 4; i++) assert.ok(await song.undo(), `undo ${i}`);
  inStep(song, 'undone');
  const back = JSON.parse(song.save().text), was = JSON.parse(plain);
  delete back.saved; delete was.saved;
  assert.deepEqual(back, was, 'all the way back');
  for (let i = 0; i < 4; i++) assert.ok(await song.redo(), `redo ${i}`);
  inStep(song, 'redone');
  assert.deepEqual(song.world.items.map((i) => i.text), ['two']);
});

test('with no history yet, an edit outside any step that moves a list makes no step', async () => {
  const song = new Song(quiet());
  song.newSong('Quiet');
  M.makeItem(song.world, song.roomId, { kind: 'words', text: 'one' });
  assert.equal(song.keepQuiet(), true);
  assert.equal(song.undos.length, 0);
  inStep(song, 'no history');
});

test('an edit outside any step that only sets a field stays out of the history', async () => {
  const song = new Song(quiet());
  song.newSong('Quiet');
  await song.change('Name', (w, r) => L.setTrack(w, r, 0, { name: 'Keys' }));
  song.room.tracks[0].color = '#123456';
  assert.equal(song.keepQuiet(), true);
  assert.deepEqual(song.undos.map((s) => s.label), ['Name']);
  inStep(song, 'quiet');
});

test('a history Rust drops is said and counted', async () => {
  const song = new Song(quiet());
  song.newSong('Lost');
  await song.change('Name', (w, r) => L.setTrack(w, r, 0, { name: 'Keys' }));
  let told = 0;
  song.onHistoryReset = () => { told++; };
  song.store.undo = () => null; // Rust refused: the step no longer applies
  assert.equal(await song.undo(), null);
  assert.equal(told, 1);
  assert.equal(song.historyResets, 1);
  assert.deepEqual([song.undos.length, song.redos.length], [0, 0]);
});
