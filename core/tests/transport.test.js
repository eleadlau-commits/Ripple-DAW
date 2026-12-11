import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

const near = (a, b, eps = 1e-6) => Math.abs(a - b) <= eps;

test('a tempo change keeps a time on its beat', () => {
  const was = { bpm: 120, beats: 4, startOffset: 0 };
  // Bar 2 beat 2 (beat 5) at 120 is 2.5 s; at 60 it is 5 s.
  assert.ok(near(L.keepBeatAt(was, { ...was, bpm: 60 }, 2.5), 5));
  // Under a map: a change to 60 at beat 4 leaves time before it where it was.
  const map = { ...was, points: [{ b: 4, bpm: 60 }] };
  assert.ok(near(L.keepBeatAt(was, map, 1.5), 1.5));
  assert.ok(near(L.keepBeatAt(was, map, 2.5), 3));
  // Back again: the same place.
  assert.ok(near(L.keepBeatAt(map, was, 3), 2.5));
  // Bar one's place doesn't move the beats; the tempo does.
  assert.equal(L.movesBeats(was, { ...was, startOffset: 1 }), false);
  assert.equal(L.movesBeats(was, { ...was, beats: 3 }), false);
  assert.equal(L.movesBeats(was, { ...was, bpm: 90 }), true);
  assert.equal(L.movesBeats(was, map), true);
});

test('the playhead and what keepBeats moves stay together', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'T' }, 1000);
  L.setLoop(w, room.id, { start: 2, end: 4, on: true });
  const was = L.tempoOf(M.roomOf(w, room.id));
  L.setTempo(w, room.id, { bpm: 90 });
  const now = L.tempoOf(M.roomOf(w, room.id));
  const loop = L.loopOf(M.roomOf(w, room.id));
  // A playhead at the loop's start lands on its start again.
  assert.ok(near(L.keepBeatAt(was, now, 2), loop.start, 1e-3));
  assert.ok(near(L.keepBeatAt(was, now, 4), loop.end, 1e-3));
});

test('a scene tempo is the song tempo with its changes', () => {
  const t = L.tempoAfter({ bpm: 120, beats: 4, startOffset: 0 }, { bpm: 90 });
  assert.equal(t.bpm, 90);
  assert.equal(t.beats, 4);
  assert.equal(L.tempoAfter(t, { bpm: 2000 }).bpm, 999, 'clamped as setTempo does');
});
