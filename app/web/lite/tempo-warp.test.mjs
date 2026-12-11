// Tempo changes and warped clips: what the engine is given to warp a clip as it plays (every
// mode, placed by beats, so a tempo change asks nothing new of the page), and how an export's
// renders are spread over the warp workers.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { warpOf, engineClips, sameWarp, warpMarks, needsRender, transposeOf } from './song.js';
import { pickWorker, warpWorkers } from './warp.js';

const RATE = 48000;

function song(mode = 'tones') {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Warp' }, 1000);
  const a = M.makeItem(w, room.id, { kind: 'memo', media: 'm1', seconds: 8, at: 4, lane: 0, text: 'Loop' });
  L.setTempo(w, room.id, { bpm: 120 });
  L.setWarp(w, a.id, { on: true, bpm: 100, mode });
  return { w, room, a };
}

// The engine's side (stretch.rs ClipWarp): the recording's frame at timeline frame f.
function engineSource(k, tempo, f) {
  const b = L.beatAt(L.tempoMap(tempo), f / RATE) - k.beat0;
  const p = k.points;
  let i = 0;
  while (i < p.length - 2 && p[i + 1][0] <= b) i++;
  const [a, c] = [p[i], p[i + 1]];
  return a[1] + ((b - a[0]) * (c[1] - a[1])) / (c[0] - a[0]);
}

test('a Tones clip goes to the engine by beats, and plays what the page\'s map says', () => {
  const { w, room, a } = song();
  L.addWarpMarker(w, a.id, 2);
  L.moveWarpMarker(w, a.id, 1, 5);
  const c = L.clipOf(a, room);
  const [e] = engineClips([c]);
  const k = warpOf(c, e, L.tempoOf(room));
  assert.equal(k.mode, 1);
  assert.equal(k.from, 8, 'the clip starts at 4 s: beat 8 at 120');
  assert.ok(Math.abs(k.to - k.from - c.len * 2) < 1e-4);
  // Through the clip, the engine's source frame is the page's (clipSource).
  for (const o of [0, 0.5, 1.7, 3, 4.4, c.len - 0.01]) {
    const page = L.clipSource(c, c.offset + o) * RATE;
    const eng = engineSource(k, L.tempoOf(room), (c.at + o) * RATE);
    assert.ok(Math.abs(page - eng) < 0.5, `${o} s in: page ${page}, engine ${eng}`);
  }
});

test('a tempo change asks nothing new of a clip warped in the engine', () => {
  const { w, room, a } = song('repitch');
  const before = warpOf(L.clipOf(a, room), engineClips([L.clipOf(a, room)])[0], L.tempoOf(room));
  assert.equal(before.mode, 3);
  L.setTempo(w, room.id, { bpm: 93.5 });
  const c = L.clipOf(a, room);
  const after = warpOf(c, engineClips([c])[0], L.tempoOf(room));
  assert.ok(sameWarp(after, before), 'same beats, same markers: the clip is not sent again');
  assert.ok(!sameWarp(after, { ...before, from: before.from + 0.01 }), 'moved: sent again');
});

test('Beats, Complex and Complex Pro are warped in the engine too, with their hits and sound', () => {
  for (const [mode, code] of [['beats', 0], ['complex', 2], ['complexpro', 6]]) {
    const { w, room, a } = song(mode);
    L.setWarp(w, a.id, { transpose: 5, envelope: 40, formants: 70 });
    const c = L.clipOf(a, room);
    const hits = [1000, 30000, 61000];
    const marks = warpMarks(c, hits, 8 * RATE);
    const k = warpOf(c, engineClips([c])[0], L.tempoOf(room), { marks });
    assert.equal(k.mode, code, mode);
    assert.equal(k.from, 8);
    assert.deepEqual(k.marks, marks);
    assert.equal(k.transpose, 5);
    assert.equal(k.envelope, 0.4);
    assert.equal(k.formants, 0.7);
    // A tempo change asks nothing new of it.
    L.setTempo(w, room.id, { bpm: 97 });
    const c2 = L.clipOf(a, room);
    assert.ok(sameWarp(warpOf(c2, engineClips([c2])[0], L.tempoOf(room), { marks }), k), `${mode}: not sent again`);
    assert.ok(!sameWarp({ ...k, transpose: 4 }, k), 'transposed: sent again');
    assert.ok(!sameWarp({ ...k, marks: marks.slice(1) }, k), 'other hits: sent again');
    // An export plays the warp worker's render instead.
    assert.deepEqual(warpOf(c2, engineClips([c2])[0], L.tempoOf(room), { marks, offline: true }), { mode: 4 });
  }
  const { w, room, a } = song('beats');
  L.setWarp(w, a.id, { on: false });
  const p = L.clipOf(a, room);
  assert.equal(warpOf(p, engineClips([p])[0], L.tempoOf(room)), null);
});

test('Beats cuts at its hits and markers (or every sixteenth with none); Complex at its hits', () => {
  const { w, room, a } = song('beats');
  L.addWarpMarker(w, a.id, 2);
  const c = L.clipOf(a, room);
  assert.deepEqual(warpMarks(c, [500, 96000], 8 * RATE), [0, 500, 96000]);
  assert.deepEqual(warpMarks(c, [], 8 * RATE), [0, 96000], 'the markers and nothing else');
  L.setWarp(w, a.id, { markers: [] });
  const bare = warpMarks(L.clipOf(a, room), [], 8 * RATE);
  assert.equal(bare.length, 54, 'every sixteenth of 8 s at 100 bpm');
  L.setWarp(w, a.id, { mode: 'complex' });
  assert.deepEqual(warpMarks(L.clipOf(a, room), [500, 96000], 8 * RATE), [500, 96000]);
});

test('a transposed clip needs a render in an export; Tones and Re-Pitch keep their pitch', () => {
  const { w, room, a } = song('complex');
  L.setWarp(w, a.id, { bpm: 120 }); // one to one
  assert.equal(needsRender(L.clipOf(a, room)), false);
  L.setWarp(w, a.id, { transpose: -7 });
  assert.equal(needsRender(L.clipOf(a, room)), true);
  assert.equal(transposeOf(L.clipOf(a, room).warp), -7);
  L.setWarp(w, a.id, { mode: 'tones' });
  assert.equal(transposeOf(L.clipOf(a, room).warp), 0);
  assert.equal(needsRender(L.clipOf(a, room)), false);
  // Saved: the transposition to the hundredth, within ±48; formants 0..100; Complex Pro a mode.
  assert.deepEqual(L.warpOf({ warp: { on: true, bpm: 100, mode: 'complexpro', transpose: 60.123, formants: 130 } }), { on: true, bpm: 100, mode: 'complexpro', transpose: 48, formants: 100 });
  assert.equal(L.warpOf({ warp: { transpose: -3.456 } }).transpose, -3.46);
  assert.equal('transpose' in L.warpOf({ warp: { transpose: 0 } }), false);
});

test('renders spread over the warp workers; one recording stays on its worker', () => {
  assert.equal(warpWorkers(1), 1);
  assert.equal(warpWorkers(4), 3);
  assert.equal(warpWorkers(16), 4);
  const busy = [0, 0, 0], home = new Map();
  const at = [];
  for (const id of ['a', 'b', 'c', 'a', 'd']) {
    const i = pickWorker(busy, home, id);
    busy[i]++;
    at.push(i);
  }
  assert.deepEqual(at.slice(0, 3), [0, 1, 2], 'three recordings, three workers');
  assert.equal(at[3], at[0], 'the same recording goes where it is kept');
  assert.equal(at[4], 1, 'a new one to the least busy');
});
