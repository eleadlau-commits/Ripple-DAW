// The steps where M30's four families meet (the integration of songinst, songreturns, songrec
// and songimport), as the page now runs them, all in Rust, against the JS the page ran before
// (kept here as the oracle):
// - a track given the synth before MIDI is recorded, captured or put on it (app.js
//   withInstruments and newMidiClip, browser.js's Add MIDI clip: presets.js synthCommands, Rust's
//   setTrackInstrument; was lite.js setTrack);
// - Import MIDI's tracks given the synth (midifile.js; song.commandThen);
// - Convert to MIDI's new track given the kind's preset (convert.js: presetCommand, Rust's
//   applyPreset; was presets.js applyPreset);
// - Paste Bounced Audio onto an empty MIDI track, which becomes an audio track (bounce.js:
//   setTrackInstrument {instrument: null}; was lite.js setTrack);
// - Bounce in Place: freeze, flatten and the track's audio effects kept, switched off
//   (bounce.js: Rust's setFrozen and flattenTrack {bypass}; was lite.js setTrack of
//   bypassedChain).
// Random sequences with undo and redo leave both songs alike after every step (the saved tracks
// as tracksOf reads them, MIDI clips as midiClipsOf does, everything else byte for byte: Rust's
// setTrack keeps the fields it doesn't normalise as saved, docs/song.md). Each page step is one
// undo step in Rust. Needs scripts/build-web.sh first (CI builds it).
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import { unpack, pack } from '../bundle.js';
import { tidyBundle } from '../tidy.js';
import { loadSong } from '../song-wasm.js';
import { deviceSchema, deviceHook } from '../song-devices.js';
import { rng, richSong } from './random-song.js';
import * as P from '../../app/web/lite/presets.js';
import * as REC from './rec-oracle.js';
import { placeSegments, spanWarp, bypassedChain } from '../../app/web/lite/bounce.js';
import { freeLanes } from '../../app/web/lite/midifile.js';
import { partClip } from '../../app/web/lite/smf.js';
import { noteInClip } from '../../app/web/lite/convert.js';

const WASM = new URL('../../app/web/ripple_song.wasm', import.meta.url);
const have = existsSync(WASM);
if (!have && process.env.CI) throw new Error('app/web/ripple_song.wasm is missing: run scripts/build-web.sh');
const lib = have ? await loadSong(readFileSync(WASM)) : null;
lib?.useDevices(deviceSchema(), deviceHook);
const check = have ? test : (name) => test(`${name} (skipped: no app/web/ripple_song.wasm; run scripts/build-web.sh)`, () => {});

const NOW = 1765000000000;
const RUNS = Number(process.env.SONG_RS_RUNS) || 1;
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
const view = (text) => {
  const s0 = text;
  const s = JSON.parse(text);
  const tracks = L.tracksOf({ format: 2, rooms: [s.room], items: s.items, links: [], comments: [] }, s.room.id);
  const midi = Array.isArray(s.room.midi) ? L.midiClipsOf({ format: 2, rooms: [s.room], items: [], links: [], comments: [] }, s.room.id) : s.room.midi;
  // Track automation apart (`autos`), compared to the millisecond: Rust keeps a track's
  // envelopes as saved where lite.js's setTrack (the synth given, here) rounds them to the ms, so
  // a tempo change after it can land a point a millisecond apart (docs/song.md, M29).
  autos.set(s0, tracks.map((t) => t.automation));
  for (const t of tracks) delete t.automation;
  return JSON.stringify({ ...s, room: { ...s.room, tracks: undefined, midi }, tracks });
};
const autos = new Map();
function sameView(a, b, what) {
  const va = view(a), vb = view(b);
  same(va, vb, what);
  const close = (x, y, path) => {
    if (typeof x === 'number' && typeof y === 'number') { assert.ok(Math.abs(x - y) <= 1.5e-3, `${what}: automation ${path}: ${x} vs ${y}`); return; }
    if (x && y && typeof x === 'object' && typeof y === 'object') {
      assert.deepEqual(Object.keys(x), Object.keys(y), `${what}: automation ${path}`);
      for (const k of Object.keys(x)) close(x[k], y[k], `${path}.${k}`);
      return;
    }
    assert.equal(x, y, `${what}: automation ${path}`);
  };
  close(autos.get(b), autos.get(a), 'tracks');
  autos.clear();
}
const packed = (w, r) => pack({ room: M.roomOf(w, r), items: M.itemsIn(w, r), links: [], comments: [] }, {});

