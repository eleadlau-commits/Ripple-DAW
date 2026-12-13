// M31 songlast: the last of the page's song edits as ripple-song commands
// (engine/crates/ripple-song/src/cmd/mapping.rs, cmd/room.rs) against the JS they stand in for,
// which stays only as this test's oracle: MIDI mappings (lite.js addMapping, updateMapping,
// unmapTarget), a mapped controller's value (setStaticValue) and the master's glides
// (setMaster), the old fixed devices' own fields (setTrack `{ eq: ... }`: setTrackPart), the
// song's title (model.js updateRoom), Make the draft (setDraft), the render matrix, the ARA
// archives, Restore version and the control surface's Custom Layouts (surface.js). Random
// sequences with undo and redo, some of them as live steps (a controller's glide: begin, many
// commands, settle: one undo step), must leave JS and Rust byte-identical after every step.
// Needs scripts/build-web.sh first (CI builds it).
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

// Songs: 0 a new one; 1 tracks with built-in devices, a rack with macros, an instrument rack,
// returns with devices, mappings and layouts; 2 a fuzzed rich song.
function startSong(variant) {
  return inStep(variant + 21, () => {
    if (variant === 2) {
      // Its tracks written in setTrack's normal form, as the page writes every track (the device
      // commands trust a saved track as lite.js last wrote it: docs/song.md "Trust").
      const x = richSong(variant + 90, 150);
      for (const t of L.tracksOf(x.world, x.roomId)) L.setTrack(x.world, x.roomId, t.lane, {});
      return packed(x.world, x.roomId);
    }
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Last' }, NOW).id;
    if (variant === 0) return packed(w, r);
    L.setTrack(w, r, 0, { sends: [0.5, 0.3], name: 'Drums' });
    L.insertDevice(w, r, 0, 'saturator');
    L.insertDevice(w, r, 1, 'rack');
    L.insertDevice(w, r, 1, 'eq8');
    L.insertTrack(w, r, 2, { midi: true });
    L.setInstrument(w, r, 2, 'instrumentRack');
    L.insertDevice(w, r, 2, 'midiArp');
    L.addReturn(w, r, 'delay');
    L.insertDevice(w, r, R0, 'gate');
    L.groupTracks(w, r, [4, 5]);
    L.addMapping(w, r, { type: 'cc', channel: 0, number: 7, target: 'track:0:gain' });
    L.addMapping(w, r, { type: 'note', channel: -1, number: 36, target: 'transport:play', device: 'Pad' });
    L.addSurfaceLayout(w, r, { name: 'Drums', pads: [36, 38, 42] });
    L.setDraft(w, r, { media: 'm-draft', seconds: 30 });
    return packed(w, r);
  });
}

