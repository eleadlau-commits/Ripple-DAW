import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

// Separate to Stems and Convert to MIDI put their tracks just below the clip's own.
function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Stems' }, 1000);
  const a = M.makeItem(w, room.id, { kind: 'memo', media: 'ma', mime: 'audio/wav', seconds: 10, at: 1, lane: 1, text: 'Song' }, 1100);
  L.trimClip(w, a.id, { start: 0.5, end: 4 });
  L.setWarp(w, a.id, { on: true, bpm: 100 });
  const b = M.makeItem(w, room.id, { kind: 'memo', media: 'mb', mime: 'audio/wav', seconds: 2, at: 6, lane: 2 }, 1200);
  L.setTrack(w, room.id, 2, { name: 'Below', gain: 0.5 });
  return { w, room, a, b };
}

test('insertTracks makes room below a track and moves what was there down', () => {
  const { w, room, a, b } = song();
  const at = L.insertTracks(w, room.id, 1, 4);
  assert.equal(at, 2);
  assert.equal(M.itemOf(w, a.id).lane, 1);
  assert.equal(M.itemOf(w, b.id).lane, 6);
  const tracks = L.tracksOf(w, room.id);
  assert.equal(tracks[6].name, 'Below');
  assert.equal(tracks[6].gain, 0.5);
  for (let l = 2; l < 6; l++) assert.equal(tracks[l].gain, tracks[7].gain, `lane ${l} at its defaults`);
});

test('insertTracks: new tracks go into the group their neighbour is in; none past the cap', () => {
  const { w, room } = song();
  const g = L.groupTracks(w, room.id, [1], 'Band');
  assert.equal(g, 1);
  const at = L.insertTracks(w, room.id, 2, 2);
  assert.equal(at, 3);
  const tracks = L.tracksOf(w, room.id);
  assert.equal(tracks[3].output, 1);
  assert.equal(tracks[4].output, 1);
  assert.equal(L.insertTracks(w, room.id, 2, L.MAX_TRACKS), null);
});

test('stemItem copies the clip with its place, trim and warp, playing the stem', () => {
  const { w, room, a } = song();
  const s = L.stemItem(w, a.id, { lane: 2, media: 'mv', seconds: 10, text: 'Song (Vocals)' });
  assert.ok(s.id !== a.id);
  assert.equal(s.lane, 2);
  assert.equal(s.media, 'mv');
  assert.equal(s.takes.length, 1);
  const c = L.clipsOf(w, room.id).find((x) => x.id === s.id), o = L.clipsOf(w, room.id).find((x) => x.id === a.id);
  for (const k of ['at', 'offset', 'len', 'length']) assert.equal(c[k], o[k], k);
  assert.deepEqual(c.warp, o.warp);
  assert.equal(c.name, 'Song (Vocals)');
  assert.equal(M.itemOf(w, a.id).media, 'ma', 'the original keeps its audio');
});
