// Control surface Custom Layouts (core/surface.js). node --test core/tests/surface.test.js
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import * as B from '../bundle.js';

test('a Custom Layout is 64 pads of notes, kept with the song', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Pads' }, 1000);
  assert.deepEqual(L.surfaceLayoutsOf(room), []);
  const pads = L.padsFromRows([[60, 62, 64], [], [36]]);
  assert.equal(pads.length, 64);
  assert.equal(pads[2], 64);
  assert.equal(pads[16], 36);
  assert.equal(pads[3], null);
  const a = L.addSurfaceLayout(w, room.id, { name: 'Chords', pads }, 2000);
  assert.equal(a.name, 'Chords');
  assert.deepEqual(L.surfaceLayoutsOf(M.roomOf(w, room.id))[0].pads, pads);
  // One pad, a name; nonsense is made valid.
  L.updateSurfaceLayout(w, room.id, a.id, { pad: 3, note: 65 });
  L.updateSurfaceLayout(w, room.id, a.id, { pad: 0, note: 300 });
  L.updateSurfaceLayout(w, room.id, a.id, { pad: 1, note: null });
  L.updateSurfaceLayout(w, room.id, a.id, { name: 'Keys' });
  const got = L.surfaceLayoutsOf(M.roomOf(w, room.id))[0];
  assert.deepEqual(got.pads.slice(0, 4), [127, null, 64, 65]);
  assert.equal(got.name, 'Keys');
  assert.equal(L.surfaceLayoutOf({ pads: 'x' }).pads.every((p) => p === null), true);
  assert.equal(L.surfaceLayoutOf(null), null);
  // Saved and opened again: the same layout.
  const b2 = L.addSurfaceLayout(w, room.id, { name: 'Empty' }, 3000);
  assert.ok(b2);
  const b = B.unpack(B.pack({ room: M.roomOf(w, room.id), items: [], links: [], comments: [] }, {}));
  const back = M.mend({ format: 2, rooms: [b.room], items: [], links: [], comments: [] });
  assert.deepEqual(L.surfaceLayoutsOf(M.roomOf(back, room.id)), L.surfaceLayoutsOf(M.roomOf(w, room.id)));
  assert.equal(L.surfaceLayoutsOf(M.roomOf(back, room.id)).length, 2);
  // Taken away; the last one takes the field with it.
  assert.ok(L.removeSurfaceLayout(w, room.id, a.id));
  assert.equal(L.surfaceLayoutsOf(M.roomOf(w, room.id)).length, 1);
  assert.ok(L.removeSurfaceLayout(w, room.id, b2.id));
  assert.equal(M.roomOf(w, room.id).surfaceLayouts, undefined);
  assert.equal(L.removeSurfaceLayout(w, room.id, 'nope'), false);
  // At most SURFACE_LAYOUTS_MAX.
  for (let i = 0; i < L.SURFACE_LAYOUTS_MAX; i++) assert.ok(L.addSurfaceLayout(w, room.id, {}, 4000 + i));
  assert.equal(L.addSurfaceLayout(w, room.id, {}, 9000), null);
});