function randomCommand(R, w, r) {
  const pick = (a) => (a.length ? a[R.int(a.length)] : undefined);
  const room = M.roomOf(w, r);
  const tracks = L.tracksOf(w, r);
  const rets = L.returnsOf(room);
  const lanes = [...tracks.map((t) => t.lane), ...rets.map((x) => x.lane)];
  const lane = () => pick([...lanes, ...lanes, R0 + 7, 900]);
  const keyOf = (l) => {
    const o = L.ownerOf(w, r, l);
    const devs = o ? L.flatDevices(o.devices) : [];
    const d = pick(devs.filter((x) => L.kindParams(x.kind).length));
    const dk = d ? L.devKey(d.id, pick(L.kindParams(d.kind)).field) : 'gain';
    return pick(['gain', 'pan', 'sendA', 'sendB', 'sendC', 'eqLow', 'compRatio', 'saturatorDrive', 'gateThreshold', 'utilityWidth', 'autoFilterCutoff', 'midiArpRate', 'reverbMix', 'plug:0:12', 'nope', dk, dk, dk]);
  };
  const map = midiTargets(tracks, rets, room);
  const maps = L.midiMapOf(room);
  const layouts = L.surfaceLayoutsOf(room);
  const parts = ['eq', 'comp', 'saturator', 'gate', 'utility', 'eq8', 'autoFilter', 'midiArp', 'reverb', 'delay'];
  const partChanges = (k) => pick([{ on: R() < 0.5 }, { on: true }, k === 'eq' ? { low: R.range(-30, 30) } : k === 'comp' ? { ratio: R.range(0, 20) } : { on: false }]);
  const C = [
    () => ({ cmd: 'setStaticValue', ...(() => { const l = lane(); return { lane: l, key: keyOf(l) }; })(), value: R.range(-2, 3) }),
    () => ({ cmd: 'setStaticValue', ...(() => { const l = lane(); return { lane: l, key: keyOf(l) }; })(), value: R.range(-2, 3) }),
    () => ({ cmd: 'setMaster', changes: pick([{ gain: R.range(0, 4) }, { crossfader: R.range(-1, 1) }]) }),
    () => { const k = pick(parts); return { cmd: 'setTrackPart', lane: pick(lanes) ?? 0, changes: { [k]: partChanges(k) } }; },
    () => { const k = pick(parts); return { cmd: 'setTrackPart', lane: pick([...lanes, 0, 0]) ?? 0, changes: { [k]: partChanges(k) } }; },
    () => ({ cmd: 'addMapping', mapping: { type: pick(['cc', 'cc', 'note', 'bend', 'x']), channel: pick([-1, 0, 3, 15, 20, 2.6, '4']), number: pick([7, 7, 36, 127, 200, -3, 64.5]), target: pick(map), ...(R() < 0.3 ? { device: pick(['Pad', 'Keys', '', 'X'.repeat(130)]) } : {}), ...(R() < 0.3 ? { min: R.range(-0.5, 1.5), max: R.range(-0.5, 1.5) } : {}), ...(R() < 0.3 ? { takeover: pick(['none', 'pickup', 'scale', 'x']) } : {}), ...(R() < 0.3 ? { encoder: pick(['abs', 'twos', 'sign', 'offset', 'x']) } : {}) } }),
    () => ({ cmd: 'updateMapping', index: pick([...maps.map((_, i) => i), maps.length, -1, 0.5]) ?? 0, changes: R() < 0.25 ? null : pick([{ min: R.range(-1, 2) }, { max: R.range(0, 1) }, { channel: R.int(17) - 1 }, { takeover: pick(['none', 'pickup', 'scale']) }, { encoder: pick(['abs', 'twos']) }, { target: pick(map) }]) }),
    () => ({ cmd: 'unmapTarget', target: pick([...maps.map((m) => m.target), 'track:3:gain', 'x']) }),
    () => ({ cmd: 'updateRoom', changes: { title: pick(['New name', '  Spaced   out  ', '', 'Ü'.repeat(130), 'Last']) } }),
    () => ({ cmd: 'setDraft', media: pick(['m-a', 'm-b', '', null]), ...(R() < 0.5 ? { mime: pick(['audio/flac', '', null]) } : {}), seconds: pick([12.5, -3, 'x', 40]), ...(R() < 0.6 ? { name: pick(['My draft', '', 'D'.repeat(130)]) } : {}) }),
    () => ({ cmd: 'setRenderMatrix', matrix: { on: R() < 0.5, ...(R() < 0.7 ? { ranges: pick([['song', 'loop', 'song', 'section:a-1', 'bad range'], [], ['selection']]) } : {}), ...(R() < 0.7 ? { sources: pick([['master', 'track:3', 'stems', 'track:123456'], ['nope']]) } : {}), ...(R() < 0.6 ? { pattern: pick(['{song} {track}', '   ', 'P'.repeat(210)]) } : {}) } }),
    () => ({ cmd: 'setAraArchives', list: pick([[], [{ factory: 'com.x', name: 'X', archive: 'a1', file: 'x.araarchive' }, { factory: 'com.x', file: 'dup' }, { factory: 'com.y', file: '../up' }, { factory: 'com.z', file: 'z.araarchive' }], [{ factory: 'com.q', archive: 'b', file: 'q.araarchive' }]]) }),
    () => ({ cmd: 'addSurfaceLayout', ...(R() < 0.7 ? { name: pick(['Chords', '', '   ', 'L'.repeat(50)]) } : {}), ...(R() < 0.6 ? { pads: pick([[36, 38, null, '', '40', 200, -5, 3.6], []]) } : {}) }),
    () => ({ cmd: 'updateSurfaceLayout', id: pick([...layouts.map((l) => l.id), 'sl-none']) ?? 'x', changes: pick([{ name: pick(['Renamed', '']) }, { pad: R.int(70), note: pick([60, null, '', 300]) }, { pads: [1, 2, 3] }, { pads: [4], pad: 9, note: 61 }]) }),
    () => ({ cmd: 'removeSurfaceLayout', id: pick([...layouts.map((l) => l.id), 'sl-none']) ?? 'x' }),
  ];
  return JSON.parse(JSON.stringify(C[R.int(C.length)]()));
}

