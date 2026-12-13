// M30 songreturns: the return tracks, the master, freeze and flatten as ripple-song commands
// (engine/crates/ripple-song/src/cmd/returns.rs, cmd/freeze.rs; setAutomation and
// setTrackDelay on returns and the master) against the core/lite.js functions they stand in for,
// which stay only as this test's oracle: random sequences of setReturn, addReturn, removeReturn,
// setMaster, setAutomation (returns, master, tracks' sends), setTrackDelay (returns), setFrozen
// and flattenTrack (tracks and groups), with undo and redo, must leave JS and Rust
// byte-identical after every step. Needs scripts/build-web.sh first (CI builds it).
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import { pack, unpack } from '../bundle.js';
import { tidyBundle } from '../tidy.js';
import { loadSong } from '../song-wasm.js';
import { deviceSchema, deviceHook } from '../song-devices.js';
import { rng, richSong } from './random-song.js';

const WASM = new URL('../../app/web/ripple_song.wasm', import.meta.url);
const have = existsSync(WASM);
if (!have && process.env.CI) throw new Error('app/web/ripple_song.wasm is missing: run scripts/build-web.sh');
const lib = have ? await loadSong(readFileSync(WASM)) : null;
lib?.useDevices(deviceSchema(), deviceHook);
const check = have ? test : (name) => test(`${name} (skipped: no app/web/ripple_song.wasm; run scripts/build-web.sh)`, () => {});

const NOW = 1765000000000;
const RUNS = Number(process.env.SONG_RS_RUNS) || 1;
const R0 = L.RETURN_LANE, MASTER = L.MASTER_LANE;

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
  assert.equal(`${what} …${b.slice(Math.max(0, i - 200), i + 200)}`, `${what} …${a.slice(Math.max(0, i - 200), i + 200)}`, `${what}: JS and Rust differ at ${i}`);
}
function jsOpen(text) {
  const b = tidyBundle(unpack(text));
  const w = M.mend({ format: 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments });
  const room = w.rooms[0];
  if (Array.isArray(room.midi)) room.midi = L.midiClipsOf(w, room.id);
  return { w, roomId: room.id };
}
const snap = (w) => JSON.stringify({ room: w.rooms[0], items: w.items, links: w.links, comments: w.comments });
const packed = (w, r) => pack({ room: M.roomOf(w, r), items: M.itemsIn(w, r), links: M.linksIn(w, r), comments: M.commentsIn(w, r) }, {});

// A song with what these edits meet: tracks sending to the returns (and automating sends),
// Audio From a return, an instrument track with MIDI clips and Session slots, recordings, a
// group with its tracks, three returns (sends between them, automation, envelope slots), the
// master; variant 1 gives the returns and the master devices lists; variant 2 is a fuzzed rich
// song; variant 0 a new song.
function startSong(variant) {
  return inStep(variant + 11, () => {
    if (variant === 2) { const x = richSong(variant + 70, 150); return packed(x.world, x.roomId); }
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Returns' }, NOW).id;
    if (variant === 0) return packed(w, r);
    L.setTrack(w, r, 0, { sends: [0.5, 0.3], name: 'Drums' });
    L.setAutomation(w, r, 0, 'sendB', [[0, 0.2], [2, 0.8]]);
    L.setAutomation(w, r, 1, 'sendA', [[0, 0.1], [4, 0.6]]);
    L.setAutomation(w, r, 1, 'gain', [[0, 1], [4, 0.6]]);
    L.setTrack(w, r, 2, { input: { from: R0 + 1, tap: 'post' } });
    L.setTrack(w, r, 3, { instrument: L.synthOf(null), name: 'Keys', sends: [0, 0, 0.7] });
    L.addMidiClip(w, r, { lane: 3, at: 0, len: 2, notes: [{ p: 60, t: 0, d: 1, v: 100 }] }, NOW);
    L.addMidiClip(w, r, { lane: 3, at: 4, len: 2, notes: [{ p: 64, t: 1, d: 1, v: 90 }] }, NOW);
    for (const [lane, at] of [[0, 0], [1, 2], [4, 1], [6, 3], [7, 0]]) M.makeItem(w, r, { kind: 'memo', media: `m-${lane}`, mime: 'audio/wav', seconds: 4, takeName: 'Take 1', text: `Rec ${lane}`, at, lane }, NOW);
    L.groupTracks(w, r, [6, 7]);
    L.addReturn(w, r, 'delay');
    L.setReturn(w, r, 0, { sends: [0, 0.4, 0.2] });
    L.setAutomation(w, r, R0 + 2, 'gain', [[0, 0.5], [3, 1]]);
    L.setAutomation(w, r, R0 + 1, 'sendC', [[0, 0.5], [3, 1]]);
    L.setAutomation(w, r, MASTER, 'gain', [[0, 1], [8, 0.7]]);
    const sc = L.sessionOf(M.roomOf(w, r)).scenes.map((s) => s.id);
    L.setSlot(w, r, 3, sc[0], { kind: 'midi', name: 'Loop', loop: 4, notes: [{ p: 62, t: 0, d: 1, v: 100 }] });
    L.setSlot(w, r, 3, sc[1], { kind: 'midi', name: 'Other', loop: 2, notes: [{ p: 67, t: 0, d: 1, v: 100 }] });
    L.setSlot(w, r, R0 + 1, sc[0], { kind: 'env', loop: 8, envelopes: { gain: [[0, 0.2], [4, 0.9]] } });
    L.setSlot(w, r, R0 + 2, sc[1], { kind: 'env', loop: 4, envelopes: { gain: [[0, 0.3]] } });
    L.setTrack(w, r, 4, { trackDelay: 12 });
    if (variant === 1) {
      L.insertDevice(w, r, R0, 'eq8');
      L.insertDevice(w, r, MASTER, 'saturator');
      L.setTrack(w, r, 5, { input: { from: R0 + 2 } });
    }
    return packed(w, r);
  });
}

