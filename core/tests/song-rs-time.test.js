// M29 songtime: the song's time, Session View and automation as ripple-song commands
// (engine/crates/ripple-song/src/time.rs, session.rs, automation.rs) against the lite.js
// functions they stand in for (the oracle): random sequences of these commands, with undo and
// redo, must leave JS and Rust byte-identical after every step, and give the same results.
// Needs scripts/build-web.sh first (CI builds it).
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import { pack, unpack } from '../bundle.js';
import { tidyBundle } from '../tidy.js';
import { loadSong } from '../song-wasm.js';
import { rng, richSong } from './random-song.js';
import { deviceSchema, deviceHook } from '../song-devices.js';
import { current as paramsCurrent } from '../../scripts/gen-song-params.mjs';

const WASM = new URL('../../app/web/ripple_song.wasm', import.meta.url);
const have = existsSync(WASM);
if (!have && process.env.CI) throw new Error('app/web/ripple_song.wasm is missing: run scripts/build-web.sh');
const lib = have ? await loadSong(readFileSync(WASM)) : null;
// Returns' and the master's automation (M30) are written with their devices: the registry.
lib?.useDevices(deviceSchema(), deviceHook);
const check = have ? test : (name) => test(`${name} (skipped: no app/web/ripple_song.wasm; run scripts/build-web.sh)`, () => {});

const NOW = 1765000000000;
const RUNS = Number(process.env.SONG_RS_RUNS) || 1;

test('autoparams.rs is what core/lite.js says (node scripts/gen-song-params.mjs)', () => {
  assert.ok(paramsCurrent(), 'engine/crates/ripple-song/src/autoparams.rs is out of date: run node scripts/gen-song-params.mjs');
});

// Date.now and Math.random as the Rust side has them, while `fn` runs (song-rs.test.js's).
const real = { now: Date.now, random: Math.random };
const clock = { now: NOW };
function counterNow() {
  const probe = M.newId('z', 0);
  return parseInt(probe.slice(3, 5), 36);
}
function inStep(seed, fn) {
  const counter = counterNow();
  Math.random = rng(seed);
  Date.now = () => clock.now;
  try { return fn(counter); } finally { Math.random = real.random; Date.now = real.now; }
}
function same(a, b, what) {
  if (a === b) return;
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  assert.equal(`${what} …${b.slice(Math.max(0, i - 160), i + 160)}`, `${what} …${a.slice(Math.max(0, i - 160), i + 160)}`, `${what}: JS and Rust differ at ${i}`);
}
// Song.open's reading (song-rs.test.js jsOpen, for songs made here: nothing unknown in them).
function jsOpen(text) {
  const b = tidyBundle(unpack(text));
  const w = M.mend({ format: 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments });
  const room = w.rooms[0];
  if (Array.isArray(room.midi)) room.midi = L.midiClipsOf(w, room.id);
  return { w, roomId: room.id };
}
const snap = (w) => JSON.stringify({ room: w.rooms[0], items: w.items, links: w.links, comments: w.comments });
const packed = (w, r) => pack({ room: M.roomOf(w, r), items: M.itemsIn(w, r), links: M.linksIn(w, r), comments: M.commentsIn(w, r) }, {});

// ---- Songs ----

const notes = (R, n = 5) => Array.from({ length: 1 + R.int(n) }, () => ({ p: 36 + R.int(48), t: R.int(16) / 4, d: 0.25 + R.int(4) / 4, v: 1 + R.int(127) }));

