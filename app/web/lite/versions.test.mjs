// node --test app/web/lite/versions.test.mjs
// Project versions: a named snapshot of the song, kept with its audio, restored as one step
// that can be undone.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { Song } from './song.js';
import { Autosave, memoryStore, memoryFolder } from './autosave.js';

// An engine that hears nothing (every message dropped).
const quiet = () => new Proxy({ native: false, timing: undefined, pluginAutomation: undefined }, { get: (t, k) => (k in t ? t[k] : () => undefined) });

test('a saved version comes back, and Undo brings back what was there', async () => {
  const song = new Song(quiet());
  song.newSong('Night bus');
  song.files.m1 = { mime: 'audio/wav', data: 'AAAA' };
  M.makeItem(song.world, song.roomId, { kind: 'memo', media: 'm1', mime: 'audio/wav', seconds: 1, takeName: 'Take 1', text: 'Verse', at: 0, lane: 0 });
  await song.change('Volume', (w, r) => L.setTrack(w, r, 0, { gain: 0.5, name: 'Keys' }));
  const autosave = new Autosave({ store: memoryStore(), session: 's1', song, idle: (fn) => fn(), live: async () => new Set() });
  const v = await autosave.saveVersion('Before the chorus');
  assert.ok(v);
  // Change it: another clip, another gain, a new name.
  await song.change('Volume', (w, r) => L.setTrack(w, r, 0, { gain: 0.9 }));
  await song.change('Add', (w, r) => M.makeItem(w, r, { kind: 'memo', media: 'm1', mime: 'audio/wav', seconds: 1, takeName: 'Take 1', text: 'Chorus', at: 4, lane: 1 }));
  assert.equal(song.audioClips().length, 2);
  const back = await autosave.loadVersion(v.id);
  assert.ok(await song.restoreVersion(back));
  assert.equal(song.tracks()[0].gain, 0.5);
  assert.equal(song.audioClips().length, 1);
  assert.equal(song.undos.at(-1).label, 'Restore version "Before the chorus"');
  await song.undo();
  assert.equal(song.tracks()[0].gain, 0.9);
  assert.equal(song.audioClips().length, 2);
  // A version of another song is not restored over this one.
  assert.equal(await song.restoreVersion({ ...back, room: { ...back.room, id: 'elsewhere' } }), null);
});

test('desktop versions are files in the song folder, and survive copying it (V1)', async () => {
  const song = new Song(quiet());
  song.newSong('Night bus');
  song.files.m1 = { mime: 'audio/wav', data: 'UklGRg==' };
  M.makeItem(song.world, song.roomId, { kind: 'memo', media: 'm1', mime: 'audio/wav', seconds: 1, takeName: 'Take 1', text: 'Verse', at: 0, lane: 0 });
  await song.change('Volume', (w, r) => L.setTrack(w, r, 0, { gain: 0.5 }));
  // A version kept in the app's store before this (it moves into the folder).
  const store = memoryStore();
  const before = new Autosave({ store, session: 's0', song, idle: (fn) => fn(), live: async () => new Set(), now: () => 1000 });
  await before.saveVersion('Old one');
  const folder = memoryFolder();
  const autosave = new Autosave({ store, session: 's1', song, idle: (fn) => fn(), live: async () => new Set(), folder: () => folder, now: () => Date.UTC(2026, 11, 11, 14, 32) });
  const v = await autosave.saveVersion('Before the chorus');
  assert.ok(v.id.startsWith('file:'));
  const names = [...folder.files.keys()];
  assert.ok(names.some((n) => n.endsWith('Before the chorus') || n.includes('Before the chorus')), names.join(', '));
  assert.ok(names.includes('m1.media'), 'its recording is in the folder');
  assert.equal((await autosave.versions()).length, 2, 'both versions listed');
  // What was kept is the song as it was then, not as it is changed after.
  await song.change('Volume', (w, r) => L.setTrack(w, r, 0, { gain: 0.3 }));
  await song.restoreVersion(await autosave.loadVersion(v.id));
  assert.equal(song.tracks()[0].gain, 0.5);
  assert.equal((await store.versions()).length, 0, 'the old one moved out of the app');
  assert.equal(names.filter((n) => n.endsWith('.version.json')).length, 2);
  // Copy the folder to another machine: a fresh app (empty store) finds the versions there.
  const copied = memoryFolder(new Map([...folder.files].map(([k, b]) => [k, b.slice()])));
  await song.change('Volume', (w, r) => L.setTrack(w, r, 0, { gain: 0.9 }));
  const elsewhere = new Autosave({ store: memoryStore(), session: 's2', song, idle: (fn) => fn(), live: async () => new Set(), folder: () => copied });
  const list = await elsewhere.versions();
  assert.deepEqual(list.map((x) => x.name), ['Before the chorus', 'Old one']);
  const back = await elsewhere.loadVersion(list[0].id);
  assert.equal(back.files.m1.data, 'UklGRg==', 'with its audio');
  assert.equal(back.files.m1.mime, 'audio/wav');
  assert.ok(await song.restoreVersion(back));
  assert.equal(song.tracks()[0].gain, 0.5);
  // Deleting a version deletes its file; a recording another version plays stays.
  await elsewhere.deleteVersion(list[0].id);
  assert.deepEqual((await elsewhere.versions()).map((x) => x.name), ['Old one']);
  assert.ok(copied.files.has('m1.media'));
  await elsewhere.deleteVersion((await elsewhere.versions())[0].id);
  assert.equal(copied.files.size, 0, 'nothing left behind');
});

test('versions fall back to the app when the song folder cannot be written', async () => {
  const song = new Song(quiet());
  song.newSong('Offline');
  const broken = { list: async () => { throw new Error('no folder'); }, read: async () => null, write: async () => { throw new Error('no'); }, remove: async () => {} };
  const autosave = new Autosave({ store: memoryStore(), session: 's1', song, idle: (fn) => fn(), live: async () => new Set(), folder: () => broken });
  const orig = console.warn; console.warn = () => {};
  try {
    const v = await autosave.saveVersion('Kept anyway');
    assert.ok(v && !v.id.startsWith('file:'));
    assert.deepEqual((await autosave.versions()).map((x) => x.name), ['Kept anyway']);
  } finally { console.warn = orig; }
});
