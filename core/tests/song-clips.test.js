// Workspace's clip edits as Rust commands (ripple-song src/cmd/clips.rs and time.rs, M29 songclips)
// against the JS they stand in for (core/lite.js, core/arrange.js), as the oracle: random
// sequences of copy, split, resize, crossfade, warp markers, clip envelopes, crop, reverse,
// consolidate, take groups and comping, and Insert / Delete / Duplicate / Cut / Paste Time, with
// undo and redo, must leave both songs byte-identical after every step. Needs
// scripts/build-web.sh first (CI builds it).
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import * as A from '../arrange.js';
import { unpack, pack } from '../bundle.js';
import { tidyBundle } from '../tidy.js';
import { loadSong } from '../song-wasm.js';
import { rng } from './random-song.js';

const WASM = new URL('../../app/web/ripple_song.wasm', import.meta.url);
const have = existsSync(WASM);
if (!have && process.env.CI) throw new Error('app/web/ripple_song.wasm is missing: run scripts/build-web.sh');
const lib = have ? await loadSong(readFileSync(WASM)) : null;
const check = have ? test : (name) => test(`${name} (skipped: no app/web/ripple_song.wasm; run scripts/build-web.sh)`, () => {});

const NOW = 1765000000000;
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
function jsOpen(text) {
  const b = tidyBundle(unpack(text));
  const w = M.mend({ format: 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments });
  const room = w.rooms[0];
  if (Array.isArray(room.midi)) room.midi = L.midiClipsOf(w, room.id);
  return { w, roomId: room.id };
}
const snap = (w) => JSON.stringify({ room: w.rooms[0], items: w.items, links: w.links, comments: w.comments });

// ---- Songs ----

const notes = (R, n = 6) => Array.from({ length: 1 + R.int(n) }, () => ({ p: 36 + R.int(48), t: R.int(32) / 4, d: 0.25 + R.int(6) / 4, v: 1 + R.int(127) }));

// Audio clips (warped with markers, trimmed, faded, with envelopes), MIDI clips (lanes,
// envelopes), a take group, automation, sections, boxes hung on the ruler and a loop; with a
// tempo map (`metered`) or one tempo; group tracks.
function clipSong(seed, metered) {
  return inStep(seed, () => {
    const R = rng(seed);
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Clips' }, NOW).id;
    if (metered) L.setTempo(w, r, { bpm: 97.3, beats: 4, ramp: true, points: [{ b: 8, bpm: 141, ramp: true }, { b: 16, bpm: 88 }, { b: 40, bpm: 123.7 }], sigs: [{ bar: 3, beats: 7, unit: 8 }, { bar: 6, beats: 3 }] });
    else L.setTempo(w, r, { bpm: 120 });
    L.groupTracks(w, r, [5, 6]);
    for (let i = 0; i < 14; i++) {
      const it = M.makeItem(w, r, { kind: 'memo', media: `m-${i % 4}`, mime: 'audio/wav', seconds: 2 + R.int(8), takeName: 'Take 1', text: `A${i}`, at: R.int(40) / 2, lane: R.int(5) }, NOW);
      if (R() < 0.5) L.setWarp(w, it.id, { on: true, bpm: 90 + R.int(60), ...(R() < 0.5 ? { markers: [{ s: 0, b: 0 }, { s: 1, b: 1.7 }, { s: 1.5, b: 3 }] } : {}) });
      if (R() < 0.4) L.trimClip(w, it.id, { start: R.range(0, 0.5), end: R.range(1.5, 2) });
      if (R() < 0.4) L.fadeClip(w, it.id, { fadeIn: 0.1, fadeOut: 0.2 });
      if (R() < 0.3) A.setClipEnvelope(w, it.id, 'gain', [[0, 1], [0.5, 0.2], [1.5, 0.8]]);
      if (R() < 0.2) M.addTake(w, it, { media: 'm-t', mime: 'audio/wav', seconds: 6 }, NOW);
    }
    for (let i = 0; i < 8; i++) {
      const c = L.addMidiClip(w, r, { lane: 1 + R.int(5), at: R.int(30), len: 1 + R.int(6), notes: notes(R) }, NOW);
      if (R() < 0.5) L.updateMidi(w, c.id, { cc: { cc1: [[0, 10], [1, 100], [3, 40]], bend: [[0.5, 900]] } });
      if (R() < 0.3) L.updateMidi(w, c.id, { envelopes: { 'dev:eq:gain': [[0, 0.2], [2, 0.9]] }, offset: 1 });
    }
    L.addTakeGroup(w, r, { lane: 7, at: 4, takes: [{ media: 'm-1', mime: 'audio/wav', seconds: 8 }, { media: 'm-2', mime: 'audio/wav', seconds: 8 }, { media: 'm-3', mime: 'audio/wav', seconds: 8 }] }, NOW);
    L.setAutomation(w, r, 1, 'gain', [[0, 0.5], [4, 1], [9, 0.2, 0.5], [20, 0.7]]);
    L.setAutomation(w, r, 2, 'pan', [[3, -0.5], [12, 0.5]]);
    M.makeItem(w, r, { kind: 'words', text: 'hung', anchor: { to: 'ruler', t: 13, dx: 0, dy: -60 } }, NOW);
    L.setLoop(w, r, { start: 4, end: 12, on: true });
    return pack({ room: M.roomOf(w, r), items: M.itemsIn(w, r), links: [], comments: [] }, {});
  });
}

