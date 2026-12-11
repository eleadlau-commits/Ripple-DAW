// node --test core/tests/rendermatrix.test.js
// The Export dialog's render matrix: what it keeps with the song, and the ranges it offers.
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

test('the render matrix is kept with the song, made valid', () => {
  assert.deepEqual(L.renderMatrixOf({}), { on: false, ranges: ['song'], sources: ['master'], pattern: '{song} {range} {track}' });
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Song' }, 1000);
  const m = L.setRenderMatrix(w, room.id, { on: 1, ranges: ['loop', 'section:k1', 'nope', 'loop'], sources: ['master', 'stems', 'track:4097', 'track:x'], pattern: '{n} {track}' });
  assert.deepEqual(m, { on: true, ranges: ['loop', 'section:k1'], sources: ['master', 'stems', 'track:4097'], pattern: '{n} {track}' });
  assert.deepEqual(L.renderMatrixOf(M.roomOf(w, room.id)), m, 'saved');
  assert.deepEqual(L.renderMatrixOf({ renderMatrix: { ranges: [], sources: [] } }).ranges, [], 'nothing ticked stays so');
});

test('the ranges: the song, the loop and selection when there are ones, every section to the next', () => {
  const room = { markers: [{ id: 'b', t: 20, name: 'Chorus' }, { id: 'a', t: 4, name: 'Verse' }, { id: 'c', t: 36, name: 'Verse' }, { id: 'd', t: 70, name: 'Past the end' }] };
  const r = L.matrixRanges(room, { end: 60, loop: { start: 8, end: 16 }, selection: null });
  assert.deepEqual(r.map((x) => [x.key, x.name, x.start, x.end]), [
    ['song', 'Song', 0, 60], ['loop', 'Loop', 8, 16],
    ['section:a', 'Verse', 4, 20], ['section:b', 'Chorus', 20, 36], ['section:c', 'Verse 2', 36, 70],
  ]);
  assert.equal(L.matrixRanges({}, { end: 10, loop: { start: 0, end: 0 }, selection: { start: 1, end: 2 } }).map((x) => x.key).join(), 'song,selection');
});