const PLUG = { path: 'C:/VST3/Fx.vst3', cid: '0123456789abcdef0123456789abcdef', name: 'Fx' };
const KEYS = { path: 'C:/VST3/Keys.vst3', cid: 'fedcba9876543210fedcba9876543210', name: 'Keys' };
const notes = (R, n = 6) => Array.from({ length: 1 + R.int(n) }, () => ({ p: 36 + R.int(24), t: R.int(16) / 4, d: 0.25 + R.int(4) / 4, v: 1 + R.int(127) }));

// Audio tracks with effects (an EQ, a compressor, an Audio Effect Rack, a VST3 effect),
// instrument tracks (a synth with MIDI effects and a modulator, a Drum Rack, a VST3 instrument),
// empty tracks, a group with devices, recordings, MIDI clips and a Session slot; variant 1 a
// tempo map with ramps and meters; variant 2 a fuzzed rich song.
function startSong(variant) {
  return inStep(variant + 31, () => {
    if (variant === 2) { const x = richSong(variant + 90, 150); return packed(x.world, x.roomId); }
    const R = rng(variant + 5);
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'M30 steps' }, NOW).id;
    if (variant === 1) L.setTempo(w, r, { bpm: 97.3, beats: 4, ramp: true, points: [{ b: 8, bpm: 141, ramp: true }, { b: 16, bpm: 88 }], sigs: [{ bar: 3, beats: 7, unit: 8 }] });
    else L.setTempo(w, r, { bpm: 120 });
    L.insertDevice(w, r, 0, 'eq8');
    L.insertDevice(w, r, 0, 'compressor');
    L.setPlugin(w, r, 0, 0, PLUG);
    L.insertDevice(w, r, 0, 'lfo');
    L.setInstrument(w, r, 1, 'synth');
    L.insertDevice(w, r, 1, 'midiArp');
    L.insertDevice(w, r, 1, 'reverb');
    L.setInstrument(w, r, 2, 'drumRack');
    L.insertDevice(w, r, 2, 'saturator');
    L.setInstrument(w, r, 3, 'wavetable');
    L.setPlugin(w, r, 3, -1, KEYS);
    L.insertDevice(w, r, 3, 'chorus');
    L.setTrack(w, r, 5, { name: 'Empty' });
    L.insertDevice(w, r, 7, 'eq8');
    L.groupTracks(w, r, [8, 9]);
    L.insertDevice(w, r, 8, 'glue');
    for (let i = 0; i < 10; i++) {
      const it = M.makeItem(w, r, { kind: 'memo', media: `m-${i % 4}`, mime: 'audio/wav', seconds: 2 + R.int(8), takeName: 'Take 1', text: `A${i}`, at: R.int(30) / 2, lane: [0, 4, 6, 9][i % 4] }, NOW);
      if (R() < 0.5) L.setWarp(w, it.id, { on: true, bpm: 90 + R.int(60) });
    }
    for (let i = 0; i < 5; i++) L.addMidiClip(w, r, { lane: 1 + R.int(3), at: R.int(20), len: 1 + R.int(4), notes: notes(R) }, NOW);
    const sc = L.addScene(w, r, {}, NOW);
    L.setSlot(w, r, 1, sc.id, { kind: 'midi', name: 'S', loop: 4, notes: notes(R) });
    return packed(w, r);
  });
}

// Where Rust's flattenTrack (M30 songreturns) differs from lite.js's on purpose: the flattened
// track's MIDI effects' own fields (midiArp, ...) go with its instrument. lite.js left them saved,
// and they came back switched on when the track was given an instrument again.
function dropMidiFx(w, r, lane) {
  const t = (M.roomOf(w, r).tracks || []).find((x) => x?.lane === lane);
  if (t) for (const k of Object.keys(t)) if (L.isMidiFx(k)) delete t[k];
}