// A freeze's render for track `lane`, as freeze.js makes one: the recording, how it follows the
// tempo, its attacks, and a recording for each of its Session slots (keyed to the slot).
function renderOf(R, w, r, lane) {
  const room = M.roomOf(w, r);
  const row = L.sessionOf(room).slots[lane] || {};
  const slots = {};
  for (const [id, x] of Object.entries(row)) if (R() < 0.8) slots[id] = { media: `m-fz-${lane}-${id}`, len: 2 + R.int(4), bpm: 90 + R.int(60), key: R() < 0.9 ? L.frozenSlotKey(x) : 'stale' };
  const media = R() < 0.85 ? `m-fz-${lane}` : null;
  return {
    ...(media ? { media, at: R() < 0.8 ? 0 : -1, len: 2 + R.int(10) } : {}),
    ...(media && R() < 0.6 ? { warp: { bpm: 100 + R.int(40), ...(R() < 0.4 ? { markers: [{ s: 0, b: 0 }, { s: 2, b: 4 }] } : {}) } } : {}),
    ...(media && R() < 0.5 ? { hits: [0, 1.5, 1.5, 0.75, 99] } : {}),
    ...(Object.keys(slots).length || R() < 0.2 ? { slots } : {}),
  };
}

function randomCommand(R, w, r) {
  const pick = (a) => (a.length ? a[R.int(a.length)] : undefined);
  const room = M.roomOf(w, r);
  const rets = L.returnsOf(room);
  const tracks = L.tracksOf(w, r);
  const index = () => (R() < 0.9 ? R.int(rets.length + 1) : pick([-1, 9, 1.5]));
  const ownerLane = () => pick([...rets.map((x) => x.lane), MASTER, MASTER, R0 + 7]);
  const keyOf = (lane) => {
    const o = L.ownerOf(w, r, lane);
    const devs = o ? L.flatDevices(o.devices) : [];
    const d = pick(devs.filter((x) => L.kindParams(x.kind).length));
    return pick(['gain', 'gain', 'pan', 'sendA', 'sendB', 'sendC', 'sendD', 'nope', ...(d ? [L.devKey(d.id, pick(L.kindParams(d.kind)).field), L.devKey(d.id, pick(L.kindParams(d.kind)).field)] : [])]);
  };
  const points = () => (R() < 0.2 ? [] : Array.from({ length: 1 + R.int(4) }, () => [R.range(-1, 20), R.range(-2, 3), ...(R() < 0.3 ? [R.range(-1, 1)] : [])]));
  const frozen = tracks.filter((t) => t.frozen).map((t) => t.lane);
  const groups = tracks.filter((t) => t.group).map((t) => t.lane);
  const lane = () => (tracks.length ? R.int(tracks.length) : 0);
  const C = [
    () => ({ cmd: 'setReturn', index: index(), changes: pick([{ gain: R.range(-1, 5) }, { pan: R.range(-2, 2) }, { mute: R() < 0.5 }, { solo: R() < 0.5 }, { name: pick([' Verb ', '', 'X'.repeat(70)]) }, { color: '#123456' }, { sends: [R.range(0, 1), R.range(0, 1.5), R.range(0, 1), 0.2] }, { sendsPre: [true, R() < 0.5, true] }, { xfade: pick(['A', 'B', null, 'C']) }, { extOut: R.int(10) }, { trackDelay: R.range(-1500, 1500) }, { gain: 0.5, mute: true }]) }),
    () => ({ cmd: 'addReturn', ...(R() < 0.7 ? { kind: pick(['reverb', 'delay', 'nope']) } : {}) }),
    () => ({ cmd: 'removeReturn', index: index() }),
    () => ({ cmd: 'setMaster', changes: pick([{ gain: R.range(-1, 5) }, { crossfader: R.range(-2, 2) }, { gain: null }, { gain: 'x' }, { gain: 0.8, crossfader: 0.3 }]) }),
    () => { const l = ownerLane(); return { cmd: 'setAutomation', lane: l, key: keyOf(l), points: points() }; },
    () => { const l = ownerLane(); return { cmd: 'setAutomation', lane: l, key: keyOf(l), points: points() }; },
    () => ({ cmd: 'setTrackDelay', lane: pick([...rets.map((x) => x.lane), R0 + 7]), ms: pick([R.range(-1500, 1500), 0, 'x']) }),
    () => { const l = pick([...groups, ...groups, lane(), lane()]) ?? 0; const members = {}; for (const m of L.groupMembers(tracks, l)) if (R() < 0.6) members[m] = renderOf(R, w, r, m); return { cmd: 'setFrozen', lane: l, frozen: renderOf(R, w, r, l), members }; },
    () => ({ cmd: 'setFrozen', lane: pick([...frozen, lane()]) ?? 0, frozen: null }),
    () => ({ cmd: 'flattenTrack', lane: pick([...frozen, ...frozen, lane()]) ?? 0, ...(R() < 0.5 ? { seconds: R.range(1, 12) } : {}) }),
    () => ({ cmd: 'flattenTrack', lane: pick([...frozen, ...frozen, lane()]) ?? 0 }),
  ];
  return JSON.parse(JSON.stringify(C[R.int(C.length)]()));
}

