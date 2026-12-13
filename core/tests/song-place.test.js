// Placing what the page made elsewhere, as Rust commands (ripple-song src/cmd/place.rs and
// src/cmd/steps.rs, M30 songimport) against the JS they stand in for, kept here as the oracle:
// Separate to Stems' placement (app/web/lite/stemrange.js and convert.js's change), the bounces'
// placement (bounce.js), a MIDI file's import with its tempo map (midifile.js, smf.js partClip),
// Convert to MIDI (convert.js noteInClip and its change) and the controller surface's step and
// quantise edits (surface-steps.js pressStep, core/steps.js applySeq, notes.js quantize). Random
// sequences with undo and redo leave both songs byte-identical after every step; the queries
// (stem parts, the warp drag's preview) answer as the JS did. Needs scripts/build-web.sh first.
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import * as A from '../arrange.js';
import { unpack, pack } from '../bundle.js';
import { tidyBundle } from '../tidy.js';
import { loadSong } from '../song-wasm.js';
import { rng } from './random-song.js';
import * as SR from '../../app/web/lite/stemrange.js';
import { placeSegments, spanWarp, mixerOf, bounceName } from '../../app/web/lite/bounce.js';
import { freeLanes } from '../../app/web/lite/midifile.js';
import { partClip } from '../../app/web/lite/smf.js';
import { noteInClip } from '../../app/web/lite/convert.js';
import { pressStep } from '../../app/web/lite/surface-steps.js';
import { quantize } from '../../app/web/lite/notes.js';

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
// Compared as the page reads it: everything byte for byte but the saved tracks and MIDI clips,
// which are compared as tracksOf and midiClipsOf read them (Rust's setTrack keeps the fields it doesn't normalise as
// saved, where lite.js's setTrack rewrote them: docs/song.md, M29 songtracks).
const view = (text) => {
  const s = JSON.parse(text);
  const tracks = L.tracksOf({ format: 2, rooms: [s.room], items: s.items, links: [], comments: [] }, s.room.id);
  // MIDI clips as read too: lite.js rewrote every clip on any MIDI edit (normMidi), Rust the one
  // it edits (a clip a tempo change left a hair under its 0.05 s floor stays so until then).
  const midi = Array.isArray(s.room.midi) ? L.midiClipsOf({ format: 2, rooms: [s.room], items: [], links: [], comments: [] }, s.room.id) : s.room.midi;
  return JSON.stringify({ ...s, room: { ...s.room, tracks: undefined, midi }, tracks });
};

// ---- Songs ----

const notes = (R, n = 6) => Array.from({ length: 1 + R.int(n) }, () => ({ p: 36 + R.int(12), t: R.int(16) / 4, d: 0.25 + R.int(4) / 4, v: 1 + R.int(127) }));