// A song with everything that follows the beat (warped and plain recordings, MIDI clips, lyrics
// hung on the time scale, sections, track automation, the loop), a tempo map, and a session
// with audio, MIDI and envelope slots, takes and comps, scene tempos and follow actions.
function timeSong(seed) {
  return inStep(seed, () => {
    const R = rng(seed);
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Time' }, NOW).id;
    L.setTrack(w, r, 1, { instrument: L.synthOf(null) });
    L.setTrack(w, r, 3, { instrument: L.synthOf(null), name: 'Keys' });
    L.setTrack(w, r, 5, { group: true });
    L.setTrack(w, r, 6, { output: 5 });
    L.insertDevice(w, r, 2, 'reverb', {});
    L.setTempo(w, r, { bpm: 97.3, beats: 3, ramp: true, points: [{ b: 6, bpm: 141, ramp: true }, { b: 13.5, bpm: 88 }], sigs: [{ bar: 3, beats: 7, unit: 8 }] });
    const memo = M.makeItem(w, r, { kind: 'memo', media: 'm-a', mime: 'audio/wav', seconds: 6, at: 1.2345678, lane: 0 }, NOW);
    L.setWarp(w, memo.id, { on: true, bpm: 100 });
    M.makeItem(w, r, { kind: 'memo', media: 'm-b', mime: 'audio/wav', seconds: 3, at: 4, lane: 2 }, NOW);
    const lyr = M.makeItem(w, r, { kind: 'lyrics', text: 'la la' }, NOW);
    M.setAnchor(w, lyr.id, { to: 'ruler', t: 7.5, dx: 0, dy: -60 }, NOW);
    L.addMidiClip(w, r, { lane: 1, at: 2.71828, len: 3, notes: notes(R) });
    L.setAutomation(w, r, 0, 'gain', [[0, 1], [2.5, 0.3, 0.4], [5, 0.9]]);
    L.setAutomation(w, r, 2, 'pan', [[1, -1], [3, 1]]);
    const rev = L.ownerOf(w, r, 2).devices.find((d) => d.kind === 'reverb');
    if (rev) L.setAutomation(w, r, 2, L.devKey(rev.id, 'size'), [[0, 0.2], [4, 0.8]]);
    L.setLoop(w, r, { start: 2, end: 6, on: true, punchIn: true });
    const ses = L.sessionOf(M.roomOf(w, r));
    const sc = ses.scenes.map((s) => s.id);
    L.setSlot(w, r, 1, sc[0], { kind: 'midi', name: 'Beat', notes: notes(R), loop: 4, launch: { mode: 'gate', quant: '1/4' } });
    L.setSlot(w, r, 1, sc[2], { kind: 'midi', name: 'Takes', notes: [], loop: 4, takes: [{ id: 't1', notes: notes(R) }, { id: 't2', name: 'Two', notes: notes(R) }], comp: [{ from: 0, to: 2, take: 't1' }, { from: 2, to: 4, take: 't2' }] });
    L.setSlot(w, r, 0, sc[0], { kind: 'audio', media: 'm-a', name: 'Loop', seconds: 4, loop: 8, warp: { on: true, bpm: 120 } });
    L.setSlot(w, r, 0, sc[3], { kind: 'audio', media: 'm-c', seconds: 5, takes: [{ id: 'a1', media: 'm-c', seconds: 5 }, { id: 'a2', media: 'm-d', seconds: 4.5 }], comp: [{ from: 0, to: 1, take: 'a2' }] });
    L.setSlot(w, r, L.RETURN_LANE, sc[1], { kind: 'env', loop: 8, envelopes: { 'dev:reverb:size': [[0, 0.2], [4, 0.9]] } });
    L.setSceneTempo(w, r, sc[1], { bpm: 128, beats: 6, unit: 8 });
    L.setSceneFollow(w, r, sc[2], { on: true, a: 'next', time: 8 });
    return packed(w, r);
  });
}

// Every saved track as lite.js setTrack writes it (what Rust's setAutomation, which writes only
// the automation, keeps byte for byte; a track saved otherwise, such as after tracks moved and
// its colour became its lane's own, keeps its other fields as saved: the same track).
function normalTracks(w, r) {
  for (const t of M.roomOf(w, r).tracks || []) if (Number.isInteger(t?.lane)) L.setTrack(w, r, t.lane, {});
}
const FIXTURES = () => [
  ['time song 1', timeSong(1)],
  ['time song 2', timeSong(2)],
  ['rich song 5, tracks in normal form', inStep(5, () => { const s = richSong(5, 150); normalTracks(s.world, s.roomId); return packed(s.world, s.roomId); })],
  ['rich song 8, tracks in normal form', inStep(8, () => { const s = richSong(8, 150); normalTracks(s.world, s.roomId); return packed(s.world, s.roomId); })],
  ['plain song', inStep(3, () => { const w = M.emptyWorld(); const r = M.makeRoom(w, { title: 'Plain' }, NOW).id; return packed(w, r); })],
];

