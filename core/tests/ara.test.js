import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

// ARA plug-ins' edits: archives in the song's ARA folder, referenced from room.ara.

test('the song keeps one ARA archive per factory, as plain file names', () => {
  const room = {
    ara: [
      { factory: 'com.celemony.ara.melodyne', name: 'Melodyne', archive: 'com.celemony.ara.melodyne.archive.6', file: 'com.celemony-1a2b3c4d.araarchive' },
      { factory: 'com.celemony.ara.melodyne', name: 'Again', file: 'x.araarchive' }, // the same factory twice
      { factory: 'x', file: '../escape.araarchive' }, // out of the folder
      { factory: 'y', file: '..' },
      { factory: '', file: 'no-factory.araarchive' },
      'junk',
      { factory: 'org.ripple.testara', file: 'org.ripple.testara-00000001.araarchive' },
    ],
  };
  assert.deepEqual(L.araArchivesOf(room), [
    { factory: 'com.celemony.ara.melodyne', name: 'Melodyne', archive: 'com.celemony.ara.melodyne.archive.6', file: 'com.celemony-1a2b3c4d.araarchive' },
    { factory: 'org.ripple.testara', name: 'org.ripple.testara', archive: '', file: 'org.ripple.testara-00000001.araarchive' },
  ]);
  assert.deepEqual(L.araArchivesOf({}), []);
  assert.deepEqual(L.araArchivesOf({ ara: 'no' }), []);
});

test('setting the archives changes the room only when they change, and none removes the field', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Song' }, 1000);
  const list = [{ factory: 'f', name: 'Tune', archive: 'f.1', file: 'f-00000001.araarchive' }];
  assert.deepEqual(L.setAraArchives(w, room.id, list), list);
  assert.deepEqual(M.roomOf(w, room.id).ara, list);
  assert.equal(L.setAraArchives(w, room.id, list), null, 'the same again: nothing to do');
  assert.deepEqual(L.setAraArchives(w, room.id, []), []);
  assert.ok(!('ara' in M.roomOf(w, room.id)), 'no archives: no field');
});

test('an archive file is named by its factory and its bytes', () => {
  const a = L.araFileName('com.celemony.ara.melodyne', new Uint8Array([1, 2, 3]));
  assert.match(a, /^com\.celemony\.ara\.melodyne-[0-9a-f]{8}\.araarchive$/);
  assert.equal(L.araFileName('com.celemony.ara.melodyne', new Uint8Array([1, 2, 3])), a, 'the same edits, the same file');
  assert.ok(L.araFileName('com.celemony.ara.melodyne', new Uint8Array([1, 2, 4])) !== a);
  assert.match(L.araFileName('a/b:c', new Uint8Array()), /^a_b_c-811c9dc5\.araarchive$/);
});

test('a clip says what of its recording it plays, in the recording\'s seconds', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Song' }, 1000);
  const item = M.makeItem(w, room.id, { kind: 'memo', text: 'Vox', at: 4, lane: 0, media: 'm1', mime: 'audio/wav', seconds: 10 }, 2000);
  M.updateItem(w, item.id, { trim: { start: 1, end: 3.5 } });
  const [c] = L.clipsOf(w, room.id);
  assert.deepEqual(c.src, [1, 3.5]);
  assert.equal(c.at, 4);
  assert.equal(c.len, 2.5);
});
