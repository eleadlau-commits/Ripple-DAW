// Inserting, moving and deleting tracks: everything that names a lane follows.
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Big set' }, 1000);
  const a = M.makeItem(w, room.id, { kind: 'memo', media: 'm1', seconds: 4, at: 0, lane: 0, text: 'Kick' });
  const b = M.makeItem(w, room.id, { kind: 'memo', media: 'm2', seconds: 4, at: 1, lane: 3, text: 'Bass' });
  for (let l = 0; l < 6; l++) L.setTrack(w, room.id, l, { name: `T${l}` });
  return { w, room, a, b };
}
const names = (w, r) => L.tracksOf(w, r).map((t) => t.name);

test('insert: a track at a lane, the rest move down with their clips and routes', () => {
  const { w, room, a, b } = song();
  L.setTrack(w, room.id, 4, { sidechain: { comp: 3 } });
  const m = L.addMidiClip(w, room.id, { lane: 5, at: 0, len: 1 });
  M.updateRoom(w, room.id, { midiMap: [{ device: 'x', channel: 0, type: 'cc', number: 7, target: 'track:3:gain', min: 0, max: 1 }] });
  assert.equal(L.insertTrack(w, room.id, 2, { midi: true }), 2);
  assert.deepEqual(names(w, room.id).slice(0, 7), ['T0', 'T1', 'MIDI', 'T2', 'T3', 'T4', 'T5']);
  assert.ok(L.tracksOf(w, room.id)[2].instrument, 'a MIDI track plays the synth');
  assert.equal(M.itemOf(w, a.id).lane, 0);
  assert.equal(M.itemOf(w, b.id).lane, 4);
  assert.equal(L.midiClipsOf(w, room.id).find((c) => c.id === m.id).lane, 6);
  assert.equal(L.tracksOf(w, room.id)[5].sidechain.comp, 4, 'the sidechain follows its source');
  assert.equal(L.midiMapOf(M.roomOf(w, room.id))[0].target, 'track:4:gain');
  // At the end: the song grows by one.
  const n = L.trackCount(w, room.id);
  assert.equal(L.insertTrack(w, room.id, n), n);
  assert.equal(L.trackCount(w, room.id), n + 1);
  assert.equal(L.tracksOf(w, room.id)[n].name, 'Audio');
});

test('tracks keep their names and colours when renumbered, and an insert always adds one', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Plain' }, 1000);
  const look = () => L.tracksOf(w, room.id).map((t) => `${t.name} ${t.color}`);
  const was = look();
  assert.equal(was.length, L.MIN_TRACKS);
  assert.equal(L.insertTrack(w, room.id, 1), 1);
  assert.equal(L.trackCount(w, room.id), L.MIN_TRACKS + 1, 'the last plain track is not lost off the end');
  assert.deepEqual(look().filter((_, i) => i !== 1), was, 'every other track as it was');
  L.moveTracks(w, room.id, [0], 5); // Track 1 to just before the fifth
  assert.deepEqual(look().slice(1, 5), [was[1], was[2], was[3], was[0]], 'moved in its name and colour');
  L.deleteTracks(w, room.id, [0]); // the inserted one
  assert.deepEqual(look().slice(0, 5), [was[1], was[2], was[3], was[0], was[4]]);
});

test('insert inside a group joins it; at MAX_TRACKS it is refused', () => {
  const { w, room } = song();
  const g = L.groupTracks(w, room.id, [1, 2]); // group 1: T1 on 2, T2 on 3
  const at = L.insertTrack(w, room.id, 3);
  assert.equal(L.tracksOf(w, room.id)[at].output, g);
  const out = L.insertTrack(w, room.id, 6);
  assert.equal(L.tracksOf(w, room.id)[out].output, null);
  const lone = L.insertTrack(w, room.id, 2, { group: null });
  assert.equal(L.tracksOf(w, room.id)[lone].output, null, 'asked for no group');
  L.setTrack(w, room.id, L.MAX_TRACKS - 1, { name: 'Last' });
  assert.equal(L.insertTrack(w, room.id, 0), null);
  assert.equal(L.tracksOf(w, room.id).at(-1).name, 'Last');
});

test('move: a track lands before the one at `to`, the rest close up; routes follow', () => {
  const { w, room, a, b } = song();
  L.setTrack(w, room.id, 5, { midiFrom: 0 });
  assert.deepEqual(L.moveTracks(w, room.id, [0], 4), [3]);
  assert.deepEqual(names(w, room.id).slice(0, 6), ['T1', 'T2', 'T3', 'T0', 'T4', 'T5']);
  assert.equal(M.itemOf(w, a.id).lane, 3);
  assert.equal(M.itemOf(w, b.id).lane, 2);
  assert.equal(L.tracksOf(w, room.id)[5].midiFrom, 3);
  // Up again, to the top.
  assert.deepEqual(L.moveTracks(w, room.id, [3], 0), [0]);
  assert.deepEqual(names(w, room.id).slice(0, 6), ['T0', 'T1', 'T2', 'T3', 'T4', 'T5']);
  assert.equal(L.moveTracks(w, room.id, [2], 2), null, 'where it is already');
  // Several at once keep their order.
  assert.deepEqual(L.moveTracks(w, room.id, [4, 1], 0), [0, 1]);
  assert.deepEqual(names(w, room.id).slice(0, 6), ['T1', 'T4', 'T0', 'T2', 'T3', 'T5']);
});