// Targets a mapping may name: tracks' and returns' faders, sends, devices; the master; buttons.
function midiTargets(tracks, rets, room) {
  const out = ['master:gain', 'master:crossfader', 'master:pan', 'transport:play', 'transport:nope', 'scene:scene-1', 'slot:1:scene-2', 'track:0:mute', 'track:600:gain', 'nonsense'];
  for (const t of [...tracks.slice(0, 6), ...rets]) out.push(`track:${t.lane}:gain`, `track:${t.lane}:sendB`, `track:${t.lane}:solo`);
  for (const d of L.flatDevices(tracks[1]?.devices || [])) for (const p of L.kindParams(d.kind).slice(0, 2)) out.push(`track:1:${L.devKey(d.id, p.field)}`);
  void room;
  return out;
}

// The old fixed devices' own fields (lite.js setTrack `{ [kind]: changes }`, setReturn's the
// same) land on the first device of that kind in the chain, as setDevice sets it: Rust writes
// it as setDevice does (the devices' one writer: with their uids, where setTrack wrote the
// track's devices without them; tracksOf reads both alike, checked below).
const FIXED = new Map(L.AUTOMATABLE.filter((a) => a.device && a.field && !a.devId).map((a) => [a.key, a]));
function jsPart(w, r, lane, kind, changes) {
  if (lane === MASTER) return null;
  const d = L.ownerOf(w, r, lane)?.devices.find((x) => x.kind === kind);
  return d ? L.setDevice(w, r, lane, d.id, changes) : null;
}
function jsExec(w, r, c) {
  switch (c.cmd) {
    case 'setStaticValue': {
      const a = FIXED.get(c.key);
      if (a) return jsPart(w, r, c.lane, a.device, { [a.field]: Math.max(a.min, Math.min(a.max, c.value)) });
      return L.setStaticValue(w, r, c.lane, c.key, c.value);
    }
    case 'setMaster': return L.setMaster(w, r, c.changes);
    case 'setTrackPart': { let out = null; for (const [k, ch] of Object.entries(c.changes)) out = jsPart(w, r, c.lane, k, ch) ?? out; return out; }
    case 'addMapping': return L.addMapping(w, r, c.mapping);
    case 'updateMapping': return L.updateMapping(w, r, c.index, c.changes);
    case 'unmapTarget': return L.unmapTarget(w, r, c.target);
    case 'updateRoom': return M.updateRoom(w, r, c.changes);
    case 'setDraft': return L.setDraft(w, r, c);
    case 'setRenderMatrix': return L.setRenderMatrix(w, r, c.matrix);
    case 'setAraArchives': return L.setAraArchives(w, r, c.list);
    case 'addSurfaceLayout': return L.addSurfaceLayout(w, r, { ...(c.name !== undefined ? { name: c.name } : {}), ...(c.pads !== undefined ? { pads: c.pads } : {}) });
    case 'updateSurfaceLayout': return L.updateSurfaceLayout(w, r, c.id, c.changes);
    case 'removeSurfaceLayout': return L.removeSurfaceLayout(w, r, c.id);
    default: throw new Error(`no JS for ${c.cmd}`);
  }
}