function jsExec(w, r, c) {
  switch (c.cmd) {
    case 'setReturn': return L.setReturn(w, r, c.index, c.changes);
    case 'addReturn': return L.addReturn(w, r, c.kind);
    case 'removeReturn': return L.removeReturn(w, r, c.index);
    case 'setMaster': return L.setMaster(w, r, c.changes);
    case 'setAutomation': return L.setAutomation(w, r, c.lane, c.key, c.points);
    case 'setTrackDelay': return L.setTrack(w, r, c.lane, { trackDelay: c.ms });
    case 'setFrozen': return L.setFrozen(w, r, c.lane, c.frozen, c.members);
    case 'flattenTrack': return L.flattenTrack(w, r, c.lane, c.seconds != null ? { seconds: c.seconds } : {});
    default: throw new Error(`no JS for ${c.cmd}`);
  }
}

// What a command gives that the page reads: addReturn's index, removeReturn's yes or no,
// flattenTrack's clip (its id) or true.
function result(c, x) {
  if (c.cmd === 'addReturn' || c.cmd === 'removeReturn') return JSON.stringify(x ?? null);
  if (c.cmd === 'flattenTrack') return x == null ? 'null' : x === true ? 'true' : (x.value ?? x).id;
  return null;
}

function runSequence(name, text, seed, steps, counts) {
  const R = rng(seed);
  let counter = 0;
  clock.now = NOW;
  const js = inStep(1, (c) => { counter = c; return jsOpen(text); });
  const w = js.w, r = js.roomId;
  const rs = lib.open(text, NOW, 1, counter);
  same(snap(w), rs.snapshot(), `${name} opened`);
  const ids = 5000 + seed;
  rs.seed(ids, counterNow());
  const idRng = rng(ids);
  const undos = [], redos = [];
  const restore = (t) => { const s = JSON.parse(t); w.rooms[0] = s.room; w.items = s.items; w.links = s.links; w.comments = s.comments; };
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
        if (s) { redos.push(snap(w)); restore(s); }
        assert.equal(rs.undo() !== null, !!s, `${name} #${i}: undo agrees`);
      } else if (roll < 0.16) {
        what = 'redo';
        const s = redos.pop();
        if (s) { undos.push(snap(w)); restore(s); }
        assert.equal(rs.redo() !== null, !!s, `${name} #${i}: redo agrees`);
      } else {
        const c = randomCommand(R, w, r);
        c.now = clock.now;
        what = JSON.stringify(c).slice(0, 600);
        const before = snap(w);
        const group = c.cmd === 'flattenTrack' && !!L.tracksOf(w, r)[c.lane]?.group;
        const jr = jsExec(w, r, c);
        // Through JSON, as the page's copy holds it (no undefined fields).
        restore(snap(w));
        let rr;
        try { rr = rs.apply(c); } catch (e) { assert.ok(false, `${name} #${i}: Rust refused ${what}: ${e.message}`); }
        assert.equal(result(c, rr), result(c, jr), `${name} #${i}: ${c.cmd} returns alike`);
        if (snap(w) !== before) { counts[c.cmd] = (counts[c.cmd] || 0) + 1; if (group) counts.flattenGroup = (counts.flattenGroup || 0) + 1; undos.push(before); if (undos.length > 200) undos.shift(); redos.length = 0; }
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
}