// ---- Commands ----

const pick = (R, a) => (a.length ? a[R.int(a.length)] : undefined);
const WRONG = [null, 'x', -3, 1e9, 0.5, [], {}, true];
const wrong = (R) => WRONG[R.int(WRONG.length)];

function randomPoints(R, key) {
  const n = R.int(7);
  const pts = Array.from({ length: n }, () => {
    const p = [Math.round(R.range(-1, 30) * 10000) / 10000, key === 'pan' ? R.range(-1.5, 1.5) : R.range(-1, 5)];
    if (R() < 0.3) p.push(Math.round(R.range(-1.5, 1.5) * 1000) / 1000);
    return p;
  });
  if (R() < 0.1) pts.push(['x', 1], [2]);
  return pts;
}

function randomCommand(R, w) {
  const room = w.rooms[0];
  const ses = L.sessionOf(room);
  const scenes = ses.scenes.map((s) => s.id);
  const filled = Object.entries(ses.slots).flatMap(([lane, row]) => Object.keys(row).map((scene) => ({ lane: Number(lane), scene })));
  const withTakes = Object.entries(ses.slots).flatMap(([lane, row]) => Object.entries(row).filter(([, x]) => x.takes).map(([scene, x]) => ({ lane: Number(lane), scene, x })));
  const markers = (room.markers || []).map((m) => m.id);
  const tracks = L.tracksOf(w, room.id);
  const lane = () => (R() < 0.9 ? R.int(tracks.length + 1) : pick(R, [-1, 0.5, 600, '2']));
  const slotLane = () => pick(R, [R.int(tracks.length + 1), L.RETURN_LANE, L.RETURN_LANE + 1, L.RETURN_LANE + 9, 1, 3]);
  const keyFor = (l) => {
    const devs = tracks[l]?.devices || [];
    const d = pick(R, devs);
    const params = d ? L.kindParams(d.kind) : [];
    return pick(R, [
      'gain', 'pan', 'sendA', 'sendB', 'eqLow', 'compThreshold', 'nope', 'plug:0:3', 'plug:-1:12', 'plug:12:1',
      ...(d && params.length ? [L.devKey(d.id, pick(R, params).field)] : []),
      ...Object.keys(tracks[l]?.automation || {}),
    ]);
  };
  const ptsNow = Array.isArray(room.tempo?.points) ? room.tempo.points.length : 0;
  const slotOf = (R2) => pick(R2, [
    { kind: 'midi', name: `M${R2.int(9)}`, notes: notes(R2), loop: pick(R2, [1, 4, 6.5, 0, 'x']), ...(R2() < 0.3 ? { cc: { cc1: [[0, 10], [1, 100.6]] } } : {}), ...(R2() < 0.3 ? { groove: 'swing16-62' } : {}) },
    { kind: 'audio', media: `m-${R2.int(4)}`, seconds: R2.range(0, 8), offset: R2.range(0, 2), len: R2.range(0, 6), gain: R2.range(0, 5), fadeIn: 0.1, warp: { on: R2() < 0.5, bpm: 90 }, launch: { quant: pick(R2, ['global', '1/8T', 'nope']), legato: true } },
    { kind: 'env', name: 'E', loop: R2.int(16), envelopes: { gain: [[0, 1], [2, 0.5]] }, envLoop: pick(R2, [2, 0, 'x']) },
    { kind: 'audio' },
    { kind: 'midi', notes: notes(R2), takes: [{ id: 'k1', notes: notes(R2) }, { id: 'k1' }, null, { id: 'k2', name: '' }], comp: [{ from: 1, to: 3, take: 'k2' }] },
    null,
  ]);
  const C = [
    () => ({ cmd: 'setTempo', changes: pick(R, [{ bpm: R.range(40, 200) }, { bpm: Math.round(R.range(60, 180)) }, { beats: R.int(9), unit: pick(R, [4, 8, 3, 16]) }, { startOffset: R.range(-1, 2) }, { ramp: R() < 0.5 }, { bpm: wrong(R) }]) }),
    () => ({ cmd: 'addTempoPoint', b: pick(R, [R.int(40) / 4, R.range(0, 30), 0, -2]), bpm: R.range(30, 300), ...(R() < 0.4 ? { ramp: true } : {}) }),
    () => ({ cmd: 'moveTempoPoint', i: R.int(ptsNow + 2), ...(R() < 0.7 ? { b: R.range(0, 30) } : {}), ...(R() < 0.6 ? { bpm: R.range(40, 200) } : {}) }),
    () => ({ cmd: 'removeTempoPoint', i: R.int(ptsNow + 2) }),
    () => ({ cmd: 'setTempoRamp', i: R.int(ptsNow + 2), ramp: R() < 0.5 }),
    () => ({ cmd: 'setTimeSig', bar: pick(R, [1, 2, 3, 5, 9, 2.6]), beats: 1 + R.int(12), ...(R() < 0.5 ? { unit: pick(R, [2, 4, 8, 16, 6]) } : {}) }),
    () => ({ cmd: 'removeTimeSig', bar: pick(R, [2, 3, 5]) }),
    () => ({ cmd: 'addSection', t: R.range(-2, 200), ...(R() < 0.7 ? { name: pick(R, ['Verse', '  Chorus ', '']) } : {}) }),
    () => ({ cmd: 'moveSection', id: pick(R, markers), t: R.range(-5, 300) }),
    () => ({ cmd: 'renameSection', id: pick(R, markers), name: pick(R, ['Bridge', '   ', 'Outro', '']) }),
    () => ({ cmd: 'setLoop', changes: pick(R, [{ start: R.range(0, 10), end: R.range(0, 20), on: true }, { on: R() < 0.5 }, { punchIn: R() < 0.5 }, { punchOut: true, end: R.range(0, 40) }, { start: 'x' }]) }),
    () => ({ cmd: 'addScene', ...(R() < 0.6 ? { index: pick(R, [0, 2, 100, -1, R.int(scenes.length + 1)]) } : {}), ...(R() < 0.4 ? { name: pick(R, ['Drop', null, '']) } : {}) }),
    () => ({ cmd: 'renameScene', id: pick(R, scenes), name: pick(R, [' Intro ', '', 'B'.repeat(70)]) }),
    () => ({ cmd: 'deleteScene', id: pick(R, scenes) }),
    () => ({ cmd: 'duplicateScene', id: pick(R, scenes) }),
    () => ({ cmd: 'setSceneTempo', id: pick(R, scenes), changes: pick(R, [{ bpm: R.range(10, 300) }, { bpm: null }, { beats: 1 + R.int(9), unit: pick(R, [8, 4, null]) }, { beats: null }, { unit: 16 }]) }),
    () => ({ cmd: 'setSceneFollow', id: pick(R, scenes), changes: pick(R, [{ on: R() < 0.7 }, { a: pick(R, ['any', 'nope', 'stop']), chanceA: R.int(120) }, { time: R.range(0, 40) }]) }),
    () => ({ cmd: 'setSessionQuant', quant: pick(R, ['1/16', 'none', '2', 'bogus']) }),
    () => ({ cmd: 'setSlot', lane: slotLane(), scene: pick(R, [...scenes, 'nope']), slot: slotOf(R) }),
    () => { const s = pick(R, filled); return { cmd: 'clearSlot', lane: s?.lane ?? 0, scene: s?.scene ?? 'x' }; },
    () => { const s = pick(R, filled); return { cmd: R() < 0.5 ? 'copySlot' : 'moveSlot', from: { lane: s?.lane ?? 0, scene: s?.scene ?? 'x' }, to: { lane: slotLane(), scene: pick(R, scenes) } }; },
    () => { const s = pick(R, filled); return { cmd: 'updateSlot', lane: s?.lane ?? 0, scene: s?.scene ?? 'x', changes: pick(R, [{ notes: notes(R) }, { name: 'Renamed' }, { loop: R.range(0, 9) }, { gain: R.range(0, 2) }, { launch: { mode: 'toggle' } }, { follow: { on: true, a: 'jump', jumpA: pick(R, scenes) } }, { envelopes: { gain: [[0, 0.5]] }, envLoop: 2 }, { groove: '' }, { name: null }]) }; },
    () => { const s = pick(R, withTakes); const t = s?.x.takes.map((k) => k.id) || []; return { cmd: 'setSlotComp', lane: s?.lane ?? 0, scene: s?.scene ?? 'x', changes: { comp: [{ from: 0, to: R.range(0, 4), take: pick(R, t) }, { from: 1, to: 9, take: pick(R, t) }], ...(s?.x.kind === 'audio' && R() < 0.6 ? { media: 'm-comp', seconds: R.range(1, 6) } : {}), ...(s?.x.kind === 'midi' && R() < 0.5 ? { notes: notes(R) } : {}) } }; },
    () => { const s = pick(R, withTakes); return { cmd: 'consolidateComp', lane: s?.lane ?? 0, scene: s?.scene ?? 'x' }; },
    () => ({ cmd: 'newSlot', lane: slotLane(), scene: pick(R, scenes), kind: pick(R, ['midi', 'env', 'nope']) }),
    () => { const l = lane(); return { cmd: 'setAutomation', lane: l, key: keyFor(l), points: randomPoints(R, 'gain') }; },
    () => { const l = lane(); return { cmd: 'setAutomation', lane: l, key: keyFor(l), points: R() < 0.5 ? [] : randomPoints(R, 'pan') }; },
  ];
  return JSON.parse(JSON.stringify(C[R.int(C.length)]()));
}

