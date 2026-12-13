// The lane, group and routing rules and the track commands in Rust (ripple-song lite.rs Lanes,
// tracks.rs; M29 songtracks) against the JavaScript they stand in for:
// - the views' questions (fixRoutes, routesLoop, routeReach, groupsOf, hiddenLanes, withMembers,
//   groupMembers, frozenGroupAbove, clipLane), now asked of Rust through core/lanes.js, against
//   the old JS kept as the oracle (lanes-oracle.js), on random songs' tracks;
// - Rust's setTrack (mixer and routing fields), insertTrack, insertTracks, deleteTracks,
//   moveTracks, groupTracks and ungroup against lite.js's, on random songs: random sequences
//   leave both rooms and items byte-identical after every step, and Rust's undo takes every
//   step back to the song it started from (and redo forward again).
// Needs scripts/build-web.sh first (app/web/ripple_song.wasm).
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import * as O from './lanes-oracle.js';
import { songLib } from '../song-lib.js';

const NOW = 1765000000000;
const RUNS = Number(process.env.SONG_RS_RUNS) || 1;

function rng(seed) {
  let s = seed >>> 0 || 1;
  return () => { s = (s * 1664525 + 1013904223) >>> 0; return s / 4294967296; };
}

// A random song's tracks, as the page's edits leave them: groups (some folded, some nested),
// tracks sending into them, sends, Audio From (tracks, returns, the master), MIDI From/To,
// sidechains on the compressor and gate, clips and MIDI clips on the lanes, MIDI mappings.
function randomSong(seed, { sidechains = true } = {}) {
  const r = rng(seed);
  const int = (n) => Math.floor(r() * n);
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Lanes' }, NOW);
  const n = 8 + int(24);
  const lane = () => int(n + 2);
  for (let l = 0; l < n; l++) {
    const c = {};
    if (r() < 0.6) c.name = r() < 0.1 ? '   ' : `T${l}`;
    if (r() < 0.2) c.color = '#123456';
    if (r() < 0.25) c.group = true;
    if (r() < 0.3) c.gain = Math.round(r() * 300) / 100;
    if (r() < 0.2) c.pan = Math.round(r() * 200 - 100) / 100;
    if (r() < 0.1) c.mute = true;
    if (r() < 0.1) c.solo = true;
    if (r() < 0.1) c.active = false;
    if (r() < 0.2) c.sends = [r(), 0, r() < 0.5 ? 1 : 0];
    if (r() < 0.2) c.instrument = L.synthOf(null);
    if (Object.keys(c).length) L.setTrack(w, room.id, l, c);
  }
  for (let k = 0; k < n; k++) {
    const a = int(n);
    const pick = int(sidechains ? 8 : 6);
    const changes = [
      { output: lane() }, { output: lane() }, { folded: r() < 0.5 },
      { input: { from: [lane(), 'master', L.RETURN_LANE + int(2), null][int(4)], tap: ['pre', 'post', 'mixer'][int(3)] } },
      { midiFrom: lane() }, { midiTo: lane() },
      { sidechain: { comp: lane() } }, { sidechain: { gate: lane(), gateAlso: [lane()] } },
    ][pick];
    L.setTrack(w, room.id, a, changes);
  }
  for (let k = 0; k < n; k++) M.makeItem(w, room.id, { kind: 'memo', media: `m${k}`, seconds: 2, at: int(16), lane: int(n) }, NOW);
  for (let k = 0; k < 3; k++) L.addMidiClip(w, room.id, { lane: int(n), at: int(8), len: 2, notes: [] });
  room.midiMap = L.midiMapOf({ midiMap: [3, 5, n - 1].map((l, i) => ({ type: 'cc', channel: 0, number: 20 + i, target: `track:${l}:gain` })) });
  return { w, roomId: room.id };
}

const json = (v) => JSON.stringify(v);