// ---- Commands ----

function randomCommand(R, w, r, state) {
  const room = w.rooms[0];
  const pick = (a) => (a.length ? a[R.int(a.length)] : undefined);
  const audio = L.clipsOf(w, r);
  const midi = L.midiClipsOf(w, r);
  const all = [...audio, ...midi];
  const anyClip = () => pick(all);
  const warped = audio.filter((c) => c.warp.on);
  const groups = L.takeGroupsOf(w, r);
  const t = () => Math.round(R.range(0, 40) * 1000) / 1000;
  const inside = (c) => (c ? c.at + R.range(-0.1, 1.1) * c.len : 1);
  const C = [
    () => { const c = anyClip(); return { cmd: 'copyClip', id: c?.id, ...(R() < 0.7 ? { at: t() } : {}), ...(R() < 0.5 ? { lane: R.int(9) } : {}) }; },
    () => { const c = anyClip(); return { cmd: 'splitClip', id: c?.id, t: inside(c) }; },
    () => { const c = anyClip(); return { cmd: 'splitClip', id: c?.id, t: inside(c) }; },
    () => { const c = anyClip(); return { cmd: 'resizeClip', id: c?.id, edge: pick(['start', 'end']), t: c ? c.at + R.range(-2, 1.5) * c.len : 0 }; },
    () => ({ cmd: 'setCrossfade', id: pick(audio)?.id, seconds: pick([0, 0.01, R.range(0, 0.4)]) }),
    () => { const c = pick(audio); return { cmd: 'addWarpMarker', id: c?.id, s: c ? R.range(0, c.raw) : 0 }; },
    () => { const c = pick(warped); return { cmd: 'moveWarpMarker', id: c?.id, i: R.int(4), b: R.range(0, 8) }; },
    () => { const c = pick(warped); return { cmd: 'removeWarpMarker', id: c?.id, i: R.int(4) }; },
    () => { const c = anyClip(); return { cmd: 'setClipEnvelope', id: c?.id, key: c?.midi ? 'dev:eq:gain' : pick(['gain', 'pan']), points: R() < 0.2 ? null : [[R.range(0, 1), R.range(0, 1)], [R.range(1, 3), R.range(0, 1)]] }; },
    () => ({ cmd: 'setClipEnvLoop', id: anyClip()?.id, beats: pick([0, null, 4, R.range(0, 9)]) }),
    () => ({ cmd: 'cropMidi', id: pick(midi)?.id }),
    () => ({ cmd: 'cropAudio', id: pick(audio)?.id, media: `m-c${R.int(9)}`, mime: 'audio/wav', seconds: R.range(0.5, 3) }),
    () => ({ cmd: 'reverseAudio', id: pick(audio)?.id, media: `m-r${R.int(9)}`, seconds: R.range(2, 9) }),
    () => { const lane = pick(midi)?.lane; const ids = midi.filter((c) => c.lane === lane).map((c) => c.id); const a = t(); return { cmd: 'consolidateMidi', ids, a, b: a + R.range(0.5, 12) }; },
    () => { const lane = pick(audio)?.lane ?? 0; const ids = audio.filter((c) => c.lane === lane && R() < 0.6).map((c) => c.id); return { cmd: 'placeConsolidated', ids, lane, at: t(), media: 'm-k', seconds: R.range(1, 9), name: 'Joined' }; },
    () => ({ cmd: 'addTakeGroup', lane: R.int(9), at: t(), takes: Array.from({ length: 1 + R.int(3) }, (_, i) => ({ media: `m-g${i}`, mime: 'audio/wav', seconds: 3 + R.int(5), ...(R() < 0.3 ? { name: `Pass ${i}` } : {}) })), ...(R() < 0.3 ? { bpm: 100 } : {}) }),
    () => { const g = pick(groups); const a = g ? g.origin + R.range(-1, g.length) : 0; return { cmd: 'compRange', group: g?.id, take: pick(g?.takes || [])?.id, from: a, to: a + R.range(0, 4) }; },
    () => { const g = pick(groups); const a = g ? g.origin + R.range(-1, g.length) : 0; return { cmd: 'compRange', group: g?.id, take: pick(g?.takes || [])?.id, from: a, to: a + R.range(0, 4) }; },
    () => { const a = t(); return { cmd: 'editTime', kind: pick(['insert', 'delete', 'duplicate']), a, b: a + pick([R.range(0, 6), 2, 4]) }; },
    () => { const a = L.timeAt(L.tempoMapOf(room), 4 * R.int(8)); return { cmd: 'editTime', kind: pick(['insert', 'delete', 'duplicate']), a, b: L.timeAt(L.tempoMapOf(room), L.beatAt(L.tempoMapOf(room), a) + 4 * (1 + R.int(3))) }; },
    () => { const a = t(); return { cmd: 'cutTime', a, b: a + R.range(0.5, 6) }; },
    () => ({ cmd: 'pasteTime', at: t(), snap: state.snap }),
    () => ({ cmd: 'addClip', lane: R.int(8), at: t(), media: `m-${R.int(4)}`, mime: 'audio/wav', seconds: 1 + R.int(8), takeName: 'Take 1', text: 'Clip', ...(R() < 0.4 ? { warp: { on: true, bpm: 80 + R.int(80) } } : {}) }),
    () => ({ cmd: 'addMidiClip', lane: R.int(8), at: t(), len: 1 + R.int(6), notes: notes(R) }),
    () => ({ cmd: 'moveClip', id: anyClip()?.id, at: t(), lane: R.int(8) }),
  ];
  return JSON.parse(JSON.stringify(C[R.int(C.length)]()));
}