// A freeze's render (freeze.js), as song-returns.test.js makes one.
function renderOf(R, w, r, lane) {
  const row = L.sessionOf(M.roomOf(w, r)).slots[lane] || {};
  const slots = {};
  for (const [id, x] of Object.entries(row)) if (R() < 0.8) slots[id] = { media: `m-fz-${lane}-${id}`, len: 2 + R.int(4), bpm: 90 + R.int(60), key: L.frozenSlotKey(x) };
  const media = R() < 0.85 ? `m-fz-${lane}` : null;
  return {
    ...(media ? { media, at: 0, len: 2 + R.int(10) } : {}),
    ...(media && R() < 0.5 ? { warp: { bpm: 100 + R.int(40) } } : {}),
    ...(Object.keys(slots).length ? { slots } : {}),
  };
}

// One page step: { what, rust: [first command, (its answer, tracks) => more commands], js(w, r) }.
function randomStep(R, w, r) {
  const pick = (a) => (a.length ? a[R.int(a.length)] : undefined);
  const tracks = L.tracksOf(w, r);
  const n = tracks.length;
  const lane = () => R.int(n + 1);
  const audio = L.clipsOf(w, r);
  const t = () => Math.round(R.range(0, 30) * 1000) / 1000;
  const synth = (lanes) => (res, tr) => P.synthCommands(tr, lanes);
  const jsSynth = (w2, r2, lanes) => { for (const l of lanes) if (!L.tracksOf(w2, r2)[l]?.instrument) L.setTrack(w2, r2, l, { instrument: L.synthOf(null) }); };
  const S = [
    // app.js withInstruments: Record MIDI / Capture MIDI on armed tracks, some without an instrument.
    () => {
      const lanes = [...new Set([lane(), lane(), R.int(4)])].slice(0, 1 + R.int(3));
      const from = t();
      const c = { cmd: 'recordMidi', lanes, from, to: from + R.range(0.5, 8), notes: notes(R, 8).map((x) => ({ ...x, t: from + x.t / 2 })), grid: pick([0, 0.25]), merge: R() < 0.5, name: 'Captured' };
      return { what: 'record', rust: [...P.synthCommands(tracks, lanes), c], js: (w2, r2) => { jsSynth(w2, r2, lanes); return REC.recordMidi(w2, r2, c); }, last: true };
    },
    () => {
      const lanes = [...new Set([lane(), lane()])];
      const c = { cmd: 'captureLoop', lanes, at: t(), bars: 1 + R.int(4), notes: notes(R), ...(R() < 0.3 ? { bpm: 90 + R.int(60) } : {}) };
      return { what: 'capture', rust: [...P.synthCommands(tracks, lanes), c], js: (w2, r2) => { jsSynth(w2, r2, lanes); return REC.captureLoop(w2, r2, c); }, last: true };
    },
    // app.js newMidiClip and browser.js Add MIDI clip.
    () => {
      const l = lane(), at = t(), len = 0.5 + R.int(8) / 2;
      return { what: 'newMidiClip', rust: [...P.synthCommands(tracks, [l]), { cmd: 'addMidiClip', lane: l, at, len }], js: (w2, r2) => { jsSynth(w2, r2, [l]); return L.addMidiClip(w2, r2, { lane: l, at, len }); }, last: true };
    },
    () => {
      const c = pick(L.midiClipsOf(w, r));
      if (!c) return null;
      const l = lane(), at = t();
      return { what: 'addMidiClip (copy)', rust: [...P.synthCommands(tracks, [l]), { cmd: 'copyClip', id: c.id, at, lane: l }], js: (w2, r2) => { jsSynth(w2, r2, [l]); return L.copyClip(w2, c.id, { at, lane: l }); }, last: true };
    },
    // midifile.js importMidi.
    () => {
      const parts = Array.from({ length: 1 + R.int(3) }, (_, i) => {
        const ns = notes(R, 8).map((x) => ({ ...x, t: x.t + 4 * R.int(4) })).sort((a, b) => a.t - b.t || a.p - b.p);
        const first = ns[0].t;
        return { name: `Part ${i}`, notes: ns, cc: {}, first, last: Math.max(first, ...ns.map((x) => x.t + x.d)) };
      });
      const c = { cmd: 'importMidi', lane: R.int(12), tempo: R() < 0.4 ? { bpm: 100 + R.int(40), beats: 4, unit: 4, ramp: false, points: [], sigs: [] } : null, parts };
      return {
        what: 'importMidi', rust: [c, (res, tr) => P.synthCommands(tr, res?.lanes || [])],
        js: (w2, r2) => {
          if (c.tempo) L.setTempo(w2, r2, c.tempo);
          const map = L.tempoMapOf(M.roomOf(w2, r2));
          const lanes = freeLanes(L.tracksOf(w2, r2), [...L.clipsOf(w2, r2), ...L.midiClipsOf(w2, r2)], c.lane, parts.length);
          let placed = 0;
          const used = [];
          parts.forEach((part, i) => {
            const l = lanes[i];
            if (l == null) return;
            L.setTrack(w2, r2, l, { name: part.name });
            used.push(l);
            const k = partClip(part, map);
            if (L.addMidiClip(w2, r2, { lane: l, at: k.at, len: k.len, name: part.name, notes: k.notes })) placed++;
          });
          jsSynth(w2, r2, used);
          return { placed, lanes: used };
        },
      };
    },
    // convert.js Convert Harmony / Melody / Drums to MIDI.
    () => {
      const k = pick(audio);
      if (!k) return null;
      const kind = pick(['Harmony', 'Melody', 'Drums']);
      const preset = kind === 'Drums' ? P.FACTORY_KIT : P.FACTORY.find((p) => p.name === (kind === 'Harmony' ? 'Keys' : 'Lead'));
      const ns = Array.from({ length: R.int(6) }, () => ({ p: 40 + R.int(30), t: R.range(0, k.raw || 4), d: R.range(0.05, 1), v: 1 + R.int(127) }));
      const c = { cmd: 'convertToMidi', id: k.id, kind, notes: ns };
      return {
        what: 'convertToMidi', rust: [c, (clip) => (clip ? [P.presetCommand(clip.lane, preset)] : [])],
        js: (w2, r2) => {
          const tm = L.tempoMapOf(M.roomOf(w2, r2));
          const src = L.clipsOf(w2, r2).find((x) => x.id === k.id);
          const l = L.insertTracks(w2, r2, src.lane, 1);
          if (l == null) return null;
          L.setTrack(w2, r2, l, { name: `${src.name} ${kind}`.slice(0, 40) });
          const made = L.addMidiClip(w2, r2, { lane: l, at: src.at, len: src.len, name: `${src.name} (${kind})`.slice(0, 60), notes: ns.map((x) => noteInClip(src, tm, x)).filter(Boolean) });
          P.applyPreset(w2, r2, l, preset);
          return made;
        },
      };
    },
    // bounce.js pasteBounced onto an empty MIDI track (pasteTargetOf 'convert').
    () => {
      const used = new Set([...L.clipsOf(w, r), ...L.midiClipsOf(w, r)].map((x) => x.lane));
      const l = pick(tracks.filter((x) => x.instrument && !x.group && !x.frozen && !used.has(x.lane)).map((x) => x.lane));
      if (l == null) return null;
      const start = t();
      const c = { cmd: 'placeBounce', lane: l, media: `m-p${R.int(99)}`, mime: 'audio/wav', seconds: R.range(2, 10), start, segments: [{ at: start, end: start + R.range(0.5, 4), name: 'B' }], shift: R.range(-1, 3) };
      return {
        what: 'pasteBounced', rust: [{ cmd: 'setTrackInstrument', lane: l, changes: { instrument: null } }, c], last: true,
        js: (w2, r2) => {
          L.setTrack(w2, r2, l, { instrument: null });
          return placeSegments(w2, r2, { lane: l, kept: { media: c.media, mime: c.mime, seconds: c.seconds }, start: c.start, segments: c.segments, warp: spanWarp(L.tempoOf(M.roomOf(w2, r2)), c.start, c.seconds), shift: c.shift });
        },
      };
    },
    // bounce.js bounceInPlace: a track (or group) frozen and flattened, its effects kept off.
    () => {
      const free = tracks.filter((y) => !y.frozen && L.frozenGroupAbove(tracks, y.lane) == null);
      const x = (R() < 0.4 && pick(free.filter((y) => y.group))) || pick(free);
      if (!x) return null;
      const l = x.lane;
      const members = {};
      for (const m of L.groupMembers(tracks, l)) members[m] = renderOf(R, w, r, m);
      const f = renderOf(R, w, r, l);
      const seconds = f.media ? f.len + R.range(0, 1) : null;
      const flat = { cmd: 'flattenTrack', lane: l, bypass: true, ...(seconds != null ? { seconds } : {}) };
      return {
        what: x.group ? 'bounceGroupInPlace' : 'bounceInPlace', rust: [{ cmd: 'setFrozen', lane: l, frozen: f, members }, flat], last: true,
        js: (w2, r2) => {
          const t0 = L.tracksOf(w2, r2)[l];
          L.setFrozen(w2, r2, l, f, members);
          const chain = bypassedChain(t0);
          const made = L.flattenTrack(w2, r2, l, seconds != null ? { seconds } : {});
          if (made) { dropMidiFx(w2, r2, l); L.setTrack(w2, r2, l, chain); }
          return made;
        },
      };
    },
    // Freeze.js: a track frozen (so later steps meet frozen tracks), or Flatten without bypass.
    () => { const l = R.int(n); return { what: 'freeze', rust: [{ cmd: 'setFrozen', lane: l, frozen: renderOf(R, w, r, l), members: {} }], js: (w2, r2) => L.setFrozen(w2, r2, l, renderOf(rng(1), w2, r2, l), {}), sameRender: true }; },
  ];
  return S[R.int(S.length - 1)]() || null;
}