check('returns, master, freeze and flatten: Rust against lite.js, random sequences with undo and redo', () => {
  const counts = {};
  for (let run = 0; run < RUNS; run++) {
    for (const variant of [0, 1, 2]) {
      const text = startSong(variant);
      for (let k = 0; k < 3; k++) runSequence(`song ${variant} seed ${run * 100 + variant * 10 + k + 1}`, text, run * 100 + variant * 10 + k + 1, 150, counts);
    }
  }
  console.log(`  edits made (and compared): ${Object.entries(counts).map(([c, n]) => `${c} ${n}`).join(', ')}`);
  for (const c of ['setReturn', 'addReturn', 'removeReturn', 'setMaster', 'setAutomation', 'setTrackDelay', 'setFrozen', 'flattenTrack', 'flattenGroup']) assert.ok(counts[c] > 0, `${c} was exercised`);
});

check('frozenSlotKey: Rust hashes a slot as lite.js does', () => {
  const text = startSong(1);
  const { w, roomId: r } = inStep(1, () => jsOpen(text));
  const rs = lib.open(text, NOW, 1, 0);
  try {
    const row = L.sessionOf(M.roomOf(w, r)).slots[3];
    const [id, slot] = Object.entries(row)[0];
    // Frozen with only that slot's recording: flatten keeps it (the key matched) as an audio slot.
    const frozen = { slots: { [id]: { media: 'm-slot', len: 3, bpm: 100, key: L.frozenSlotKey({ ...slot, name: 'ü→😀' }) } } };
    rs.apply({ cmd: 'setFrozen', lane: 3, frozen });
    assert.equal(rs.apply({ cmd: 'flattenTrack', lane: 3 }), true);
    const s = JSON.parse(rs.snapshot()).room.session.slots['3'];
    assert.equal(s[id].kind, 'audio');
    assert.equal(s[id].media, 'm-slot');
  } finally {
    rs.close();
  }
});

check('setReturn and setMaster refuse what isn\'t a mixer field (devices: the device commands)', () => {
  const rs = lib.open(startSong(1), NOW, 1, 0);
  try {
    assert.throws(() => rs.apply({ cmd: 'setReturn', index: 0, changes: { eq: { low: 3 } } }));
    assert.throws(() => rs.apply({ cmd: 'setMaster', changes: { limiter: { on: true } } }));
    assert.deepEqual(rs.history(), { undo: 0, redo: 0 }, 'no step');
    assert.equal(rs.apply({ cmd: 'setReturn', index: 5, changes: { gain: 1 } }), null, 'no such return');
  } finally {
    rs.close();
  }
});

check('a return keeps the fields no app here knows (lite.js drops them)', () => {
  const text = startSong(1);
  const b = JSON.parse(text);
  b.room.returns[1].futureField = { x: 1 };
  const rs = lib.open(JSON.stringify(b), NOW, 1, 0);
  try {
    rs.apply({ cmd: 'setReturn', index: 1, changes: { gain: 0.5 } });
    rs.apply({ cmd: 'removeReturn', index: 0 });
    const room = JSON.parse(rs.snapshot()).room;
    assert.deepEqual(room.returns[0].futureField, { x: 1 }, 'kept, and moved up with its return');
    assert.equal(room.returns[0].gain, 0.5);
  } finally {
    rs.close();
  }
});