// Audio clips (warped with markers, trimmed, faded, crossfaded, with curved envelopes), MIDI
// clips (some with step patterns), Session slots, a take group, group tracks, track automation;
// a tempo map with ramps and meters (`metered`) or one tempo.
function placeSong(seed, metered) {
  return inStep(seed, () => {
    const R = rng(seed);
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Place' }, NOW).id;
    if (metered) L.setTempo(w, r, { bpm: 97.3, beats: 4, ramp: true, points: [{ b: 8, bpm: 141, ramp: true }, { b: 16, bpm: 88 }, { b: 40, bpm: 123.7 }], sigs: [{ bar: 3, beats: 7, unit: 8 }, { bar: 6, beats: 3 }] });
    else L.setTempo(w, r, { bpm: 120 });
    for (let l = 0; l < 10; l++) L.setTrack(w, r, l, { name: R() < 0.7 ? `T${l}` : '', gain: R() < 0.3 ? 0.5 : 1, sends: [R() < 0.5 ? 0.3 : 0, 0] });
    L.groupTracks(w, r, [6, 7]);
    for (let i = 0; i < 14; i++) {
      const it = M.makeItem(w, r, { kind: 'memo', media: `m-${i % 4}`, mime: 'audio/wav', seconds: 2 + R.int(8), takeName: 'Take 1', text: R() < 0.8 ? `A${i}` : '', at: R.int(40) / 2, lane: R.int(6) }, NOW);
      if (R() < 0.5) L.setWarp(w, it.id, { on: true, bpm: 90 + R.int(60), ...(R() < 0.6 ? { markers: [{ s: 0, b: 0 }, { s: 1, b: 1.7 }, { s: 1.5, b: 3 }] } : {}) });
      if (R() < 0.4) L.trimClip(w, it.id, { start: R.range(0, 0.5), end: R.range(1.5, 2) });
      if (R() < 0.4) L.fadeClip(w, it.id, { fadeIn: 0.1, fadeOut: 0.2 });
      if (R() < 0.3) A.setCrossfade(w, it.id, 0.05);
      if (R() < 0.4) A.setClipEnvelope(w, it.id, 'gain', [[0, 1, 0.5], [0.5, 0.2], [1.5, 0.8, -0.7], [2.5, 0.4]]);
      if (R() < 0.2) A.setClipEnvelope(w, it.id, 'pan', [[0.2, -0.5], [1.2, 0.5]]);
    }
    for (let i = 0; i < 8; i++) {
      const c = L.addMidiClip(w, r, { lane: 1 + R.int(6), at: R.int(30), len: 1 + R.int(6), notes: notes(R) }, NOW);
      if (R() < 0.4) L.updateMidi(w, c.id, { seq: pressStep(null, 36, R.int(8), 100) });
    }
    L.addTakeGroup(w, r, { lane: 8, at: 4, takes: [{ media: 'm-1', mime: 'audio/wav', seconds: 8 }, { media: 'm-2', mime: 'audio/wav', seconds: 8 }] }, NOW);
    L.setAutomation(w, r, 1, 'gain', [[0, 0.5], [4, 1], [9, 0.2, 0.5]]);
    L.setAutomation(w, r, 2, 'pan', [[3, -0.5], [12, 0.5]]);
    L.setAutomation(w, r, 2, 'sendA', [[1, 0.2], [5, 0.9]]);
    const sc = L.addScene(w, r, {}, NOW);
    L.setSlot(w, r, 1, sc.id, { kind: 'midi', name: 'S', loop: 4, notes: notes(R) });
    L.setSlot(w, r, 2, sc.id, { kind: 'midi', name: 'T', loop: 4, notes: [{ p: 40, t: 0, d: 1, v: 100 }] });
    return pack({ room: M.roomOf(w, r), items: M.itemsIn(w, r), links: [], comments: [] }, {});
  });
}

// ---- Commands ----

const LABELS = ['Vocals', 'Drums', 'Bass', 'Other'];