function jsExec(w, r, c, now) {
  switch (c.cmd) {
    case 'copyClip': return L.copyClip(w, c.id, { at: c.at, lane: c.lane }, now);
    case 'splitClip': return L.splitClip(w, c.id, c.t, now);
    case 'resizeClip': return L.resizeClip(w, c.id, c.edge, c.t);
    case 'setCrossfade': return A.setCrossfade(w, c.id, c.seconds);
    case 'addWarpMarker': return L.addWarpMarker(w, c.id, c.s);
    case 'moveWarpMarker': return L.moveWarpMarker(w, c.id, c.i, c.b);
    case 'removeWarpMarker': return L.removeWarpMarker(w, c.id, c.i);
    case 'setClipEnvelope': return A.setClipEnvelope(w, c.id, c.key, c.points);
    case 'setClipEnvLoop': return A.setClipEnvLoop(w, c.id, c.beats);
    case 'cropMidi': return A.cropMidi(w, c.id);
    case 'cropAudio': return A.cropAudio(w, c.id, c);
    case 'reverseAudio': return A.reverseAudio(w, c.id, c);
    case 'consolidateMidi': return A.consolidateMidi(w, r, c.ids, c.a, c.b, now);
    case 'placeConsolidated': return A.placeConsolidated(w, r, c.ids, c, now);
    case 'addTakeGroup': return L.addTakeGroup(w, r, c, now);
    case 'compRange': return L.compRange(w, r, c.group, c.take, c.from, c.to, now);
    case 'editTime': return A.editTime(w, r, c.kind, c.a, c.b);
    case 'cutTime': return A.cutTime(w, r, c.a, c.b);
    case 'pasteTime': return A.pasteTime(w, r, c.at, c.snap, now);
    case 'addClip': {
      const lane = L.clipLane(L.tracksOf(w, r), c.lane) ?? c.lane;
      const it = M.makeItem(w, r, { kind: 'memo', media: c.media, mime: c.mime, seconds: c.seconds, takeName: c.takeName, text: c.text, at: c.at, lane }, now);
      if (c.warp) L.setWarp(w, it.id, c.warp);
      return it;
    }
    case 'addMidiClip': return L.addMidiClip(w, r, c, now);
    case 'moveClip': return L.moveClip(w, c.id, { at: c.at, lane: c.lane });
    default: throw new Error(`no JS for ${c.cmd}`);
  }
}

// What a command returns, compared: ids of what it made, an index, a cut's contents.
function result(c, x) {
  if (x == null) return null;
  if (c.cmd === 'cutTime' || c.cmd === 'addWarpMarker') return JSON.stringify(x);
  if (Array.isArray(x)) return x.map((y) => y?.id ?? null).join(',');
  return x.id ?? (typeof x === 'object' ? 'object' : JSON.stringify(x));
}