test('the views ask Rust what the JS oracle answers, on random songs', () => {
  for (let seed = 1; seed <= 60 * RUNS; seed++) {
    const { w, roomId } = randomSong(seed);
    const r = rng(seed * 7);
    const fixed = L.tracksOf(w, roomId);
    // Routes made wrong on purpose (a fixed song's are all right): both fix them alike.
    const spoil = (ts) => {
      const rr = rng(seed * 13);
      for (const t of ts) {
        if (rr() < 0.3) t.output = Math.floor(rr() * (ts.length + 1));
        if (rr() < 0.2) t.input = { ...t.input, from: Math.floor(rr() * ts.length) };
        if (rr() < 0.15) t.midiFrom = Math.floor(rr() * ts.length);
        if (rr() < 0.15) t.midiTo = Math.floor(rr() * ts.length);
        if (rr() < 0.2) t.sidechain = { ...t.sidechain, comp: Math.floor(rr() * ts.length) };
      }
      return ts;
    };
    const a = spoil(structuredClone(fixed)), b = spoil(structuredClone(fixed));
    L.fixRoutes(a);
    O.fixRoutes(b);
    a.forEach((t, i) => { for (const k of Object.keys(t)) sameText(json(t[k]), json(b[i][k]), `fixRoutes, seed ${seed}, track ${i} ${k}`); });
    const tracks = fixed;
    tracks.forEach((t) => { if (r() < 0.2) t.frozen = { media: 'm' }; });
    assert.equal(L.routesLoop(tracks), O.routesLoop(tracks), `routesLoop, seed ${seed}`);
    assert.equal(L.routesLoop(spoil(structuredClone(fixed))), O.routesLoop(spoil(structuredClone(fixed))), `routesLoop of wrong routes, seed ${seed}`);
    const reach = L.routeReach(tracks), oracle = O.routeReach(tracks);
    for (const t of tracks) {
      for (let x = -1; x <= tracks.length; x++) {
        for (const kind of ['output', 'midiTo', 'input', 'midiFrom', 'sidechain']) {
          const to = x < 0 ? null : x;
          assert.equal(reach.fits(t.lane, kind, to), oracle.fits(t.lane, kind, to), `fits ${t.lane} ${kind} ${x}, seed ${seed}`);
        }
      }
      assert.equal(json(L.groupsOf(tracks, t.lane)), json(O.groupsOf(tracks, t.lane)), `groupsOf ${t.lane}`);
      assert.equal(json(L.groupMembers(tracks, t.lane)), json(O.groupMembers(tracks, t.lane)), `groupMembers ${t.lane}`);
      assert.equal(L.frozenGroupAbove(tracks, t.lane), O.frozenGroupAbove(tracks, t.lane), `frozenGroupAbove ${t.lane}`);
      assert.equal(L.clipLane(tracks, t.lane), O.clipLane(tracks, t.lane), `clipLane ${t.lane}`);
    }
    assert.equal(json([...L.hiddenLanes(tracks)].sort((p, q) => p - q)), json([...O.hiddenLanes(tracks)].sort((p, q) => p - q)), `hiddenLanes, seed ${seed}`);
    for (let k = 0; k < 10; k++) {
      const lanes = Array.from({ length: 1 + Math.floor(r() * 4) }, () => Math.floor(r() * (tracks.length + 3)));
      assert.equal(json(L.withMembers(tracks, lanes)), json(O.withMembers(tracks, lanes)), `withMembers ${lanes}, seed ${seed}`);
    }
  }
});

// The JS world's song in a new Rust song, both from the same JSON.
function inRust(w) {
  const rs = songLib.create('Lanes', NOW, 1);
  const room = w.rooms[0];
  rs.apply({ cmd: 'replace', room, items: w.items, links: w.links, comments: w.comments, now: NOW });
  const snap = JSON.parse(rs.snapshot());
  // The same song on both sides (the replace stamped nothing the JS doesn't have).
  w.rooms[0] = snap.room;
  w.items = snap.items;
  rs.clearHistory();
  return rs;
}

const stateOf = (w) => json({ room: w.rooms[0], items: w.items });
const rustState = (rs) => { const s = JSON.parse(rs.snapshot()); return json({ room: s.room, items: s.items }); };

function sameText(a, b, what) {
  if (a === b) return;
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  assert.equal(`…${b.slice(Math.max(0, i - 150), i + 150)}`, `…${a.slice(Math.max(0, i - 150), i + 150)}`, `${what}: JS and Rust differ at ${i}`);
}