function randomCommand(R, w, r, state) {
  const pick = (a) => (a.length ? a[R.int(a.length)] : undefined);
  const audio = L.clipsOf(w, r);
  const midi = L.midiClipsOf(w, r);
  const room = w.rooms[0];
  const t = () => Math.round(R.range(0, 40) * 1000) / 1000;
  const segs = (start) => {
    const out = [];
    let a = start + R.range(0, 1);
    for (let k = 0; k < 1 + R.int(3); k++) { const e = a + R.range(0.2, 3); out.push({ at: a, end: e, name: R() < 0.8 ? `C${R.int(9)}` : '' }); a = e + R.range(0, 2); }
    return out;
  };
  const C = [
    () => {
      const rows = LABELS.filter(() => R() < 0.6).slice(0, 3);
      if (!rows.length) rows.push('Drums');
      const range = R() < 0.5 ? (() => { const a = t(); return { start: a, end: a + R.range(0.5, 8) }; })() : null;
      const ids = audio.filter(() => R() < 0.25).map((c) => c.id).slice(0, 3);
      return { cmd: 'separateStems', rows, range, parts: ids.map((id) => ({ id, stems: rows.map((_, k) => ({ media: `m-s${R.int(99)}`, seconds: R.range(0.5, 6), ...(k === 1 ? { mime: 'audio/wav' } : {}) })) })) };
    },
    () => {
      const n = L.trackCount(w, r);
      const lanes = [...new Set([R.int(n), R.int(n)])].filter(() => R() < 0.8);
      return { cmd: 'bounceToNewTrack', sources: lanes.map((lane) => { const start = t(); return { lane, media: `m-b${R.int(99)}`, mime: 'audio/wav', seconds: R.range(2, 12), start, segments: segs(start) }; }) };
    },
    () => { const start = t(); return { cmd: 'placeBounce', lane: R.int(9), media: `m-p${R.int(99)}`, mime: 'audio/wav', seconds: R.range(2, 12), start, segments: segs(start), shift: R.range(-2, 4) }; },
    () => { const c = pick(audio.filter((x) => !x.warp.on)); const from = c ? c.at - R.range(0, 1) : 0; return { cmd: 'layoutBounce', id: c?.id, from, seconds: R.range(4, 20), segments: R() < 0.15 ? [] : segs(from) }; },
    () => { const g = pick(L.takeGroupsOf(w, r)); return { cmd: 'addBounceTake', group: g?.id, media: `m-t${R.int(99)}`, mime: 'audio/wav', seconds: g ? g.length : 3 }; },
    () => {
      const parts = Array.from({ length: 1 + R.int(3) }, (_, i) => {
        const ns = notes(R, 8).map((x) => ({ ...x, t: x.t + 4 * R.int(4) })).sort((a, b) => a.t - b.t || a.p - b.p);
        const first = ns[0].t;
        return { name: `Part ${i}`, notes: ns, cc: R() < 0.5 ? { cc1: [[first, 10], [first + 1, 90], [first + 99, 3]] } : {}, first, last: Math.max(first, ...ns.map((x) => x.t + x.d)) };
      });
      const tempo = R() < 0.5 ? { bpm: 100 + R.int(40), beats: 4, unit: 4, ramp: false, points: R() < 0.5 ? [{ b: 8, bpm: 90 }] : [], sigs: R() < 0.3 ? [{ bar: 3, beats: 3 }] : [] } : null;
      return { cmd: 'importMidi', lane: R.int(12), tempo, parts };
    },
    () => { const c = pick(audio); return { cmd: 'convertToMidi', id: c?.id, kind: pick(['Harmony', 'Melody', 'Drums']), notes: Array.from({ length: R.int(8) }, () => ({ p: 40 + R.int(30), t: R.range(-0.5, c ? c.raw : 4), d: R.range(0.01, 1), v: 1 + R.int(127) })) }; },
    () => { const lane = 1 + R.int(6); const open = R() < 0.3 ? pick(midi.filter((c) => c.lane === lane))?.id ?? null : null; return { cmd: 'stepPress', lane, open, t: t(), pitch: pick([36, 38, 42, 46, 49, 50]), step: R.int(18), v: 1 + R.int(127) }; },
    () => { const lane = 1 + R.int(6); const c = pick(midi.filter((x) => x.lane === lane)); return { cmd: 'stepPress', lane, open: null, t: c ? c.at + R.range(0, c.len) : t(), pitch: pick([36, 38, 42]), step: R.int(16), v: 100 }; },
    () => ({ cmd: 'quantizeNotes', id: pick(midi)?.id, grid: pick([0, 0.25, 0.5, 1 / 3]), amount: pick([100, 50, undefined]), start: pick([true, false, undefined]), end: pick([true, false]) }),
    () => { const ses = L.sessionOf(room); return { cmd: 'quantizeNotes', lane: pick([1, 2, 3]), scene: ses.scenes[0]?.id, grid: 0.5, amount: 75, end: R() < 0.5 }; },
  ];
  return JSON.parse(JSON.stringify(C[R.int(C.length)]()));
}