// The same command through lite.js.
function jsExec(w, r, c, now) {
  switch (c.cmd) {
    case 'setTempo': return L.setTempo(w, r, c.changes);
    case 'addTempoPoint': return L.addTempoPoint(w, r, c.b, c.bpm, c.ramp);
    case 'moveTempoPoint': return L.moveTempoPoint(w, r, c.i, { b: c.b, bpm: c.bpm });
    case 'removeTempoPoint': return L.removeTempoPoint(w, r, c.i);
    case 'setTempoRamp': return L.setTempoRamp(w, r, c.i, c.ramp);
    case 'setTimeSig': return L.setTimeSig(w, r, c.bar, c.beats, c.unit);
    case 'removeTimeSig': return L.removeTimeSig(w, r, c.bar);
    case 'addSection': return L.addSection(w, r, c.t, c.name);
    case 'moveSection': return L.moveSection(w, r, c.id, c.t);
    case 'renameSection': return L.renameSection(w, r, c.id, c.name);
    case 'setLoop': return L.setLoop(w, r, c.changes);
    case 'addScene': return L.addScene(w, r, { index: c.index, name: c.name }, now);
    case 'renameScene': return L.renameScene(w, r, c.id, c.name);
    case 'deleteScene': return L.deleteScene(w, r, c.id);
    case 'duplicateScene': return L.duplicateScene(w, r, c.id, now);
    case 'setSceneTempo': return L.setSceneTempo(w, r, c.id, c.changes);
    case 'setSceneFollow': return L.setSceneFollow(w, r, c.id, c.changes);
    case 'setSessionQuant': return L.setSessionQuant(w, r, c.quant);
    case 'setSlot': return L.setSlot(w, r, c.lane, c.scene, c.slot);
    case 'clearSlot': return L.clearSlot(w, r, c.lane, c.scene);
    case 'copySlot': return L.copySlot(w, r, c.from, c.to, !!c.move);
    case 'moveSlot': return L.moveSlot(w, r, c.from, c.to);
    case 'updateSlot': return L.updateSlot(w, r, c.lane, c.scene, c.changes);
    case 'setSlotComp': return L.setSlotComp(w, r, c.lane, c.scene, c.changes);
    case 'consolidateComp': return L.consolidateComp(w, r, c.lane, c.scene, now);
    case 'newSlot': {
      const room = M.roomOf(w, r);
      const x = c.kind === 'midi' ? L.emptyMidiSlot(room) : c.kind === 'env' ? L.emptyEnvSlot(room) : undefined;
      return L.setSlot(w, r, c.lane, c.scene, x);
    }
    case 'setAutomation': return L.setAutomation(w, r, c.lane, c.key, c.points);
    default: throw new Error(`no JS for ${c.cmd}`);
  }
}
// What a command gives, as JSON (undefined and null alike; setAutomation's normalised track
// is JS's own: Rust gives the automation).
const result = (c, v) => (c.cmd === 'setAutomation' ? JSON.stringify(v == null ? null : v.automation ?? v) : JSON.stringify(v ?? null));

