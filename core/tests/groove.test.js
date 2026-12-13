// The groove pool in Rust (ripple-song src/groove.rs, src/cmd/groove.rs, through
// app/web/ripple_song.wasm and core/groove.js) against the JS it replaced (lite.js grooveNotes,
// setGroovePool, commitGroove: kept only as this oracle): the ten built-in swings play the same
// notes at the same velocities under every setting, and the pool is saved as it was. Then what
// is new: grooves extracted, read and written, on audio clips. Needs scripts/build-web.sh first.
import { readFileSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import * as G from '../groove.js';
import { loadSong } from '../song-wasm.js';
import { rng } from './random-song.js';

const lib = await loadSong(readFileSync(new URL('../../app/web/ripple_song.wasm', import.meta.url)));
G.useGrooveMaths(lib);
const NOW = 1765000000000;

test('built-in grooves play as the JS did: timing, random and velocity, at any amount', () => {
  const R = rng(29);
  let notes = 0;
  for (let run = 0; run < 300; run++) {
    const g = L.GROOVES[Math.floor(R() * L.GROOVES.length)];
    const pool = {
      amount: Math.round(R() * 130) / 100,
      grooves: { [g.id]: { timing: Math.round(R() * 100) / 100, random: R() < 0.5 ? 0 : Math.round(R() * 100) / 100, velocity: R() < 0.3 ? 0 : Math.round(R() * 100) / 100 } },
    };
    const ns = Array.from({ length: 1 + Math.floor(R() * 24) }, () => ({ p: 24 + Math.floor(R() * 80), t: Math.round(R() * 16 * 96) / 96, d: 0.25, v: 1 + Math.floor(R() * 127), chance: 0.5 }));
    const b0 = Math.round(R() * 64 * 4) / 4 - (R() < 0.3 ? Math.round(R() * 8) / 4 : 0);
    const want = L.grooveNotes(ns, g.id, L.groovePoolOf({ groove: pool }), b0);
    const got = G.playedNotes(ns, g.id, pool, b0);
    assert.equal(got.length, want.length);
    for (let i = 0; i < want.length; i++) {
      assert.ok(Math.abs(got[i].t - want[i].t) < 1e-9, `${g.id} note ${i}: ${got[i].t} ≠ ${want[i].t}`);
      assert.equal(got[i].v, want[i].v, `${g.id} velocity ${got[i].v} ≠ ${want[i].v}`);
      assert.equal(got[i].chance, 0.5, 'a note keeps what else it carries');
      notes++;
    }
  }
  assert.ok(notes > 1000);
});

test('setGroovePool saves the pool as lite.js did', () => {
  const R = rng(7);
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Pool' }, NOW);
  const s = lib.create('Pool', NOW);
  for (let i = 0; i < 200; i++) {
    const g = L.GROOVES[Math.floor(R() * L.GROOVES.length)].id;
    const args = R() < 0.3 ? { amount: Math.round(R() * 150) / 100 }
      : { groove: g, changes: { [['timing', 'random', 'velocity'][Math.floor(R() * 3)]]: Math.round(R() * 120) / 100 } };
    L.setGroovePool(w, room.id, args);
    s.apply({ cmd: 'setGroovePool', ...args });
    // (Velocity in 0..1: Rust's runs -1..1, as Live's, where the JS stopped at 0.)
    assert.equal(JSON.stringify(s.read({ target: 'room', path: ['groove'] })), JSON.stringify(M.roomOf(w, room.id).groove), `step ${i}`);
  }
});

test('commitGroove writes the notes the JS wrote', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Commit' }, NOW);
  const notes = [0, 0.5, 1, 1.25, 1.5, 3.75].map((t, i) => ({ p: 60 + i, t, d: 0.25, v: 90 }));
  const c = L.addMidiClip(w, room.id, { lane: 0, at: 1, len: 2, notes, offset: 0.5 });
  L.updateMidi(w, c.id, { groove: 'swing16-71' });
  L.setGroovePool(w, room.id, { amount: 1.2, groove: 'swing16-71', changes: { timing: 0.8, velocity: 0.6, random: 0.3 } });
  L.commitGroove(w, c.id);
  const s = lib.create('Commit', NOW);
  const rc = s.apply({ cmd: 'addMidiClip', lane: 0, at: 1, len: 2, notes, offset: 0.5 });
  s.apply({ cmd: 'setClipGroove', id: rc.id, groove: 'swing16-71' });
  s.apply({ cmd: 'setGroovePool', amount: 1.2, groove: 'swing16-71', changes: { timing: 0.8, velocity: 0.6, random: 0.3 } });
  s.apply({ cmd: 'commitGroove', id: rc.id });
  const got = s.read({ target: 'room', path: ['midi', 0] }), want = L.midiClipsOf(w, room.id)[0];
  assert.equal(got.groove, undefined);
  assert.deepEqual(got.notes.map((n) => [n.p, n.v]), want.notes.map((n) => [n.p, n.v]));
  got.notes.forEach((n, i) => assert.ok(Math.abs(n.t - want.notes[i].t) < 1e-9));
});

test('a groove extracted from a clip, saved as a file and read back, grooves another', () => {
  const s = lib.create('Extract', NOW);
  const feel = s.apply({ cmd: 'addMidiClip', lane: 0, at: 0, len: 2, name: 'Pocket', notes: [0, 0.56, 1, 1.56, 2, 2.56, 3, 3.56].map((t, i) => ({ p: 42, t, d: 0.2, v: i % 2 ? 60 : 120 })) });
  const g = s.apply({ cmd: 'extractGroove', id: feel.id });
  assert.equal(g.name, 'Pocket');
  assert.ok(G.isGrooveId(g.id));
  const pool = () => s.read({ target: 'room', path: ['groove'] });
  assert.ok(G.grooveList(pool()).grooves.some((x) => x.id === g.id && !x.builtin));
  const text = G.grooveFile(pool(), g.id);
  const again = s.apply({ cmd: 'importGroove', text, name: 'Again' });
  assert.deepEqual(again.hits, g.hits);
  s.apply({ cmd: 'setGroovePool', groove: again.id, changes: { base: 0.5, velocity: 1 } });
  const played = G.playedNotes([0, 0.5].map((t) => ({ p: 60, t, d: 0.2, v: 100 })), again.id, pool(), 0);
  assert.deepEqual(played.map((n) => +n.t.toFixed(3)), [0, 0.56]);
  assert.deepEqual(played.map((n) => n.v), [100, 50], 'the accents follow the groove\'s');
  assert.throws(() => s.apply({ cmd: 'importGroove', text: '<?xml version="1.0"?><Ableton><Groove/></Ableton>' }), /Live's own/);
  // A clip keeps a custom groove through the JS normalisers too.
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Keep' }, NOW);
  const c = L.addMidiClip(w, room.id, { lane: 0, at: 0, len: 2 });
  L.updateMidi(w, c.id, { groove: g.id });
  assert.equal(L.midiClipsOf(w, room.id)[0].groove, g.id);
});

test('an audio clip\'s groove moves its transients in the engine\'s warp points', () => {
  const pool = { amount: 1, grooves: {} };
  const pts = G.playedPoints([[0, 0], [4, 96000]], [12000, 24000, 36000, 48000], 0, 'swing8-66', pool);
  assert.deepEqual(pts.map(([b]) => +b.toFixed(3)), [0, 0.66, 1, 1.66, 2, 4]);
  assert.deepEqual(G.playedPoints([[0, 0], [4, 96000]], [12000], 0, '', pool), [[0, 0], [4, 96000]]);
});