// The JS each command stands in for (the oracle), as the page ran it.
function jsExec(w, r, c, now) {
  switch (c.cmd) {
    case 'separateStems': {
      const range = c.range || null;
      const clips = L.clipsOf(w, r);
      const parts = c.parts.map((p) => { const k = clips.find((x) => x.id === p.id); return k ? { c: k, part: SR.stemPart(k, range), stems: p.stems } : null; }).filter((x) => x && x.part);
      const lanes = [...new Set(parts.map((x) => x.c.lane))];
      const ids = [];
      for (const lane of [...lanes].sort((a, b) => b - a)) {
        const at = L.insertTracks(w, r, lane, c.rows.length);
        if (at == null) continue;
        const name = L.tracksOf(w, r)[lane].name;
        c.rows.forEach((l, k) => L.setTrack(w, r, at + k, { name: `${name} ${l}`.slice(0, 40) }));
        const here = parts.filter((x) => x.c.lane === lane);
        for (const { c: k, part, stems } of here) {
          const item = M.itemOf(w, k.id);
          const fields = SR.stemFields(item, k, part);
          c.rows.forEach((l, j) => {
            const s = stems[j];
            const stem = L.stemItem(w, k.id, { lane: at + j, media: s.media, mime: s.mime, seconds: s.seconds, text: `${k.name} (${l})` }, now);
            if (!stem) return;
            SR.placeStem(w, stem.id, fields);
            ids.push(stem.id);
          });
        }
        if (!range) L.setTrack(w, r, lane, { mute: true });
        else for (const { c: k, part } of here) SR.silencePart(w, k, part);
      }
      return ids;
    }
    case 'bounceToNewTrack': {
      const tracks = L.tracksOf(w, r);
      const tempo = L.tempoOf(M.roomOf(w, r));
      const done = c.sources.filter((s) => tracks[s.lane]).map((s) => ({ s, t: tracks[s.lane], warp: spanWarp(tempo, s.start, s.seconds) }));
      const lanes = [];
      for (const d of [...done].sort((a, b) => b.s.lane - a.s.lane)) {
        const members = L.groupMembers(L.tracksOf(w, r), d.s.lane);
        const last = members.length ? Math.max(...members) : d.s.lane;
        const at = L.insertTracks(w, r, last, 1);
        if (at == null) continue;
        L.setTrack(w, r, at, { ...mixerOf(d.t), output: d.t.output ?? null });
        placeSegments(w, r, { lane: at, kept: { media: d.s.media, mime: d.s.mime, seconds: d.s.seconds }, start: d.s.start, segments: d.s.segments, warp: d.warp });
        L.setTrack(w, r, d.s.lane, { active: false });
        for (let i = 0; i < lanes.length; i++) if (lanes[i] >= at) lanes[i]++;
        lanes.push(at);
      }
      return lanes.sort((a, b) => a - b);
    }
    case 'placeBounce': {
      const warp = spanWarp(L.tempoOf(M.roomOf(w, r)), c.start, c.seconds);
      return placeSegments(w, r, { lane: c.lane, kept: { media: c.media, mime: c.mime, seconds: c.seconds }, start: c.start, segments: c.segments, warp, shift: c.shift });
    }
    case 'layoutBounce': {
      const src = M.itemOf(w, c.id);
      if (!src) return null;
      const out = c.segments.map((s, k) => {
        let item = src;
        if (k > 0) { item = JSON.parse(JSON.stringify(src)); item.id = M.newId('i'); w.items.push(item); }
        M.updateItem(w, item.id, { at: s.at, text: bounceName(s.name), trim: { start: s.at - c.from, end: Math.min(c.seconds, s.end - c.from) } });
        return M.itemOf(w, item.id);
      });
      if (!c.segments.length) M.removeItem(w, src.id);
      return out;
    }
    case 'addBounceTake': {
      const g = L.takeGroupOf(w, r, c.group);
      if (!g) return null;
      const take = { id: M.newId('t'), media: c.media, mime: c.mime, seconds: c.seconds, name: bounceName(`Take ${g.takes.length + 1}`), created: Date.now() };
      for (const sg of g.segments) { const item = M.itemOf(w, sg.id); if (item) { item.takes.push({ ...take }); M.updateItem(w, item.id, {}); } }
      return take;
    }
    case 'importMidi': {
      if (c.tempo) L.setTempo(w, r, c.tempo);
      const map = L.tempoMapOf(M.roomOf(w, r));
      const lanes = freeLanes(L.tracksOf(w, r), [...L.clipsOf(w, r), ...L.midiClipsOf(w, r)], c.lane, c.parts.length);
      let placed = 0;
      const used = [];
      c.parts.forEach((part, i) => {
        const l = lanes[i];
        if (l == null) return;
        L.setTrack(w, r, l, { name: part.name });
        used.push(l);
        const k = partClip(part, map);
        const clip = L.addMidiClip(w, r, { lane: l, at: k.at, len: k.len, name: part.name, notes: k.notes });
        if (clip && Object.keys(k.cc).length) L.updateMidi(w, clip.id, { cc: k.cc });
        if (clip) placed++;
      });
      return { placed, lanes: used };
    }
    case 'convertToMidi': {
      const k = L.clipsOf(w, r).find((x) => x.id === c.id);
      if (!k) return null;
      const tm = L.tempoMapOf(M.roomOf(w, r));
      const ns = c.notes.map((n) => noteInClip(k, tm, n)).filter(Boolean);
      const lane = L.insertTracks(w, r, k.lane, 1);
      if (lane == null) return null;
      L.setTrack(w, r, lane, { name: `${k.name} ${c.kind}`.slice(0, 40) });
      return L.addMidiClip(w, r, { lane, at: k.at, len: k.len, name: `${k.name} (${c.kind})`.slice(0, 60), notes: ns });
    }
    case 'stepPress': {
      const tmap = () => L.tempoMapOf(M.roomOf(w, r));
      const clips = L.midiClipsOf(w, r).filter((x) => x.lane === c.lane);
      let k = (c.open && clips.find((x) => x.id === c.open)) || clips.find((x) => x.at <= c.t + 1e-6 && c.t < x.at + x.len) || null;
      if (!k) {
        const map = tmap();
        const bar = L.barAt(map, L.beatAt(map, Math.max(0, c.t)));
        const at = L.timeAt(map, bar.b0);
        k = L.addMidiClip(w, r, { lane: c.lane, at, len: L.timeAt(map, bar.b0 + bar.beats) - at, name: 'Steps' });
        if (!k) return null;
      }
      const seq = pressStep(k.seq || null, c.pitch, c.step, c.v);
      if (!seq) return null;
      const span = { from: k.offset || 0, len: L.beatAt(tmap(), k.at + k.len) - L.beatAt(tmap(), k.at) };
      return L.updateMidi(w, k.id, { seq, notes: L.applySeq(k.notes, k.seq || null, seq, span) });
    }
    case 'quantizeNotes': {
      const slot = c.scene != null ? L.sessionSlot(M.roomOf(w, r), c.lane, c.scene) : null;
      const k = c.scene != null ? null : L.midiClipsOf(w, r).find((x) => x.id === c.id);
      const ns = slot ? slot.notes : k?.notes;
      if ((slot && slot.kind !== 'midi') || !ns || (c.scene == null && !k)) return null;
      const next = quantize(ns, new Set(), { grid: c.grid > 0 ? c.grid : 0.25, amount: (c.amount ?? 100) / 100, start: c.start ?? true, end: !!c.end });
      const unchanged = ns.length === next.length && ns.every((n, i) => Math.abs(n.t - next[i].t) < 1e-9 && Math.abs(n.d - next[i].d) < 1e-9);
      if (unchanged) return null;
      return slot ? L.updateSlot(w, r, c.lane, c.scene, { notes: next }) : L.updateMidi(w, k.id, { notes: next });
    }
    default: throw new Error(`no JS for ${c.cmd}`);
  }
}

