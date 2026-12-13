// node --test app/web/lite/quietedits.test.mjs
// The page's song is a read-only mirror of Rust's (M31, songstore.js): every edit is a Rust
// command; an edit made on the mirror outside one fails loudly where it is made (strict, as
// every test runs), and leaves Rust's song and its history as they were. What the song keeps
// without asking (a plug-in's settings read back, a tempo followed, the render matrix) is a
// quiet command: no step, and the steps before it still apply. When Rust can't take a step
// back, the person is told.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { Song } from './song.js';

const quiet = () => new Proxy({ native: false, timing: undefined, pluginAutomation: undefined }, { get: (t, k) => (k in t ? t[k] : () => undefined) });

function inStep(song, what) {
  const copy = JSON.stringify({ room: song.room, items: song.world.items, links: song.world.links, comments: song.world.comments });
  assert.equal(copy, song.store.rs.snapshot(), `${what}: the page's copy is Rust's song`);
  const h = song.store.history();
  assert.deepEqual([song.undos.length, song.redos.length], [h.undo, h.redo], `${what}: the page's steps are Rust's`);
}

test('the mirror refuses every edit made on it, where it is made', async () => {
  const song = new Song(quiet());
  song.newSong('Mirror');
  await song.setTrack('Name', 0, { name: 'Keys' });
  await song.command('Words', { cmd: 'makeItem', fields: { kind: 'words', text: 'one' } });
  const was = song.store.rs.snapshot();
  assert.ok(song.store.strict, 'tests run strict');
  const read = /read-only|frozen|not extensible|Cannot (assign|add|delete)/;
  assert.throws(() => { song.room.title = 'x'; }, read, 'a room field');
  assert.throws(() => { delete song.room.ruler; }, read, 'a room field taken away');
  assert.throws(() => { song.room.tracks[0].color = '#123456'; }, read, 'a track');
  assert.throws(() => { song.room.tracks.push({ lane: 3 }); }, read, 'a room list');
  assert.throws(() => { song.world.items.splice(0, 1); }, read, 'the items');
  assert.throws(() => { song.world.items[0].text = 'two'; }, read, 'an item');
  assert.throws(() => { song.world.items = []; }, read, 'the world');
  assert.throws(() => L.setTrack(song.world, song.roomId, 1, { gain: 0.5 }), read, 'a lite.js edit of the mirror');
  assert.throws(() => M.makeItem(song.world, song.roomId, { kind: 'words', text: 'x' }), read, 'a model.js edit of the mirror');
  // Inside a change (which takes Rust commands): refused, and the step taken back whole.
  await assert.rejects(song.change('JS', (w, r) => { song.rust({ cmd: 'updateRoom', changes: { title: 'Half' } }); L.setTrack(w, r, 1, { gain: 0.5 }); }), read);
  assert.throws(() => song.live('Knob', (w, r) => L.setTrack(w, r, 1, { gain: 0.5 })), /Rust command/);
  assert.equal(song.store.rs.snapshot(), was, 'Rust\'s song as it was');
  inStep(song, 'refused');
  assert.deepEqual(song.undos.map((s) => s.label), ['Name', 'Words']);
});

test('quiet commands make no step, and every step before them still takes back exactly', async () => {
  const song = new Song(quiet());
  song.newSong('Quiet');
  const plain = song.save().text;
  await song.setTrack('Name', 0, { name: 'Keys' });
  await song.command('Words', { cmd: 'makeItem', fields: { kind: 'words', text: 'one' } });
  song.quiet({ cmd: 'setRenderMatrix', matrix: { on: true, ranges: ['loop'], sources: ['stems'] } });
  song.quiet({ cmd: 'setAraArchives', list: [{ factory: 'com.x', file: 'x.araarchive' }] });
  assert.ok(song.followTempo(97));
  assert.deepEqual(song.undos.map((s) => s.label), ['Name', 'Words'], 'no steps of their own');
  inStep(song, 'quiet');
  assert.equal(L.renderMatrixOf(song.room).on, true);
  assert.equal(L.araArchivesOf(song.room)[0].factory, 'com.x');
  for (let i = 0; i < 2; i++) assert.ok(await song.undo(), `undo ${i}`);
  inStep(song, 'undone');
  // The steps are gone; what was kept quietly stays.
  const back = JSON.parse(song.save().text), was = JSON.parse(plain);
  assert.equal(back.room.tempo.bpm, 97);
  assert.deepEqual(back.items, was.items);
  for (let i = 0; i < 2; i++) assert.ok(await song.redo(), `redo ${i}`);
  inStep(song, 'redone');
});

test('a live gesture is one step; an edit of it on a frozen track is taken back alone', async () => {
  const song = new Song(quiet());
  song.newSong('Live');
  await song.command('Saturator', { cmd: 'insertDevice', lane: 1, kind: 'saturator' });
  await song.setFrozen('Freeze', 1, { media: 'm-f', at: 0, len: 2 });
  let told = null;
  song.onFrozenEdit = (lane) => { told = lane; };
  const steps = song.undos.length;
  for (let i = 1; i <= 5; i++) song.live('MIDI: Volume', { cmd: 'setStaticValue', lane: 0, key: 'gain', value: i / 10 }, null, true);
  song.live('MIDI: Drive', { cmd: 'setStaticValue', lane: 1, key: 'saturatorDrive', value: 20 });
  assert.equal(told, 1, 'the frozen track\'s device refused');
  song.live('MIDI: Volume', { cmd: 'setMaster', changes: { crossfader: 0.5 } });
  song.settle();
  assert.equal(song.undos.length, steps + 1, 'one step');
  assert.equal(song.tracks()[0].gain, 0.5);
  assert.equal(L.masterOf(song.room).crossfader, 0.5);
  inStep(song, 'settled');
  await song.undo();
  assert.equal(song.tracks()[0].gain, 1);
  assert.equal(L.masterOf(song.room).crossfader, 0);
  inStep(song, 'undone');
});

test('a history Rust drops is said and counted', async () => {
  const song = new Song(quiet());
  song.newSong('Lost');
  await song.setTrack('Name', 0, { name: 'Keys' });
  let told = 0;
  song.onHistoryReset = () => { told++; };
  song.store.undo = () => null; // Rust refused: the step no longer applies
  assert.equal(await song.undo(), null);
  assert.equal(told, 1);
  assert.equal(song.historyResets, 1);
  assert.deepEqual([song.undos.length, song.redos.length], [0, 0]);
});