test('move: a group moves with its tracks; a track moved into a group joins it, out leaves it', () => {
  const { w, room } = song();
  const g = L.groupTracks(w, room.id, [1, 2]); // [T0, Group, T1, T2, T3, T4, T5]
  assert.deepEqual(L.moveTracks(w, room.id, [g], 5), [2, 3, 4]);
  let t = L.tracksOf(w, room.id);
  assert.deepEqual(t.slice(0, 6).map((x) => x.name), ['T0', 'T3', 'Group', 'T1', 'T2', 'T4']);
  assert.equal(t[3].output, 2);
  assert.equal(t[4].output, 2);
  // T0 into the group (dropped after T1), then out again (to the top).
  L.moveTracks(w, room.id, [0], 4);
  t = L.tracksOf(w, room.id);
  assert.equal(t[3].name, 'T0');
  assert.equal(t[3].output, 1, 'joined the group (now on lane 1)');
  L.moveTracks(w, room.id, [3], 0);
  assert.equal(L.tracksOf(w, room.id)[0].output, null, 'left it');
});

test('delete: clips to the bin, routes let go, a group with its tracks; the rest close up', () => {
  const { w, room, a, b } = song();
  L.setTrack(w, room.id, 4, { sidechain: { comp: 0 }, output: null });
  const m = L.addMidiClip(w, room.id, { lane: 0, at: 0, len: 1 });
  assert.equal(L.deleteTracks(w, room.id, [0]), 1);
  assert.equal(M.itemOf(w, a.id).at, null, 'the recording is in the bin');
  assert.ok(!L.midiClipsOf(w, room.id).some((c) => c.id === m.id));
  assert.equal(M.itemOf(w, b.id).lane, 2);
  assert.equal(L.tracksOf(w, room.id)[3].sidechain.comp, null, 'its sidechain listened to the deleted track');
  assert.deepEqual(names(w, room.id).slice(0, 5), ['T1', 'T2', 'T3', 'T4', 'T5']);
  // A group goes with its tracks; one outside that played into it plays where it played.
  const g = L.groupTracks(w, room.id, [0, 1]); // [Group, T1, T2, T3, T4, T5]
  const g2 = L.groupTracks(w, room.id, [g]); // an outer group around it
  assert.equal(L.deleteTracks(w, room.id, [g + 1]), 3);
  assert.deepEqual(names(w, room.id).slice(0, 4), ['Group', 'T3', 'T4', 'T5']);
  assert.equal(g2, 0);
});

test('a 500-track song: insert, move, group and delete stay quick in the model', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Huge' }, 1000);
  for (let l = 0; l < 500; l++) {
    L.setTrack(w, room.id, l, { name: `T${l}` });
    M.makeItem(w, room.id, { kind: 'memo', media: `m${l}`, seconds: 2, at: l % 16, lane: l });
  }
  assert.ok(L.MAX_TRACKS >= 500, 'a song holds 500 tracks');
  assert.equal(L.trackCount(w, room.id), 500);
  L.tracksOf(w, room.id); // as opening the song does (each track normalised once, then kept)
  const time = (f) => { const t = performance.now(); f(); return performance.now() - t; };
  const took = [
    time(() => L.insertTrack(w, room.id, 10)),
    time(() => L.moveTracks(w, room.id, [3], 400)),
    time(() => L.groupTracks(w, room.id, [20, 21, 22, 23, 24, 25, 26, 27, 28, 29])),
    time(() => L.setTrack(w, room.id, 40, { output: 20 })),
    time(() => L.deleteTracks(w, room.id, [100])),
  ];
  assert.equal(L.trackCount(w, room.id), 501);
  for (const ms of took) assert.ok(ms < 50, `each under 50 ms in the model (${took.map((x) => x.toFixed(1))})`);
});

test('routeReach answers as canRoute does, for every route of every track', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Routes' }, 1000);
  let seed = 7;
  const rnd = (n) => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed % n; };
  for (let l = 0; l < 24; l++) L.setTrack(w, room.id, l, { name: `T${l}`, group: l % 5 === 0, ...(l % 3 === 0 ? { instrument: L.synthOf(null) } : {}) });
  for (let k = 0; k < 40; k++) {
    const a = rnd(24), b = rnd(24);
    const kind = rnd(4);
    const changes = [{ output: b }, { sidechain: { comp: b } }, { input: { from: b } }, { midiFrom: b }][kind];
    if (L.canRoute(L.tracksOf(w, room.id), a, changes)) L.setTrack(w, room.id, a, changes);
  }
  const tracks = L.tracksOf(w, room.id);
  const reach = L.routeReach(tracks);
  let checked = 0;
  for (const t of tracks) {
    for (const x of tracks) {
      if (x.lane === t.lane) continue;
      for (const [kind, changes] of [['output', { output: x.lane }], ['midiTo', { midiTo: x.lane }], ['input', { input: { from: x.lane } }], ['midiFrom', { midiFrom: x.lane }]]) {
        assert.equal(reach.fits(t.lane, kind, x.lane), L.canRoute(tracks, t.lane, changes), `${kind} ${t.lane} → ${x.lane}`);
        checked++;
      }
      assert.equal(reach.fits(t.lane, 'sidechain', x.lane), L.canRoute(tracks, t.lane, { sidechain: { comp: x.lane } }), `sidechain ${t.lane} ← ${x.lane}`);
    }
  }
  assert.ok(checked > 2000);
});