// What a command answers that the page reads.
function result(c, x) {
  if (['addMapping', 'updateMapping', 'addSurfaceLayout', 'updateSurfaceLayout', 'setDraft', 'setRenderMatrix', 'setAraArchives'].includes(c.cmd)) return JSON.stringify(x ?? null);
  if (['unmapTarget', 'removeSurfaceLayout'].includes(c.cmd)) return JSON.stringify(!!x);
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
  const ids = 7000 + seed;
  rs.seed(ids, counterNow());
  Math.random = rng(ids);
  const undos = [], redos = [];
  const restore = (t) => { const s = JSON.parse(t); w.rooms[0] = s.room; w.items = s.items; w.links = s.links; w.comments = s.comments; };
  let live = null; // a glide under way: the song before it
  const settle = () => {
    if (!live) return;
    const was = live;
    live = null;
    const made = rs.end();
    assert.equal(made, snap(w) !== was, `${name}: a glide is a step when it changed something`);
    if (made) { undos.push(was); if (undos.length > 200) undos.shift(); redos.length = 0; counts.glides = (counts.glides || 0) + 1; }
  };
  try {
    for (let i = 0; i < steps; i++) {
      clock.now = NOW + i * 1000;
      Date.now = () => clock.now;
      const roll = R();
      let what;
      if (roll < 0.08) {
        settle();
        what = 'undo';
        const s = undos.pop();
        if (s) { redos.push(snap(w)); restore(s); }
        assert.equal(rs.undo() !== null, !!s, `${name} #${i}: undo agrees`);
      } else if (roll < 0.13) {
        settle();
        what = 'redo';
        const s = redos.pop();
        if (s) { undos.push(snap(w)); restore(s); }
        assert.equal(rs.redo() !== null, !!s, `${name} #${i}: redo agrees`);
      } else if (roll < 0.2) {
        what = 'settle';
        settle();
      } else {
        const c = randomCommand(R, w, r);
        c.now = clock.now;
        what = JSON.stringify(c).slice(0, 600);
        // A controller's value or the master's glide may be live: joins the step under way.
        const glide = (c.cmd === 'setStaticValue' || c.cmd === 'setMaster') && R() < 0.6;
        if (!glide) settle();
        if (glide && !live) { live = snap(w); rs.begin('MIDI'); }
        const before = snap(w);
        const jr = jsExec(w, r, c);
        restore(snap(w));
        let rr;
        try { rr = rs.apply(c); } catch (e) { assert.ok(false, `${name} #${i}: Rust refused ${what}: ${e.message}`); }
        assert.equal(result(c, rr), result(c, jr), `${name} #${i}: ${c.cmd} returns alike`);
        if (snap(w) !== before) {
          counts[c.cmd] = (counts[c.cmd] || 0) + 1;
          if (!glide) { undos.push(before); if (undos.length > 200) undos.shift(); redos.length = 0; }
        }
      }
      same(snap(w), rs.snapshot(), `${name} #${i} after ${what}`);
      if (!live) assert.deepEqual(rs.history(), { undo: undos.length, redo: redos.length }, `${name} #${i}: history after ${what}`);
    }
    settle();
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

check('mappings, controllers\' values and glides, fixed devices\' fields, title, draft, matrix, ARA, Custom Layouts: Rust against the JS, random sequences with live steps, undo and redo', () => {
  const counts = {};
  for (let run = 0; run < RUNS; run++) {
    for (const variant of [0, 1, 2]) {
      const text = startSong(variant);
      for (let k = 0; k < 3; k++) runSequence(`song ${variant} seed ${run * 100 + variant * 10 + k + 1}`, text, run * 100 + variant * 10 + k + 1, 150, counts);
    }
  }
  console.log(`  edits made (and compared): ${Object.entries(counts).map(([c, n]) => `${c} ${n}`).join(', ')}`);
  for (const c of ['setStaticValue', 'setMaster', 'setTrackPart', 'addMapping', 'updateMapping', 'unmapTarget', 'updateRoom', 'setDraft', 'setRenderMatrix', 'setAraArchives', 'addSurfaceLayout', 'updateSurfaceLayout', 'removeSurfaceLayout', 'glides']) assert.ok(counts[c] > 0, `${c} was exercised`);
});

check('Restore version: the version in place of the song, one step, exactly undone', () => {
  const text = startSong(1);
  const { w, roomId: r } = inStep(1, () => jsOpen(text));
  const rs = lib.open(text, NOW, 1, 0);
  try {
    const version = JSON.parse(rs.snapshot());
    rs.apply({ cmd: 'updateRoom', changes: { title: 'Changed' } });
    rs.apply({ cmd: 'addClip', lane: 0, at: 1, media: 'm-x', seconds: 2 });
    rs.apply({ cmd: 'addSurfaceLayout', name: 'More' });
    const changed = rs.snapshot();
    const room = rs.apply({ cmd: 'restoreVersion', room: version.room, items: version.items, links: version.links, comments: version.comments });
    assert.equal(room.id, r);
    same(snap(w), rs.snapshot(), 'restored as saved');
    rs.undo();
    same(changed, rs.snapshot(), 'undone');
    rs.redo();
    same(snap(w), rs.snapshot(), 'redone');
    assert.equal(rs.apply({ cmd: 'restoreVersion', room: { ...version.room, id: 'other' } }), null, 'another song\'s version: nothing');
  } finally {
    rs.close();
  }
});

check('a live step: an edit of it taken back (rollback) and the rest kept as one step', () => {
  const rs = lib.open(startSong(1), NOW, 1, 0);
  try {
    const was = rs.snapshot();
    rs.begin('MIDI: 1 Drums: Volume');
    rs.apply({ cmd: 'setStaticValue', lane: 0, key: 'gain', value: 0.5 });
    const kept = rs.snapshot();
    const mark = rs.mark();
    rs.apply({ cmd: 'setStaticValue', lane: 0, key: 'pan', value: 0.25 });
    assert.ok(rs.rollback(mark));
    assert.equal(rs.snapshot(), kept, 'only the refused edit taken back');
    assert.ok(!rs.rollback(rs.mark()), 'nothing more to take back');
    rs.apply({ cmd: 'setStaticValue', lane: 0, key: 'gain', value: 0.7 });
    assert.ok(rs.end());
    assert.deepEqual(rs.history(), { undo: 1, redo: 0 });
    rs.undo();
    assert.equal(rs.snapshot(), was);
  } finally {
    rs.close();
  }
});

check('a mapping and a layout keep the fields no app here knows (lite.js drops them)', () => {
  const b = JSON.parse(startSong(1));
  b.room.midiMap[0].future = 1;
  b.room.surfaceLayouts[0].future = { x: 1 };
  const rs = lib.open(JSON.stringify(b), NOW, 1, 0);
  try {
    rs.apply({ cmd: 'updateMapping', index: 0, changes: { min: 0.2 } });
    rs.apply({ cmd: 'updateSurfaceLayout', id: b.room.surfaceLayouts[0].id, changes: { name: 'Kit' } });
    const room = JSON.parse(rs.snapshot()).room;
    assert.equal(room.midiMap[0].future, 1);
    assert.equal(room.midiMap[0].min, 0.2);
    assert.deepEqual(room.surfaceLayouts[0].future, { x: 1 });
    assert.equal(room.surfaceLayouts[0].name, 'Kit');
  } finally {
    rs.close();
  }
});

check('the fixed devices\' fields: what Rust writes reads as lite.js setTrack\'s did (tracksOf, returnsOf)', () => {
  for (const variant of [0, 1, 2]) {
    const text = startSong(variant);
    for (const [lane, kind, changes] of [[0, 'eq', { on: false }], [0, 'comp', { ratio: 8 }], [1, 'eq8', { on: false }], [0, 'saturator', { drive: 9 }], [R0, 'gate', { on: false }], [2, 'midiArp', { on: true }]]) {
      const { w, roomId: r } = inStep(1, () => jsOpen(text));
      // With no device of that kind lite.js wrote only the track's dead field (no device plays
      // it); Rust changes nothing.
      const has = L.ownerOf(w, r, lane)?.devices.some((d) => d.kind === kind);
      if (!has) {
        const rs = lib.open(text, NOW, 1, 0);
        try { assert.equal(rs.apply({ cmd: 'setTrackPart', lane, changes: { [kind]: changes } }), null); assert.deepEqual(rs.history(), { undo: 0, redo: 0 }); } finally { rs.close(); }
        continue;
      }
      L.setTrack(w, r, lane, { [kind]: changes });
      const rs = lib.open(text, NOW, 1, 0);
      try {
        rs.apply({ cmd: 'setTrackPart', lane, changes: { [kind]: changes } });
        const b = JSON.parse(rs.snapshot());
        const w2 = { format: 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments };
        const view = (x) => JSON.stringify({ tracks: L.tracksOf(x, r), returns: L.returnsOf(M.roomOf(x, r)) });
        assert.equal(view(w2), view(w), `song ${variant}: ${kind} on lane ${lane}`);
      } finally {
        rs.close();
      }
    }
  }
});