function runSequence(name, text, seed, steps) {
  const R = rng(seed);
  let counter = 0;
  clock.now = NOW;
  const js = inStep(1, (c) => { counter = c; return jsOpen(text); });
  const w = js.w, r = js.roomId;
  const rs = lib.open(text, NOW, 1, counter);
  same(snap(w), rs.snapshot(), `${name} opened`);
  const ids = 2000 + seed;
  rs.seed(ids, counterNow());
  const idRng = rng(ids);
  const undos = [], redos = [];
  const restore = (t) => { const s = JSON.parse(t); w.rooms[0] = s.room; w.items = s.items; w.links = s.links; w.comments = s.comments; };
  const did = { cmd: 0, undo: 0, redo: 0, noop: 0, by: {} };
  Math.random = idRng;
  try {
    for (let i = 0; i < steps; i++) {
      clock.now = NOW + i * 1000;
      Date.now = () => clock.now;
      const roll = R();
      let what;
      if (roll < 0.1) {
        what = 'undo';
        const s = undos.pop();
        if (s) { redos.push(snap(w)); restore(s); did.undo++; }
        assert.equal(rs.undo() !== null, !!s, `${name} #${i}: undo agrees`);
      } else if (roll < 0.16) {
        what = 'redo';
        const s = redos.pop();
        if (s) { undos.push(snap(w)); restore(s); did.redo++; }
        assert.equal(rs.redo() !== null, !!s, `${name} #${i}: redo agrees`);
      } else {
        const c = randomCommand(R, w);
        c.now = clock.now;
        what = JSON.stringify(c);
        const before = snap(w);
        const jsOut = jsExec(w, r, c, clock.now);
        let rsOut;
        if (jsOut === 'refused') {
          assert.throws(() => rs.apply(c), `${name} #${i}: Rust refuses ${what}`);
          continue;
        }
        try { rsOut = rs.apply(c); } catch (e) { assert.ok(false, `${name} #${i}: Rust refused ${what}: ${e.message}`); }
        if (c.cmd !== 'setAutomation' || jsOut == null) same(result(c, jsOut), result(c, rsOut), `${name} #${i} result of ${what}`);
        if (snap(w) !== before) { undos.push(before); if (undos.length > 200) undos.shift(); redos.length = 0; did.cmd++; did.by[c.cmd] = (did.by[c.cmd] || 0) + 1; } else did.noop++;
      }
      same(snap(w), rs.snapshot(), `${name} #${i} after ${what}`);
      assert.deepEqual(rs.history(), { undo: undos.length, redo: redos.length }, `${name} #${i}: history after ${what}`);
    }
    const start = undos.length ? undos[0] : snap(w);
    while (rs.undo() !== null) { /* back */ }
    while (undos.length) { redos.push(snap(w)); restore(undos.pop()); }
    same(start, rs.snapshot(), `${name}: all undone`);
    while (rs.redo() !== null) { /* forward */ }
    while (redos.length) { undos.push(snap(w)); restore(redos.pop()); }
    same(snap(w), rs.snapshot(), `${name}: all redone`);
  } finally {
    Math.random = real.random;
    Date.now = real.now;
    rs.close();
  }
  return did;
}