// The same song as tracksOf reads it: the room's other fields and the items byte for byte, the
// tracks as tracksOf shows them.
function sameSong(w, rs, what) {
  const s = JSON.parse(rs.snapshot());
  const strip = (room) => json({ ...room, tracks: undefined });
  sameText(strip(w.rooms[0]), strip(s.room), `${what} (room)`);
  sameText(json(w.items), json(s.items), `${what} (items)`);
  const view = (room, items) => json(L.tracksOf({ format: 2, rooms: [room], items, links: [], comments: [] }, room.id));
  sameText(view(w.rooms[0], w.items), view(s.room, s.items), `${what} (tracks as read)`);
}

// One random track command: [what, the JS edit (its answer), the Rust command].
function randomCommand(r, w, roomId) {
  const n = L.trackCount(w, roomId);
  const int = (k) => Math.floor(r() * k);
  const some = () => Array.from({ length: 1 + int(3) }, () => int(n + 1));
  const mixer = () => {
    const c = {};
    const keys = ['name', 'color', 'gain', 'pan', 'mute', 'solo', 'active', 'sends', 'sendsPre', 'folded', 'output', 'extOut', 'input', 'midiFrom', 'midiTo', 'xfade', 'monitor', 'takeLanes'];
    for (let k = 0; k < 1 + int(3); k++) {
      const key = keys[int(keys.length)];
      c[key] = {
        name: [`N${int(99)}`, '', '  x  ', `Track ${int(9) + 1}`][int(4)], color: ['#abcdef', '', null][int(3)],
        gain: [0, 0.5, 1, 2, 9, 'x'][int(6)], pan: [-2, -0.5, 0, 0.25][int(4)], mute: r() < 0.5, solo: r() < 0.5, active: [true, false, 0][int(3)],
        sends: [[0.5], [0, 0, 0, 0, 0, 0, 0, 0], [2, -1, 'a']][int(3)], sendsPre: [[true], [], [0, 1]][int(3)], folded: r() < 0.5,
        output: [null, int(n), int(n + 4), 'x'][int(4)], extOut: [0, 1, 3, 9][int(4)],
        input: [{ from: int(n) }, { from: 'master' }, { from: null }, { tap: 'pre' }, { from: int(n), out: 2 }, { out: null }, null][int(7)],
        midiFrom: [null, int(n)][int(2)], midiTo: [null, int(n)][int(2)], xfade: ['A', 'B', null, 'C'][int(4)],
        monitor: ['in', 'auto', 'off', 'x'][int(4)], takeLanes: r() < 0.5,
      }[key];
    }
    return c;
  };
  switch (int(8)) {
    case 0: case 1: { const lane = int(n + 2), c = mixer(); return ['setTrack', () => (L.setTrack(w, roomId, lane, c), null), { cmd: 'setTrack', lane, changes: c }, true]; }
    case 2: {
      const lane = r() < 0.2 ? undefined : int(n + 1);
      const group = r() < 0.3 ? (r() < 0.3 ? null : int(n)) : undefined;
      const opts = { ...(group !== undefined ? { group } : {}) };
      return ['insertTrack', () => L.insertTrack(w, roomId, lane, opts), { cmd: 'insertTrack', ...(lane !== undefined ? { lane } : {}), ...opts }];
    }
    case 3: { const lane = int(n + 1), count = 1 + int(3); return ['insertTracks', () => L.insertTracks(w, roomId, lane, count), { cmd: 'insertTracks', lane, count }]; }
    case 4: { const lanes = some(); return ['deleteTracks', () => L.deleteTracks(w, roomId, lanes), { cmd: 'deleteTracks', lanes }]; }
    case 5: { const lanes = some(), to = int(n + 2); return ['moveTracks', () => L.moveTracks(w, roomId, lanes, to), { cmd: 'moveTracks', lanes, to }]; }
    case 6: { const lanes = some(); return ['groupTracks', () => L.groupTracks(w, roomId, lanes), { cmd: 'groupTracks', lanes }]; }
    default: {
      const groups = L.tracksOf(w, roomId).filter((t) => t.group);
      const lane = groups.length && r() < 0.8 ? groups[int(groups.length)].lane : int(n);
      return ['ungroup', () => L.ungroup(w, roomId, lane), { cmd: 'ungroup', lane }];
    }
  }
}

