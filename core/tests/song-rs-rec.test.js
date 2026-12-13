// M30 songrec: recording and capture as ripple-song commands
// (engine/crates/ripple-song/src/cmd/rec.rs) against the JavaScript they replaced, kept as the
// oracle in core/tests/rec-oracle.js: random sequences of these commands (with tempo and
// session edits between them), with undo and redo, must leave JS and Rust byte-identical after
// every step and give the same answers. Needs scripts/build-web.sh first (CI builds it).
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import { pack, unpack } from '../bundle.js';
import { tidyBundle } from '../tidy.js';
import { loadSong } from '../song-wasm.js';
import { rng, richSong } from './random-song.js';
import * as O from './rec-oracle.js';

const WASM = new URL('../../app/web/ripple_song.wasm', import.meta.url);
const have = existsSync(WASM);
if (!have && process.env.CI) throw new Error('app/web/ripple_song.wasm is missing: run scripts/build-web.sh');
const lib = have ? await loadSong(readFileSync(WASM)) : null;
const check = have ? test : (name) => test(`${name} (skipped: no app/web/ripple_song.wasm; run scripts/build-web.sh)`, () => {});

const NOW = 1765000000000;
const RUNS = Number(process.env.SONG_RS_RUNS) || 1;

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

const beatNotes = (R, n = 5) => Array.from({ length: 1 + R.int(n) }, () => ({ p: 36 + R.int(48), t: R.int(16) / 4, d: 0.25 + R.int(4) / 4, v: 1 + R.int(127) }));

// A song to record into: instrument and audio tracks, a group, MIDI clips (one with clip
// envelopes and a groove, one starting into its notes), recordings (one warped, a take group),
// a tempo map, and a session with MIDI, audio and envelope slots, takes and comps.
function recSong(seed, { map = true } = {}) {
  return inStep(seed, () => {
    const R = rng(seed);
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Rec' }, NOW).id;
    L.setTrack(w, r, 1, { instrument: L.synthOf(null) });
    L.setTrack(w, r, 3, { instrument: L.synthOf(null), name: 'Keys' });
    L.setTrack(w, r, 5, { group: true });
    L.setTrack(w, r, 6, { output: 5, instrument: L.synthOf(null) });
    if (map) L.setTempo(w, r, { bpm: 97.3, ramp: true, points: [{ b: 6, bpm: 141, ramp: true }, { b: 13.5, bpm: 88 }], sigs: [{ bar: 3, beats: 7, unit: 8 }] });
    else L.setTempo(w, r, { bpm: 123 });
    const memo = M.makeItem(w, r, { kind: 'memo', media: 'm-a', mime: 'audio/wav', seconds: 6, at: 1.2345678, lane: 0, text: 'Vox' }, NOW);
    L.setWarp(w, memo.id, { on: true, bpm: 100 });
    M.updateItem(w, memo.id, { gain: 0.7, envelopes: { gain: [[0.5, 1], [2, 0.4]] }, envLoop: 2 }, NOW);
    M.makeItem(w, r, { kind: 'memo', media: 'm-b', mime: 'audio/wav', seconds: 3, at: 4, lane: 2 }, NOW);
    const g = L.addTakeGroup(w, r, { lane: 2, at: 9, takes: [{ media: 'm-t1', mime: 'audio/wav', seconds: 4 }, { media: 'm-t2', mime: 'audio/wav', seconds: 4 }], bpm: 110 }, NOW);
    if (g) L.compRange(w, r, g.id, g.takes[0].id, 10, 11, NOW);
    const a = L.addMidiClip(w, r, { lane: 1, at: 2.71828, len: 3, notes: beatNotes(R) });
    L.updateMidi(w, a.id, { cc: { cc1: [[0, 10], [2, 90]] }, envelopes: { gain: [[0.5, 1], [3, 0.2]] }, groove: 'swing16-62' });
    const b = L.addMidiClip(w, r, { lane: 3, at: 6, len: 4, notes: beatNotes(R), offset: 1 });
    L.updateMidi(w, b.id, { name: 'Off' });
    L.addMidiClip(w, r, { lane: 6, at: 0, len: 2, notes: beatNotes(R) });
    L.setAutomation(w, r, 0, 'gain', [[0, 1], [2.5, 0.3, 0.4], [5, 0.9]]);
    L.setLoop(w, r, { start: 2, end: 6, on: true });
    const ses = L.sessionOf(M.roomOf(w, r));
    const sc = ses.scenes.map((s) => s.id);
    L.setSlot(w, r, 1, sc[0], { kind: 'midi', name: 'Beat', notes: beatNotes(R), loop: 4, groove: 'swing16-62', envelopes: { gain: [[0, 1], [3, 0.5]] }, envLoop: 3 });
    L.setSlot(w, r, 1, sc[1], { kind: 'midi', name: 'Plain', notes: beatNotes(R), loop: 6.5 });
    L.setSlot(w, r, 1, sc[2], { kind: 'midi', name: 'Takes', notes: [], loop: 4, takes: [{ id: 't1', notes: beatNotes(R) }, { id: 't2', name: 'Two', notes: beatNotes(R) }], comp: [{ from: 0, to: 2, take: 't1' }, { from: 2, to: 4, take: 't2' }] });
    L.setSlot(w, r, 0, sc[0], { kind: 'audio', media: 'm-a', name: 'Loop', seconds: 4, loop: 8, gain: 0.5, fadeIn: 0.1, fadeOut: 0.2, warp: { on: true, bpm: 120 }, envelopes: { pan: [[0, -1], [2, 1]] } });
    L.setSlot(w, r, 2, sc[1], { kind: 'audio', media: 'm-s', name: 'Short', seconds: 1.5, loop: 4, warp: { on: false, bpm: 120 } });
    L.setSlot(w, r, 0, sc[3], { kind: 'audio', media: 'm-c', seconds: 5, gain: 0.8, warp: { on: true, bpm: 95 }, takes: [{ id: 'a1', media: 'm-c', seconds: 5 }, { id: 'a2', media: 'm-d', seconds: 4.5 }], comp: [{ from: 0, to: 1, take: 'a2' }, { from: 1, to: 3, take: 'a1' }] });
    L.setSlot(w, r, L.RETURN_LANE, sc[1], { kind: 'env', loop: 8, envelopes: { gain: [[0, 0.2], [4, 0.9]] } });
    return packed(w, r);
  });
}