// What a command returns, compared: the lanes, the ids of what it made.
function result(x) {
  if (x && typeof x === 'object' && 'relanes' in x && 'value' in x) x = x.value;
  if (x == null) return null;
  if (Array.isArray(x)) return x.map((y) => (typeof y === 'object' ? y?.id ?? null : y)).join(',');
  if (typeof x === 'object' && 'placed' in x) return JSON.stringify(x);
  return x.id ?? (typeof x === 'object' ? 'object' : JSON.stringify(x));
}

// The JS world as the page's copy holds it: through JSON (no undefined fields).
function settle(w) {
  const s = JSON.parse(snap(w));
  w.rooms[0] = s.room; w.items = s.items; w.links = s.links; w.comments = s.comments;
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
      } else if (roll < 0.15) {
        what = 'redo';
        const s = redos.pop();
        if (s) { undos.push(snap(w)); restore(s); }
        assert.equal(rs.redo() !== null, !!s, `${name} #${i}: redo agrees`);
      } else {
        const c = randomCommand(R, w, r);
        c.now = clock.now;
        what = JSON.stringify(c).slice(0, 600);
        const before = snap(w);
        const jsOut = result(jsExec(w, r, c, clock.now));
        settle(w);
        let rr;
        try { rr = rs.apply(c); } catch (e) { assert.ok(false, `${name} #${i}: Rust refused ${what}: ${e.message}`); }
        assert.equal(result(rr), jsOut, `${name} #${i}: ${c.cmd} returns alike (${what})`);
        counts[c.cmd] = (counts[c.cmd] || 0) + (snap(w) !== before ? 1 : 0);
        if (snap(w) !== before) { undos.push(before); if (undos.length > 200) undos.shift(); redos.length = 0; }
      }
      const rsText = rs.snapshot();
      same(view(snap(w)), view(rsText), `${name} #${i} after ${what}`);
      // The same as read; from here on the same as saved too, so the next step starts alike.
      const rt = JSON.parse(rsText).room.tracks;
      if (rt === undefined) delete w.rooms[0].tracks; else w.rooms[0].tracks = rt;
      const rm = JSON.parse(rsText).room.midi;
      if (rm === undefined) delete w.rooms[0].midi; else w.rooms[0].midi = rm;
      assert.deepEqual(rs.history(), { undo: undos.length, redo: redos.length }, `${name} #${i}: history after ${what}`);
    }
    const start = undos.length ? undos[0] : snap(w);
    while (rs.undo() !== null) { /* back */ }
    while (undos.length) { redos.push(snap(w)); restore(undos.pop()); }
    same(view(start), view(rs.snapshot()), `${name}: all undone`);
    while (rs.redo() !== null) { /* forward */ }
    while (redos.length) { undos.push(snap(w)); restore(redos.pop()); }
    same(view(snap(w)), view(rs.snapshot()), `${name}: all redone`);
  } finally {
    Math.random = real.random;
    Date.now = real.now;
    rs.close();
  }
}

