import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

// A loop from 4 s to 8 s recorded three times on track 2.
function looped() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Takes' }, 1000);
  const takes = [1, 2, 3].map((n) => ({ media: `m${n}`, mime: 'audio/wav', seconds: 4, name: `Take ${n}` }));
  const item = L.addTakeGroup(w, room.id, { lane: 1, at: 4, takes, text: 'Vocal' }, 2000);
  return { w, room, item, ids: item.takes.map((t) => t.id) };
}
const close = (a, b, m) => assert.ok(Math.abs(a - b) < 1e-6, `${m}: ${a} vs ${b}`);
const snapshot = (w, room) => JSON.stringify({ room: M.roomOf(w, room.id), items: M.itemsIn(w, room.id) });

test('a loop recording is one recording with a take per pass, the last one playing', () => {
  const { w, room, item, ids } = looped();
  assert.equal(item.takes.length, 3);
  assert.equal(item.active, ids[2]);
  const clips = L.clipsOf(w, room.id);
  assert.equal(clips.length, 1);
  assert.equal(clips[0].media, 'm3');
  const [g] = L.takeGroupsOf(w, room.id);
  assert.equal(g.lane, 1);
  close(g.origin, 4, 'origin');
  close(g.length, 4, 'length');
  assert.deepEqual(g.takes.map((t) => t.media), ['m1', 'm2', 'm3']);
  assert.deepEqual(g.ranges.map((r) => [r.from, r.to, r.take]), [[4, 8, ids[2]]]);
  assert.equal(L.takeGroupsOf(w, room.id, 0).length, 0, 'none on another track');
});

test('comping a range splits the main lane into segments that crossfade', () => {
  const { w, room, ids } = looped();
  const seg = L.compRange(w, room.id, L.takeGroupsOf(w, room.id)[0].id, ids[0], 5, 6);
  assert.ok(seg);
  const g = L.takeGroupsOf(w, room.id)[0];
  assert.deepEqual(g.ranges.map((r) => r.take), [ids[2], ids[0], ids[2]]);
  const [a, b, c] = g.segments;
  // Ranges meet at 5 and 6; segments overlap COMP_FADE around each, with fades over it.
  close(g.ranges[0].to, 5, 'first range ends at 5');
  close(g.ranges[1].from, 5, 'second starts at 5');
  close(g.ranges[1].to, 6, 'second ends at 6');
  const h = L.COMP_FADE / 2;
  close(a.at + a.len, 5 + h, 'first runs into the crossfade');
  close(b.at, 5 - h, 'second starts before it');
  close(b.at + b.len, 6 + h, 'second runs past 6');
  close(c.at, 6 - h, 'third starts before 6');
  close(a.fadeOut, L.COMP_FADE, 'fade out over the crossfade');
  close(b.fadeIn, L.COMP_FADE, 'fade in over it');
  close(b.fadeOut, L.COMP_FADE, 'and out');
  close(c.fadeIn, L.COMP_FADE, 'third fades in');
  close(a.fadeIn, 0, 'the comp\'s own start keeps its (no) fade');
  // Each plays its own take, at its place in that take.
  assert.equal(b.media, 'm1');
  close(b.offset, 1 - h, 'the take plays from its own time');
  assert.equal(c.media, 'm3');
  close(c.at + c.len, 8, 'the last ends at the loop end');
  assert.equal(seg.id, b.id);
  assert.equal(L.compTakeAt(g, 5.5), ids[0]);
  assert.equal(L.compTakeAt(g, 7), ids[2]);
});

test('comping again replaces what was there, joins neighbours on the same take and reuses items', () => {
  const { w, room, item, ids } = looped();
  const id = item.takeGroup;
  L.compRange(w, room.id, id, ids[0], 5, 6);
  L.compRange(w, room.id, id, ids[1], 5.5, 7);
  let g = L.takeGroupOf(w, room.id, id);
  assert.deepEqual(g.ranges.map((r) => [r.from, r.to, r.take]), [[4, 5, ids[2]], [5, 5.5, ids[0]], [5.5, 7, ids[1]], [7, 8, ids[2]]]);
  assert.equal(g.segments[0].id, item.id, 'the first range keeps the original item');
  // Back to the last take everywhere: one segment again, as it was recorded.
  L.compRange(w, room.id, id, ids[2], 4, 8);
  g = L.takeGroupOf(w, room.id, id);
  assert.equal(g.segments.length, 1);
  assert.deepEqual(g.ranges.map((r) => [r.from, r.to, r.take]), [[4, 8, ids[2]]]);
  close(g.segments[0].fadeIn, 0, 'no fade at the start');
  close(g.segments[0].fadeOut, 0, 'nor at the end');
  assert.equal(M.itemsIn(w, room.id).length, 1, 'the copies are gone');
});