const FIXTURES = () => [
  ['rec song 1 (tempo map)', recSong(1)],
  ['rec song 2 (steady tempo)', recSong(2, { map: false })],
  ['rich song 5', inStep(5, () => { const s = richSong(5, 120); return packed(s.world, s.roomId); })],
  ['plain song', inStep(3, () => { const w = M.emptyWorld(); const r = M.makeRoom(w, { title: 'Plain' }, NOW).id; return packed(w, r); })],
];

// ---- Commands ----

const pick = (R, a) => (a.length ? a[R.int(a.length)] : undefined);
const r6 = (x) => Math.round(x * 1e6) / 1e6;

// Notes as played: song seconds from `from` over `span`, some with expression.
function played(R, from, span, n = 8) {
  return Array.from({ length: R.int(n) }, () => {
    const note = { p: 30 + R.int(60), t: r6(from + R.range(-0.5, span)), d: r6(R.range(0.01, 1.5)), v: 1 + R.int(127) };
    if (R() < 0.2) note.x = { bend: [[0, 0], [r6(R.range(0, 0.5)), r6(R.range(-2, 2))]], ...(R() < 0.5 ? { pressure: [[0.1, 0.5]], slide: [[0, 0.2]] } : {}) };
    return note;
  });
}

function randomCommand(R, w) {
  const room = w.rooms[0];
  const ses = L.sessionOf(room);
  const scenes = ses.scenes.map((s) => s.id);
  const filled = Object.entries(ses.slots).flatMap(([lane, row]) => Object.entries(row).map(([scene, x]) => ({ lane: Number(lane), scene, x })));
  const withTakes = filled.filter((s) => s.x.takes);
  const tracks = L.tracksOf(w, room.id);
  const lanes = () => Array.from({ length: 1 + R.int(3) }, () => pick(R, [1, 3, 6, 0, 2, 5, R.int(tracks.length + 2)]));
  const clipIds = [...L.midiClipsOf(w, room.id).map((c) => c.id), ...L.clipsOf(w, room.id).map((c) => c.id), 'nope'];
  const C = [
    () => {
      const from = r6(R.range(0, 20));
      const to = r6(from + (R() < 0.85 ? R.range(0.2, 8) : pick(R, [-1, 0])));
      return { cmd: 'recordMidi', lanes: lanes(), from, to, notes: played(R, from, to - from), grid: pick(R, [0, 0.25, 1 / 3, 1, 0.125]), merge: R() < 0.6, name: pick(R, ['Recorded', 'Captured']), ...(R() < 0.7 ? { cc: pick(R, [{}, { cc1: [[0, 10], [1.5, 90]] }, { cc74: [[0.25, 64]], bend: [[0, 0], [1, 4000]] }]) } : {}) };
    },
    () => ({ cmd: 'captureLoop', lanes: lanes(), at: r6(R.range(0, 30)), bars: pick(R, [1, 2, 4, 8]), notes: beatNotes(R), ...(R() < 0.4 ? { bpm: pick(R, [96.5, 128, 140.2]) } : {}) }),
    () => ({ cmd: 'captureSlots', lanes: lanes(), notes: beatNotes(R), beats: pick(R, [0.25, 4, 6.5, 16]), from: R.int(scenes.length + 2) }),
    () => { const at = r6(R.range(0, 20)); const to = r6(at + R.range(0.1, 9)); return { cmd: 'captureSlots', lanes: lanes(), notes: played(R, at, to - at), at, to, grid: pick(R, [0, 0.25, 1 / 3]), from: R.int(scenes.length + 2) }; },
    () => {
      const at = Math.round(R.range(0, 20) * 48000);
      const span = R.range(1, 6);
      const passes = R() < 0.5 ? Array.from({ length: 2 + R.int(3) }, (_, k) => ({ from: Math.round(at + k * span * 48000), to: Math.round(at + (k + 1) * span * 48000) })) : [];
      return { cmd: 'recordSlot', lane: pick(R, [1, 3, 0, 6]), scene: pick(R, [...scenes, 'nope']), at, end: Math.round(at + span * 48000 * Math.max(1, passes.length)), rate: 48000, notes: played(R, 0, span * Math.max(1, passes.length)).map((n) => ({ ...n, t: Math.max(0, n.t) })), name: pick(R, ['Recording 3', undefined]), ...(passes.length ? { passes, pass: Math.round(span * 48000), take: R.int(passes.length) } : {}) };
    },
    () => ({ cmd: 'clipToSlot', id: pick(R, clipIds), lane: pick(R, [0, 1, 2, 3, 5, L.RETURN_LANE]), scene: pick(R, [...scenes, 'nope']) }),
    () => {
      const s = pick(R, filled);
      const at = r6(R.range(0, 30));
      return { cmd: 'slotToArrangement', lane: s?.lane ?? 1, slot: s?.x ?? { kind: 'midi', notes: beatNotes(R), loop: 4 }, at, base: R() < 0.5 ? r6(at - R.range(0, 9)) : undefined, end: r6(at + (R() < 0.85 ? R.range(0.5, 20) : -1)), ...(R() < 0.3 ? { mime: 'audio/flac' } : {}) };
    },
    () => { const s = pick(R, R() < 0.6 ? withTakes : filled); return { cmd: 'compToArrangement', lane: s?.lane ?? 0, scene: s?.scene ?? 'x', at: r6(R.range(0, 20)) }; },
    () => { const s = pick(R, filled); return { cmd: 'setSlotEnvelope', lane: s?.lane ?? 0, scene: s?.scene ?? 'x', key: pick(R, ['gain', 'pan', 'cc1', ...Object.keys(s?.x.envelopes || {})]), points: R() < 0.3 ? [] : [[0, R.range(0, 1)], [r6(R.range(0.5, 4)), R.range(0, 1)]] }; },
    // Between the recordings: the tempo and the session change too.
    () => ({ cmd: 'setTempo', changes: pick(R, [{ bpm: r6(R.range(60, 180)) }, { beats: 3 + R.int(4) }]) }),
    () => ({ cmd: 'addScene', index: R.int(scenes.length + 1) }),
    () => { const s = pick(R, filled); return { cmd: 'clearSlot', lane: s?.lane ?? 0, scene: s?.scene ?? 'x' }; },
  ];
  return JSON.parse(JSON.stringify(C[R.int(C.length)]()));
}