// What a step gives the page: the ids (or lanes) of what it made.
function result(x) {
  if (x && typeof x === 'object' && 'relanes' in x && 'value' in x) x = x.value;
  if (x == null || x === false) return null;
  if (x === true) return 'true';
  if (Array.isArray(x)) return x.map((y) => (y && typeof y === 'object' ? y.id ?? null : y)).join(',');
  if (typeof x === 'object' && 'placed' in x) return JSON.stringify(x);
  return x.id ?? JSON.stringify(x);
}

// The page's step in Rust: song.js command (a list: the last answer is the step's) or
// commandThen (a command and those made from its answer and the tracks it left), one step.
function rustStep(rs, s) {
  const pageTracks = () => { const x = JSON.parse(rs.snapshot()); return L.tracksOf({ format: 2, rooms: [x.room], items: x.items, links: [], comments: [] }, x.room.id); };
  rs.begin(s.what);
  try {
    if (typeof s.rust[1] === 'function') {
      const res = rs.apply(s.rust[0]);
      const v = res && typeof res === 'object' && 'relanes' in res && 'value' in res ? res.value : res;
      const more = s.rust[1](v, pageTracks());
      if (more.length) rs.apply({ cmd: 'batch', cmds: more });
      return v;
    }
    const out = rs.apply({ cmd: 'batch', cmds: s.rust });
    return s.last ? out.at(-1) : out;
  } finally {
    rs.end();
  }
}