// The JS world as the page's copy holds it: through JSON (no undefined fields), MIDI clips
// normalised (Rust normalises the clip it edits; the JS rewrites all of them on any MIDI edit).
function settle(w, r) {
  const s = JSON.parse(snap(w));
  w.rooms[0] = s.room; w.items = s.items; w.links = s.links; w.comments = s.comments;
  if (Array.isArray(w.rooms[0].midi)) w.rooms[0].midi = L.midiClipsOf(w, r);
}

function runSequence(name, text, seed, steps, counts) {
  const R = rng(seed);
  let counter = 0;
  clock.now = NOW;
  const js = inStep(1, (c) => { counter = c; return jsOpen(text); });
  const w = js.w, r = js.roomId;
  const rs = lib.open(text, NOW, 1, counter);
  same(snap(w), rs.snapshot(), `${name} opened`);
  const ids = 3000 + seed;
  rs.seed(ids, counterNow());
  const idRng = rng(ids);
  const undos = [], redos = [];
  const state = { snap: null };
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
        const c = randomCommand(R, w, r, state);
        c.now = clock.now;
        what = JSON.stringify(c).slice(0, 400);
        const before = snap(w);
        const jr = jsExec(w, r, c, clock.now);
        const jsOut = result(c, jr);
        if (c.cmd === 'cutTime' && jr) state.snap = JSON.parse(JSON.stringify(jr));
        settle(w, r);
        let rr;
        try { rr = rs.apply(c); } catch (e) { assert.ok(false, `${name} #${i}: Rust refused ${what}: ${e.message}`); }
        assert.equal(result(c, rr), jsOut, `${name} #${i}: ${c.cmd} returns alike`);
        counts[c.cmd] = (counts[c.cmd] || 0) + (snap(w) !== before ? 1 : 0);
        if (snap(w) !== before) { undos.push(before); if (undos.length > 200) undos.shift(); redos.length = 0; }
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

const RUNS = Number(process.env.SONG_RS_RUNS) || 1;

check('clip edits and time edits: JS and Rust identical after every step, with undo and redo', () => {
  const counts = {};
  const songs = [['one tempo', clipSong(5, false)], ['tempo map', clipSong(9, true)], ['one tempo (2)', clipSong(21, false)], ['tempo map (2)', clipSong(33, true)]];
  for (let n = 0; n < RUNS; n++) {
    for (const [i, [name, text]] of songs.entries()) runSequence(name, text, 41 + i + 100 * n, 300, counts);
  }
  console.log(`  edits that changed the song: ${Object.entries(counts).sort().map(([k, v]) => `${k} ${v}`).join(', ')}`);
  for (const k of ['copyClip', 'splitClip', 'resizeClip', 'setCrossfade', 'addWarpMarker', 'moveWarpMarker', 'removeWarpMarker', 'setClipEnvelope', 'setClipEnvLoop', 'cropMidi', 'cropAudio', 'reverseAudio', 'consolidateMidi', 'placeConsolidated', 'addTakeGroup', 'compRange', 'editTime', 'cutTime', 'pasteTime']) {
    assert.ok(counts[k] > 0, `${k} was exercised`);
  }
});

check('splitting and moving 12,000 clips stays fast in Rust', () => {
  const s = lib.create('Many clips', NOW, 1);
  for (let i = 0; i < 12000; i++) s.apply({ cmd: 'addClip', lane: i % 64, at: (i >> 6) * 2, media: `m-${i % 32}`, mime: 'audio/wav', seconds: 2, takeName: 'Take 1', text: 'Clip', now: NOW + i });
  const items = JSON.parse(s.snapshot()).items;
  const t0 = performance.now();
  for (let i = 0; i < 2000; i++) s.apply({ cmd: 'splitClip', id: items[i * 6].id, t: items[i * 6].at + 1 });
  const split = performance.now() - t0;
  const t1 = performance.now();
  s.apply({ cmd: 'editTime', kind: 'insert', a: 10, b: 12 });
  const ins = performance.now() - t1;
  assert.equal(JSON.parse(s.snapshot()).items.length, 14000);
  s.close();
  console.log(`  12,000 clips: 2,000 splits ${split.toFixed(0)} ms (${((split * 1000) / 2000).toFixed(0)} µs each), Insert Time across all ${ins.toFixed(0)} ms`);
  assert.ok(split < 3000, `2,000 splits took ${split} ms`);
  assert.ok(ins < 3000, `Insert Time took ${ins} ms`);
});