const RUNS = Number(process.env.SONG_RS_RUNS) || 1;

check('stems, bounces, MIDI import, Convert to MIDI, steps and quantise: JS and Rust identical after every step, with undo and redo', () => {
  const counts = {};
  const songs = [['one tempo', placeSong(5, false)], ['tempo map', placeSong(9, true)], ['one tempo (2)', placeSong(21, false)], ['tempo map (2)', placeSong(33, true)]];
  for (let n = 0; n < RUNS; n++) {
    for (const [i, [name, text]] of songs.entries()) runSequence(name, text, 61 + i + 100 * n, 160, counts);
  }
  console.log(`  edits that changed the song: ${Object.entries(counts).sort().map(([k, v]) => `${k} ${v}`).join(', ')}`);
  for (const k of ['separateStems', 'bounceToNewTrack', 'placeBounce', 'layoutBounce', 'addBounceTake', 'importMidi', 'convertToMidi', 'stepPress', 'quantizeNotes']) {
    assert.ok(counts[k] > 0, `${k} was exercised`);
  }
});

check('the queries answer as the JS did: stem parts and the warp drag', () => {
  for (const [seed, metered] of [[5, false], [9, true], [33, true]]) {
    const text = placeSong(seed, metered);
    const { w, roomId: r } = inStep(1, () => jsOpen(text));
    const rs = lib.open(text, NOW, 1);
    const clips = L.clipsOf(w, r);
    const R = rng(seed);
    for (let k = 0; k < 40; k++) {
      const range = R() < 0.6 ? (() => { const a = R.range(0, 30); return { start: a, end: a + R.range(0, 8), lanes: R() < 0.5 ? [0, 1, 2] : undefined }; })() : null;
      const ids = clips.filter(() => R() < 0.5).map((c) => c.id);
      const want = (range ? SR.clipsInRange(clips.filter((c) => ids.includes(c.id)), { ...range, lanes: range.lanes ? new Set(range.lanes) : undefined }) : clips.filter((c) => ids.includes(c.id)))
        .map((c) => ({ c, part: SR.stemPart(c, range) })).filter((x) => x.part)
        .map(({ c, part }) => ({ id: c.id, lane: c.lane, media: c.media, name: c.name, at: part.at, end: part.end, from: part.from, to: part.to }));
      assert.deepEqual(rs.read({ ask: 'stemParts', ids, range }), want, `stem parts #${k}`);
    }
    // The warp drag: a new marker on a transient, or one there; the preview as it moves.
    for (const c of clips) {
      const item = M.itemOf(w, c.id);
      for (const g of [{ s: c.raw * 0.37 }, ...(c.warp.markers?.length ? [{ i: 1 }] : [])]) {
        const scratch = { items: [structuredClone(item)], rooms: [structuredClone(w.rooms[0])], links: [], comments: [] };
        const made = g.i == null;
        const i = made ? L.addWarpMarker(scratch, c.id, g.s) : g.i;
        const pre = scratch.items[0];
        const ms = L.warpOf(pre).markers;
        const d = rs.read({ ask: 'warpDrag', id: c.id, ...g });
        assert.equal(d.i, i, 'the marker dragged');
        assert.equal(d.lo, i > 0 ? ms[i - 1].b + 1 / 64 : null, 'its low end');
        assert.equal(d.hi, i + 1 < ms.length ? ms[i + 1].b - 1 / 64 : null, 'its high end');
        assert.deepEqual(d.item.warp, pre.warp, 'the item the drag starts from');
        for (const b of [ms[i].b + 0.5, ms[i].b - 3, 99]) {
          const jsView = L.clipOf({ ...pre, ...L.rewarp(pre, L.movedMarkers(L.warpOf(pre), i, b)) }, w.rooms[0]);
          const rsView = L.clipOf(rs.read({ ask: 'warpMove', item: d.item, i: d.i, b }), w.rooms[0]);
          assert.equal(JSON.stringify(rsView), JSON.stringify(jsView), `the preview at beat ${b}`);
        }
      }
    }
    rs.close();
  }
});