function runSequence(name, text, seed, steps, counts) {
  const R = rng(seed);
  let counter = 0;
  clock.now = NOW;
  const js = inStep(1, (c) => { counter = c; return jsOpen(text); });
  const w = js.w, r = js.roomId;
  const rs = lib.open(text, NOW, 1, counter);
  sameView(snap(w), rs.snapshot(), `${name} opened`);
  const ids = 7000 + seed;
  rs.seed(ids, counterNow());
  Math.random = rng(ids);
  const undos = [], redos = [];
  const restore = (t) => { const s = JSON.parse(t); w.rooms[0] = s.room; w.items = s.items; w.links = s.links; w.comments = s.comments; };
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
        const s = randomStep(R, w, r);
        if (!s) continue;
        if (s.sameRender) continue; // the freeze alone is song-returns.test.js's
        for (const c of s.rust) if (typeof c === 'object') c.now = clock.now;
        what = `${s.what} ${JSON.stringify(s.rust.filter((c) => typeof c === 'object')).slice(0, 500)}`;
        const before = snap(w);
        const jr = s.js(w, r);
        restore(snap(w));
        let rr;
        try { rr = rustStep(rs, s); } catch (e) { assert.ok(false, `${name} #${i}: Rust refused ${what}: ${e.message}`); }
        assert.equal(result(rr), result(jr), `${name} #${i}: ${s.what} returns alike`);
        if (snap(w) !== before) { counts[s.what] = (counts[s.what] || 0) + 1; undos.push(before); if (undos.length > 200) undos.shift(); redos.length = 0; }
      }
      sameView(snap(w), rs.snapshot(), `${name} #${i} after ${what}`);
      assert.deepEqual(rs.history(), { undo: undos.length, redo: redos.length }, `${name} #${i}: history after ${what}`);
    }
    const start = undos.length ? undos[0] : snap(w);
    while (rs.undo() !== null) { /* back */ }
    while (undos.length) { redos.push(snap(w)); restore(undos.pop()); }
    sameView(start, rs.snapshot(), `${name}: all undone`);
    while (rs.redo() !== null) { /* forward */ }
    while (redos.length) { undos.push(snap(w)); restore(redos.pop()); }
    sameView(snap(w), rs.snapshot(), `${name}: all redone`);
  } finally {
    Math.random = real.random;
    Date.now = real.now;
    rs.close();
  }
}