test('Rust track commands leave the song as lite.js does, step by step, and undo exactly', () => {
  const real = Date.now;
  let steps = 0;
  try {
    for (let seed = 1; seed <= 25 * RUNS; seed++) {
      // No sidechain into a group track: ungroup would leave the devices as lite.js's setTrack
      // writes them anew (the same song, read either way), not byte for byte (docs/song.md).
      // With sidechains on devices, a track whose devices come back to a new track's is written
      // with them by Rust (it doesn't know the devices' defaults: the devices family's), without
      // by lite.js's setTrack: the same song as tracksOf reads it, compared so.
      const exact = seed % 2 === 1;
      const { w, roomId } = randomSong(seed + 1000, { sidechains: !exact });
      const rs = inRust(w);
      const start = rustState(rs);
      sameText(stateOf(w), start, `seed ${seed} at the start`);
      const r = rng(seed * 31);
      const states = [start];
      for (let k = 0; k < 30; k++) {
        const now = NOW + 1000 * (k + 1);
        Date.now = () => now;
        const [what, js, cmd] = randomCommand(r, w, roomId);
        const want = js();
        const got = rs.apply({ ...cmd, now });
        const value = got && typeof got === 'object' && 'relanes' in got ? got.value : null;
        if (what !== 'setTrack') assert.equal(json(value ?? null), json(want ?? null), `${what} ${json(cmd)}'s answer, seed ${seed} step ${k}`);
        if (exact) sameText(stateOf(w), rustState(rs), `${what} ${json(cmd)}, seed ${seed} step ${k}`);
        else sameSong(w, rs, `${what} ${json(cmd)}, seed ${seed} step ${k}`);
        states.push(rustState(rs));
        steps++;
      }
      // Rust's undo: back through every state to the start, then forward again.
      const h = rs.history().undo;
      for (let i = 0; i < h; i++) rs.undo();
      sameText(rustState(rs), start, `seed ${seed}: everything undone`);
      for (let i = 0; i < h; i++) rs.redo();
      sameText(rustState(rs), states.at(-1), `seed ${seed}: everything redone`);
      rs.close();
    }
  } finally {
    Date.now = real;
  }
  assert.ok(steps > 400, `${steps} steps compared`);
});

test('a lane-moving command hands back its renumbering as lite.js notes it', () => {
  const { w, roomId } = randomSong(5);
  const rs = inRust(w);
  L.takeRelanes(w);
  L.insertTrack(w, roomId, 3);
  const js = L.takeRelanes(w).map((m) => ({ n: m.n, map: [...m.map] }));
  const got = rs.apply({ cmd: 'insertTrack', lane: 3, now: NOW });
  assert.equal(json(got.relanes), json(js));
  rs.close();
});

test('a 500-track song: Rust inserts, moves, groups, routes and deletes in a few ms', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Huge' }, 1000);
  for (let l = 0; l < 500; l++) {
    L.setTrack(w, room.id, l, { name: `T${l}`, ...(l % 2 ? { instrument: L.synthOf(null) } : {}) });
    M.makeItem(w, room.id, { kind: 'memo', media: `m${l}`, seconds: 2, at: l % 16, lane: l });
  }
  const rs = inRust(w);
  // The quickest of three (the machine is shared), each undone but the last.
  const time = (cmd) => {
    let best = Infinity;
    for (let i = 0; i < 3; i++) {
      const t = performance.now();
      rs.apply(cmd);
      best = Math.min(best, performance.now() - t);
      if (i < 2) rs.undo();
    }
    return best;
  };
  const took = {
    insert: time({ cmd: 'insertTrack', lane: 10 }),
    move: time({ cmd: 'moveTracks', lanes: [3], to: 400 }),
    group10: time({ cmd: 'groupTracks', lanes: [20, 21, 22, 23, 24, 25, 26, 27, 28, 29] }),
    route: time({ cmd: 'setTrack', lane: 40, changes: { output: 20 } }),
    delete: time({ cmd: 'deleteTracks', lanes: [100] }),
  };
  console.log(`  500 tracks in Rust (ms): ${Object.entries(took).map(([k, v]) => `${k} ${v.toFixed(2)}`).join(', ')}`);
  for (const [k, v] of Object.entries(took)) assert.ok(v < 50, `${k} took ${v.toFixed(1)} ms`);
  rs.close();
});