check('time, session and automation commands: JS and Rust identical after every step, undo and redo', () => {
  const total = { cmd: 0, undo: 0, redo: 0, noop: 0, by: {} };
  for (let n = 0; n < RUNS; n++) {
    for (const [i, [name, text]] of FIXTURES().entries()) {
      const d = runSequence(name, text, 31 + i + 100 * n, 500);
      for (const k of ['cmd', 'undo', 'redo', 'noop']) total[k] += d[k];
      for (const [k, v] of Object.entries(d.by)) total.by[k] = (total.by[k] || 0) + v;
    }
  }
  console.log(`  ${total.cmd} edits, ${total.noop} that changed nothing, ${total.undo} undos, ${total.redo} redos: identical after each`);
  console.log(`  by command: ${Object.entries(total.by).sort().map(([k, v]) => `${k} ${v}`).join(', ')}`);
  for (const k of ['setTempo', 'addTempoPoint', 'setTimeSig', 'addSection', 'setLoop', 'addScene', 'setSlot', 'updateSlot', 'setSlotComp', 'setAutomation']) assert.ok(total.by[k] > 0, `${k} was tried`);
});

// A song whose tracks aren't all saved in normal form (tracks moved, devices added and taken
// away): Rust writes only the automation, so the saved text may differ, but every track is
// the same track (lite.js tracksOf, what the page and the engine read).
check('automation on tracks saved otherwise: the same tracks as lite.js makes', () => {
  for (const seed of [5, 9, 12]) {
    const text = inStep(seed, () => { const s = richSong(seed, 200); return packed(s.world, s.roomId); });
    const js = inStep(1, () => jsOpen(text));
    const rs = lib.open(text, NOW);
    const R = rng(seed);
    for (let i = 0; i < 120; i++) {
      const c = randomCommand(R, js.w);
      if (c.cmd !== 'setAutomation') continue;
      if (jsExec(js.w, js.roomId, c, NOW) === 'refused') continue;
      rs.apply({ ...c, now: NOW });
    }
    const s = JSON.parse(rs.snapshot());
    rs.close();
    const view = (room) => { const w = { format: 2, rooms: [room], items: js.w.items, links: [], comments: [] }; return JSON.stringify(L.tracksOf(w, room.id)); };
    same(view(js.w.rooms[0]), view(s.room), `rich song ${seed}: tracks`);
  }
});