check('M30 steps across families (instruments, imports, recording, bounces): Rust against the JS the page ran, with undo and redo', () => {
  const counts = {};
  for (let run = 0; run < RUNS; run++) {
    for (const variant of [0, 1, 2]) {
      const text = startSong(variant);
      for (let k = 0; k < 3; k++) runSequence(`song ${variant} seed ${run * 100 + variant * 10 + k + 1}`, text, run * 100 + variant * 10 + k + 1, 120, counts);
    }
  }
  console.log(`  steps made (and compared): ${Object.entries(counts).map(([c, n]) => `${c} ${n}`).join(', ')}`);
  for (const c of ['record', 'capture', 'newMidiClip', 'importMidi', 'convertToMidi', 'pasteBounced', 'bounceInPlace', 'bounceGroupInPlace']) assert.ok(counts[c] > 0, `${c} was exercised`);
});

check('Bounce in Place keeps the audio effects, switched off, and their plug-in slots; not the instrument or MIDI effects', () => {
  const rs = lib.open(startSong(0), NOW, 1, 0);
  try {
    const start = rs.snapshot();
    rs.begin('Bounce track in place');
    rs.apply({ cmd: 'setFrozen', lane: 1, frozen: { media: 'm-f', at: 0, len: 4 } });
    rs.apply({ cmd: 'flattenTrack', lane: 1, bypass: true });
    rs.apply({ cmd: 'setFrozen', lane: 0, frozen: { media: 'm-g', at: 0, len: 4 } });
    rs.apply({ cmd: 'flattenTrack', lane: 0, bypass: true });
    rs.apply({ cmd: 'setFrozen', lane: 3, frozen: { media: 'm-h', at: 0, len: 4 } });
    rs.apply({ cmd: 'flattenTrack', lane: 3 });
    assert.ok(rs.end());
    const x = JSON.parse(rs.snapshot());
    const tracks = L.tracksOf({ format: 2, rooms: [x.room], items: x.items, links: [], comments: [] }, x.room.id);
    assert.deepEqual(tracks[1].devices.map((d) => [d.kind, d.on]), [['eq', false], ['comp', false], ['reverb', false]], 'the synth and the arpeggiator gone, the effects off');
    assert.equal(tracks[1].instrument, null);
    assert.ok(tracks[0].devices.every((d) => d.on === false), 'every effect off');
    for (const k of ['eq', 'comp', 'eq8', 'plugin']) assert.ok(tracks[0].devices.some((d) => d.kind === k), `${k} kept`);
    assert.deepEqual(tracks[0].plugins.map((p) => [p.slot, p.name]), [[0, 'Fx']], 'the VST3 effect keeps its slot');
    assert.deepEqual(tracks[3].devices, [], 'without bypass: everything dropped');
    assert.equal(rs.undo() !== null, true);
    same(start, rs.snapshot(), 'undone whole');
  } finally {
    rs.close();
  }
});
