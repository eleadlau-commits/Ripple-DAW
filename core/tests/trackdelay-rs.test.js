// Track Delay (M29 W1): ripple-song's `setTrackDelay` against what core/lite.js setTrack writes
// for `{ trackDelay }` (the oracle): random sequences on random songs, with undo and redo,
// byte-identical after every step. Needs scripts/build-web.sh first (CI builds it).
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import { pack } from '../bundle.js';
import { loadSong } from '../song-wasm.js';
import { rng, richSong } from './random-song.js';

const WASM = new URL('../../app/web/ripple_song.wasm', import.meta.url);
const have = existsSync(WASM);
if (!have && process.env.CI) throw new Error('app/web/ripple_song.wasm is missing: run scripts/build-web.sh');
const lib = have ? await loadSong(readFileSync(WASM)) : null;
const check = have ? test : (name) => test(`${name} (skipped: run scripts/build-web.sh)`, () => {});
const NOW = 1765000000000;

const snap = (w) => JSON.stringify({ room: w.rooms[0], items: w.items, links: w.links, comments: w.comments });
const worldOf = (text) => { const s = JSON.parse(text); return { ...M.emptyWorld(), rooms: [s.room], items: s.items, links: s.links, comments: s.comments }; };

test('the field: kept to ±1 s, 0 and anything not a number left out', () => {
  assert.equal(L.trackDelayOf(12.5), 12.5);
  assert.equal(L.trackDelayOf(-5000), -1000);
  assert.equal(L.trackDelayOf('5'), 0);
  assert.equal(L.trackDelayOf(NaN), 0);
  assert.equal(Object.is(L.trackDelayOf(-0), 0), true);
  assert.equal(L.trackDelayFrames({ trackDelay: 10 }), 480);
  assert.equal(L.trackDelayFrames({ trackDelay: -10 }), -480);
  assert.equal(L.trackDelayFrames({}), 0);
  assert.equal(L.trackDelayText(10), '10.00 ms');
  assert.equal(L.trackDelayText(10, true), '480 smp');
  // Only a delay is stored; another edit of the track keeps it.
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'D' });
  L.setTrack(w, room.id, 1, { trackDelay: 7 });
  assert.deepEqual(M.roomOf(w, room.id).tracks, [{ lane: 1, trackDelay: 7 }]);
  L.setTrack(w, room.id, 1, { name: 'Bass' });
  assert.equal(L.tracksOf(w, room.id)[1].trackDelay, 7);
  assert.equal(L.tracksOf(w, room.id)[0].trackDelay, 0);
  L.setTrack(w, room.id, 1, { trackDelay: 0 });
  assert.deepEqual(M.roomOf(w, room.id).tracks, [{ lane: 1, name: 'Bass' }]);
});

check('setTrackDelay is setTrack\'s { trackDelay }, through undo and redo', () => {
  const realNow = Date.now;
  for (const seed of [1, 2, 3, 4]) {
    const s = richSong(seed, 120);
    // Every track as setTrack writes it (setTrack rebuilds the whole entry; the command
    // touches only trackDelay and keeps the rest, so the two agree on normalised tracks).
    for (const t of [...(M.roomOf(s.world, s.roomId).tracks || [])]) L.setTrack(s.world, s.roomId, t.lane, {});
    const text = pack({ room: M.roomOf(s.world, s.roomId), items: M.itemsIn(s.world, s.roomId), links: [], comments: [] }, s.files);
    const rs = lib.open(text, NOW, 1, 0);
    const w = worldOf(rs.snapshot());
    const roomId = w.rooms[0].id;
    const R = rng(100 + seed);
    const undos = [], redos = [];
    const restore = (t) => { const x = JSON.parse(t); w.rooms[0] = x.room; w.items = x.items; w.links = x.links; w.comments = x.comments; };
    try {
      for (let i = 0; i < 120; i++) {
        const now = NOW + (i + 1) * 1000;
        const roll = R();
        if (roll < 0.15) {
          const t = undos.pop();
          if (t) { redos.push(snap(w)); restore(t); }
          assert.equal(rs.undo() !== null, !!t, `#${i} undo agrees`);
        } else if (roll < 0.22) {
          const t = redos.pop();
          if (t) { undos.push(snap(w)); restore(t); }
          assert.equal(rs.redo() !== null, !!t, `#${i} redo agrees`);
        } else {
          const lane = Math.floor(R() * 10);
          const ms = [0, 0, 10, -10, 2.5, -1500, 1500, 0.0208, R() * 200 - 100][Math.floor(R() * 9)];
          const before = snap(w);
          Date.now = () => now;
          try { L.setTrack(w, roomId, lane, { trackDelay: ms }); } finally { Date.now = realNow; }
          rs.apply({ cmd: 'setTrackDelay', lane, ms, now });
          if (snap(w) !== before) { undos.push(before); redos.length = 0; }
        }
        const got = rs.snapshot(), want = snap(w);
        if (got !== want) assert.deepEqual(JSON.parse(got).room.tracks, JSON.parse(want).room.tracks, `seed ${seed} #${i}: tracks`);
        assert.ok(got === want, `seed ${seed} #${i}: the songs differ`);
      }
      while (rs.undo() !== null) { /* back */ }
      assert.equal(rs.snapshot(), undos.length ? undos[0] : snap(w), `seed ${seed}: all undone`);
    } finally {
      rs.close();
    }
  }
});

check('setTrackDelay keeps what it doesn\'t know on the track', () => {
  const s = lib.create('Future', NOW, 1);
  try {
    s.apply({ cmd: 'updateRoom', changes: { tracks: [{ lane: 3, name: 'Gtr', future: { x: 1 } }] } });
    s.apply({ cmd: 'setTrackDelay', lane: 3, ms: -12.5 });
    assert.deepEqual(JSON.parse(s.snapshot()).room.tracks, [{ lane: 3, name: 'Gtr', future: { x: 1 }, trackDelay: -12.5 }]);
    s.apply({ cmd: 'setTrackDelay', lane: 3, ms: 0 });
    assert.deepEqual(JSON.parse(s.snapshot()).room.tracks, [{ lane: 3, name: 'Gtr', future: { x: 1 } }]);
    assert.equal(s.undo(), 'Track Delay');
    assert.equal(JSON.parse(s.snapshot()).room.tracks[0].trackDelay, -12.5);
  } finally {
    s.close();
  }
});