// ---- Speed: automation edits in a 500-track song ----

check('automation in a 500-track song: a Rust command per edit, timed against the JS edit and its diff', () => {
  const w = M.emptyWorld();
  const r = M.makeRoom(w, { title: 'Big' }, NOW).id;
  for (let l = 0; l < 500; l++) L.setTrack(w, r, l, { name: `T${l}`, ...(l % 2 ? { instrument: L.synthOf(null) } : {}) });
  for (let l = 0; l < 500; l += 5) L.setAutomation(w, r, l, 'gain', [[0, 1], [4, 0.5]]);
  const text = packed(w, r);
  const s = lib.open(text, NOW);
  const N = 400;
  const t0 = performance.now();
  for (let i = 0; i < N; i++) s.apply({ cmd: 'setAutomation', lane: (i * 7) % 500, key: 'pan', points: [[0, -1], [i % 9, 1, 0.3]] });
  const rsMs = performance.now() - t0;
  s.close();
  // The JS edit, and the JSON of the tracks the page compared to hand it over (songstore diff).
  const t1 = performance.now();
  for (let i = 0; i < N; i++) {
    L.setAutomation(w, r, (i * 7) % 500, 'pan', [[0, -1], [i % 9, 1, 0.3]]);
    M.roomOf(w, r).tracks.map((x) => JSON.stringify(x));
  }
  const jsMs = performance.now() - t1;
  console.log(`  500 tracks, ${N} automation edits: Rust (wasm, JSON in and out) ${(rsMs / N).toFixed(3)} ms each; JS edit + diff ${(jsMs / N).toFixed(3)} ms each`);
  assert.ok(rsMs / N < 5, `an automation edit took ${rsMs / N} ms`);
});