function jsExec(w, r, c, now) {
  switch (c.cmd) {
    case 'recordMidi': return O.recordMidi(w, r, c);
    case 'captureLoop': return O.captureLoop(w, r, c);
    case 'captureSlots': return O.captureSlots(w, r, c);
    case 'recordSlot': return O.recordSlot(w, r, c);
    case 'clipToSlot': return O.clipToSlot(w, r, c);
    case 'slotToArrangement': return O.slotToArrangement(w, r, c);
    case 'compToArrangement': return O.compToArrangement(w, r, c);
    case 'setSlotEnvelope': return O.setSlotEnvelope(w, r, c);
    case 'setTempo': return L.setTempo(w, r, c.changes);
    case 'addScene': return L.addScene(w, r, { index: c.index }, now);
    case 'clearSlot': return L.clearSlot(w, r, c.lane, c.scene);
    default: throw new Error(`no JS for ${c.cmd}`);
  }
}
// What a command gives, as JSON. Arrangement placements give clips: the JS gives lite.js's
// clip readings (clipOf), Rust the items; compared by id.
const PLACES = new Set(['slotToArrangement', 'compToArrangement']);
const result = (c, v) => JSON.stringify(PLACES.has(c.cmd) ? (v || []).map((x) => x?.id) : v ?? null);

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
        if (process.env.DBG && c.cmd === process.env.DBG) console.log(JSON.stringify(c).slice(0, 200), JSON.stringify(jsOut)?.slice(0, 100));
        let rsOut;
        try { rsOut = rs.apply(c); } catch (e) { assert.ok(false, `${name} #${i}: Rust refused ${what}: ${e.message}`); }
        same(result(c, jsOut), result(c, rsOut), `${name} #${i} result of ${what}`);
        if (snap(w) !== before) { undos.push(before); if (undos.length > 200) undos.shift(); redos.length = 0; did.cmd++; did.by[c.cmd] = (did.by[c.cmd] || 0) + 1; } else did.noop++;
      }
      // Comp to Arrangement shows the track's take lanes through setTrack: Rust's writes only
      // that field, lite.js's the whole track in its normal form (automation times rounded...):
      // the same track to tracksOf (docs/song.md); the rest byte for byte.
      if (what.startsWith('{"cmd":"compToArrangement"') && snap(w) !== rs.snapshot()) {
        const s = JSON.parse(rs.snapshot());
        const view = (room, items) => JSON.stringify(L.tracksOf({ format: 2, rooms: [room], items, links: [], comments: [] }, room.id));
        same(view(w.rooms[0], w.items), view(s.room, s.items), `${name} #${i} tracks after ${what}`);
        same(JSON.stringify({ ...w.rooms[0], tracks: null }), JSON.stringify({ ...s.room, tracks: null }), `${name} #${i} room after ${what}`);
        restore(rs.snapshot());
        did.normalised = (did.normalised || 0) + 1;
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

check('recording and capture commands: JS and Rust identical after every step, undo and redo', () => {
  const total = { cmd: 0, undo: 0, redo: 0, noop: 0, by: {} };
  for (let n = 0; n < RUNS; n++) {
    for (const [i, [name, text]] of FIXTURES().entries()) {
      const d = runSequence(name, text, 71 + i + 100 * n, 400);
      for (const k of ['cmd', 'undo', 'redo', 'noop']) total[k] += d[k];
      for (const [k, v] of Object.entries(d.by)) total.by[k] = (total.by[k] || 0) + v;
    }
  }
  console.log(`  ${total.cmd} edits, ${total.noop} that changed nothing, ${total.undo} undos, ${total.redo} redos: identical after each`);
  console.log(`  by command: ${Object.entries(total.by).sort().map(([k, v]) => `${k} ${v}`).join(', ')}`);
  for (const k of ['recordMidi', 'captureLoop', 'captureSlots', 'recordSlot', 'clipToSlot', 'slotToArrangement', 'compToArrangement', 'setSlotEnvelope']) assert.ok(total.by[k] > 0, `${k} was tried`);
});

// A tempo followed from outside (song.js followTempo: a quiet setTempo per clock change),
// with edits made meanwhile, then endFollow: one step whose undo is the song at the tempo
// following began, every edit kept (what song.js did in JS: the song at the old tempo, then
// the song as it is, handed over as the step).
check('endFollow: one step from the song at the old tempo to the song now', () => {
  const text = recSong(4, { map: false });
  const rs = lib.open(text, NOW, 1);
  const js = inStep(1, () => jsOpen(text));
  Date.now = () => NOW;
  rs.log(false);
  for (const bpm of [124, 126.5, 131]) {
    rs.applyQuiet(JSON.stringify({ cmd: 'setTempo', changes: { bpm }, now: NOW }));
    L.setTempo(js.w, js.roomId, { bpm });
  }
  rs.apply({ cmd: 'setLoop', changes: { start: 4, end: 8, on: true }, now: NOW });
  L.setLoop(js.w, js.roomId, { start: 4, end: 8, on: true });
  const now = snap(js.w);
  same(now, rs.snapshot(), 'following');
  assert.equal(rs.apply({ cmd: 'endFollow', bpm: 123, now: NOW }), true);
  same(now, rs.snapshot(), 'after endFollow, the song is as it was');
  L.setTempo(js.w, js.roomId, { bpm: 123 });
  const old = snap(js.w);
  rs.undo();
  same(old, rs.snapshot(), 'undone: the song at the old tempo, the loop kept');
  rs.redo();
  same(now, rs.snapshot(), 'redone');
  assert.equal(rs.apply({ cmd: 'endFollow', bpm: 131, now: NOW }), null, 'no step when the tempo is where it began');
  Date.now = real.now;
  rs.close();
});

// ---- Speed: recording into a 500-track song ----

check('recording in a 500-track song: a take, a capture and a slot each a command of a few ms', () => {
  const w = M.emptyWorld();
  const r = M.makeRoom(w, { title: 'Big' }, NOW).id;
  for (let l = 0; l < 500; l++) L.setTrack(w, r, l, { name: `T${l}`, ...(l % 2 ? { instrument: L.synthOf(null) } : {}) });
  for (let l = 1; l < 500; l += 2) L.addMidiClip(w, r, { lane: l, at: (l % 16) * 2, len: 4, notes: [{ p: 60, t: 0, d: 1, v: 100 }] });
  const s = lib.open(packed(w, r), NOW);
  const R = rng(9);
  const N = 100;
  const t0 = performance.now();
  for (let i = 0; i < N; i++) {
    const lane = 1 + 2 * R.int(250);
    s.apply({ cmd: 'recordMidi', lanes: [lane], from: i % 30, to: (i % 30) + 4, notes: played(R, i % 30, 4, 32), grid: 0.25, merge: i % 2 === 0, cc: { cc1: [[0, 1], [2, 100]] } });
  }
  const rec = (performance.now() - t0) / N;
  const t1 = performance.now();
  for (let i = 0; i < N; i++) s.apply({ cmd: 'captureSlots', lanes: [1 + 2 * (i % 250)], notes: beatNotes(R, 16), beats: 4, from: 0 });
  const cap = (performance.now() - t1) / N;
  s.close();
  console.log(`  500 tracks: Record MIDI (32 notes, overdub every other) ${rec.toFixed(3)} ms a take; Capture into a slot ${cap.toFixed(3)} ms`);
  assert.ok(rec < 20 && cap < 20, `a take took ${rec} ms, a capture ${cap} ms`);
});