check('placing 2,000 stems, bounce clips and steps stays fast in Rust', () => {
  const s = lib.create('Many', NOW, 1);
  for (let i = 0; i < 2000; i++) s.apply({ cmd: 'addClip', lane: i % 16, at: (i >> 4) * 2, media: `m-${i % 32}`, mime: 'audio/wav', seconds: 2, takeName: 'Take 1', text: 'Clip', now: NOW + i });
  const items = JSON.parse(s.snapshot()).items;
  let t0 = performance.now();
  for (let k = 0; k < 20; k++) s.apply({ cmd: 'separateStems', rows: ['Drums', 'Bass'], parts: items.filter((it) => it.lane === k % 16).slice(0, 5).map((it) => ({ id: it.id, stems: [{ media: 'm-a', seconds: 2 }, { media: 'm-b', seconds: 2 }] })) });
  const stems = performance.now() - t0;
  t0 = performance.now();
  for (let k = 0; k < 200; k++) s.apply({ cmd: 'placeBounce', lane: 3, media: 'm-x', seconds: 8, start: k * 8, segments: [{ at: k * 8, end: k * 8 + 2, name: 'B' }, { at: k * 8 + 3, end: k * 8 + 5, name: 'B' }] });
  const bounce = performance.now() - t0;
  t0 = performance.now();
  for (let k = 0; k < 500; k++) s.apply({ cmd: 'stepPress', lane: 40, t: (k % 50) * 2, pitch: 36 + (k % 5), step: k % 16, v: 100 });
  const steps = performance.now() - t0;
  console.log(`  20 separations of 5 clips into 2 stems ${stems.toFixed(0)} ms, 200 bounce pastes ${bounce.toFixed(0)} ms, 500 steps ${steps.toFixed(0)} ms`);
  assert.ok(stems < 4000 && bounce < 4000 && steps < 4000, 'fast enough');
  s.close();
});
