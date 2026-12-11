// node --test app/web/lite/versions.test.mjs
// Project versions: a named snapshot of the song, kept with its audio, restored as one step
// that can be undone.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { Song } from './song.js';
import { Autosave, memoryStore } from './autosave.js';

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