test('a comp is clamped to the takes and needs a real range and a take of the group', () => {
  const { w, room, item, ids } = looped();
  const id = item.takeGroup;
  assert.equal(L.compRange(w, room.id, id, ids[0], 9, 10), null, 'outside the takes');
  assert.equal(L.compRange(w, room.id, id, 'nope', 5, 6), null, 'not a take');
  assert.equal(L.compRange(w, room.id, 'nope', ids[0], 5, 6), null, 'not a group');
  L.compRange(w, room.id, id, ids[1], 2, 5);
  const g = L.takeGroupOf(w, room.id, id);
  assert.deepEqual(g.ranges.map((r) => [r.from, r.to, r.take]), [[4, 5, ids[1]], [5, 8, ids[2]]]);
  close(g.segments[0].at, 4, 'starts at the takes\' start');
  close(g.segments[0].fadeIn, 0, 'no fade where the takes begin');
});

test('a comp range inside one take gets short fades at its own ends where it cuts into a gap', () => {
  const { w, room, item, ids } = looped();
  const id = item.takeGroup;
  // Trim the comp to 5..7: the comp has its own ends there.
  L.trimClip(w, item.id, { start: 1, end: 3 });
  M.updateItem(w, item.id, { at: 5 });
  L.compRange(w, room.id, id, ids[0], 5.5, 6);
  const g = L.takeGroupOf(w, room.id, id);
  assert.deepEqual(g.ranges.map((r) => [r.from, r.to, r.take]), [[5, 5.5, ids[2]], [5.5, 6, ids[0]], [6, 7, ids[2]]]);
  close(g.segments[2].at + g.segments[2].len, 7, 'the comp still ends at 7');
});

test('comping is undone by putting the song back as it was', () => {
  const { w, room, item, ids } = looped();
  const before = snapshot(w, room);
  L.compRange(w, room.id, item.takeGroup, ids[0], 5, 6);
  assert.ok(snapshot(w, room) !== before);
  const { room: r, items } = JSON.parse(before);
  w.rooms = w.rooms.map((x) => (x.id === r.id ? r : x));
  w.items = [...w.items.filter((i) => i.room !== r.id), ...items];
  assert.equal(snapshot(w, room), before);
  assert.equal(L.clipsOf(w, room.id).length, 1);
});

test('warped takes: comp positions are on the time scale, trims in the recording\'s seconds', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Warp' }, 1000);
  L.setTempo(w, room.id, { bpm: 120 });
  const takes = [1, 2].map((n) => ({ media: `m${n}`, mime: 'audio/wav', seconds: 4 }));
  const item = L.addTakeGroup(w, room.id, { lane: 0, at: 2, takes, bpm: 120 });
  L.setTempo(w, room.id, { bpm: 60 }); // twice as slow: the takes now last 8 s
  const g0 = L.takeGroupsOf(w, room.id)[0];
  close(g0.length, 8, 'stretched');
  L.compRange(w, room.id, item.takeGroup, item.takes[0].id, g0.origin + 2, g0.origin + 4);
  const g = L.takeGroupOf(w, room.id, item.takeGroup);
  assert.equal(g.ranges.length, 3);
  close(g.ranges[1].from - g.origin, 2, 'on the time scale');
  const mid = M.itemOf(w, g.segments[1].id);
  close(mid.trim.start, (2 - L.COMP_FADE / 2) / 2, 'trim in the recording\'s seconds');
});

test('take lanes show per track, saved only when on', () => {
  const { w, room } = looped();
  assert.equal(L.tracksOf(w, room.id)[1].takeLanes, false);
  L.setTrack(w, room.id, 1, { takeLanes: true });
  assert.equal(L.tracksOf(w, room.id)[1].takeLanes, true);
  assert.deepEqual(M.roomOf(w, room.id).tracks, [{ lane: 1, takeLanes: true }]);
  L.setTrack(w, room.id, 1, { takeLanes: false });
  assert.equal(M.roomOf(w, room.id).tracks.length, 0);
});

test('a segment moved off its takes leaves the comp but stays a clip', () => {
  const { w, room, item, ids } = looped();
  L.compRange(w, room.id, item.takeGroup, ids[0], 5, 6);
  const g = L.takeGroupOf(w, room.id, item.takeGroup);
  L.moveClip(w, g.segments[1].id, { at: 20 });
  const after = L.takeGroupOf(w, room.id, item.takeGroup);
  assert.equal(after.segments.length, 2);
  assert.equal(L.clipsOf(w, room.id).length, 3);
});
