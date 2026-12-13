// node --test app/web/lite/stemrange.test.mjs
// Separating a part of a clip (Live 12.4): the audible part, a time selection, the stem's clip
// moved onto the part's own recording so it plays the same audio at the same moments, the
// original's part silenced, and which tracks a separation makes (Merge to Single Track).
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { stemPart, stemFields, placeStem, silencePart, clipsInRange, cropPoints, shiftMarkers, stemRows, canMerge, sourceAt, RATE } from './stemrange.js';
import { STEMS } from './convert.js';

// A song with one audio clip on lane 1: 20 s of recording at 3 s, trimmed to 2..14 s. Warped
// (with markers and a tempo change part-way) when `warped`.
function song({ warped = false, envelopes = null } = {}) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Stems' }, 1000);
  const a = M.makeItem(w, room.id, { kind: 'memo', media: 'ma', mime: 'audio/wav', seconds: 20, at: 3, lane: 1, text: 'Song' }, 1100);
  L.trimClip(w, a.id, { start: 2, end: 14 });
  if (warped) {
    L.setWarp(w, a.id, { on: true, bpm: 100, markers: [{ s: 1, b: 1.5 }, { s: 6, b: 10 }, { s: 11, b: 17 }] });
    L.addTempoPoint(w, room.id, 12, 140, true);
  }
  if (envelopes) for (const [k, p] of Object.entries(envelopes)) M.updateItem(w, a.id, { envelopes: { ...(M.itemOf(w, a.id).envelopes || {}), [k]: p } });
  return { w, room, a };
}
const clip = (w, room, id) => L.clipsOf(w, room.id).find((c) => c.id === id);

// Separates `part` of the clip into a stem (a stand-in recording of the part's length) and
// returns the stem as a clip, and the part's first second in the old recording.
function separate(w, room, id, range = null) {
  const c = clip(w, room, id);
  const part = stemPart(c, range);
  const item = M.itemOf(w, id);
  const f = stemFields(item, c, part);
  const stem = L.stemItem(w, id, { lane: 2, media: 'mv', seconds: (part.to - part.from) / RATE, text: 'Song (Vocals)' });
  placeStem(w, stem.id, f);
  return { c, part, s: clip(w, room, stem.id), s0: part.from / RATE, item: M.itemOf(w, stem.id) };
}

// Every moment of [a, b) on the time scale, the stem plays the second of its recording that is
// the original's second there, less where the part starts.
function samePlay(o, s, s0, a, b) {
  assert.ok(Math.abs(s.at - a) < 1e-6, `starts at ${a} (${s.at})`);
  assert.ok(Math.abs(s.at + s.len - b) < 1e-5, `ends at ${b} (${s.at + s.len})`);
  let worst = 0;
  for (let k = 0; k <= 200; k++) {
    const t = a + ((b - a) * k) / 200;
    worst = Math.max(worst, Math.abs(sourceAt(s, t) + s0 - sourceAt(o, t)));
  }
  assert.ok(worst < 1 / RATE, `the same audio at every moment (off by ${worst * RATE} samples)`);
}

test('the audible part only: the recording between the clip\'s start and end, nothing else', () => {
  const { w, room, a } = song();
  const { c, part, s, s0, item } = separate(w, room, a.id);
  assert.deepEqual([part.from, part.to], [2 * RATE, 14 * RATE], 'the trimmed part of the 20 s, not all of it');
  assert.equal(item.takes[0].seconds, 12);
  samePlay(c, s, s0, c.at, c.at + c.len);
  assert.equal(s.offset, 0);
});

test('a warped clip under a tempo ramp: the stem lands on the same beats', () => {
  const { w, room, a } = song({ warped: true });
  const { c, s, s0, item } = separate(w, room, a.id);
  samePlay(c, s, s0, c.at, c.at + c.len);
  assert.ok(item.warp.markers.length >= 3, 'the markers inside came across, with one at each end');
});

test('a time selection: only what it covers, warped or not', () => {
  for (const warped of [false, true]) {
    const { w, room, a } = song({ warped });
    const c0 = clip(w, room, a.id);
    const range = { start: c0.at + 2.25, end: c0.at + 7.5 };
    const { c, part, s, s0, item } = separate(w, room, a.id, range);
    samePlay(c, s, s0, range.start, range.end);
    assert.ok(part.to - part.from < (c.src[1] - c.src[0]) * RATE, 'less than the clip');
    assert.deepEqual(item.fade, { in: 0, out: 0 }, 'cut edges have no fades of the original');
    // A selection reaching past the clip takes the clip's own end.
    const wide = stemPart(c, { start: c.at + 1, end: c.at + c.len + 5 });
    assert.ok(Math.abs(wide.end - (c.at + c.len)) < 1e-9);
    assert.equal(stemPart(c, { start: c.at + c.len + 1, end: c.at + c.len + 2 }), null, 'outside: nothing');
  }
});

test('clip envelopes move with the audio, curves and all', () => {
  const env = { gain: [[1, 0.2], [4, 1, 0.6], [9, 0.1], [13, 0.5, -0.4], [16, 0.9]], pan: [[3, -1], [12, 1]] };
  const { w, room, a } = song({ envelopes: env });
  const c0 = clip(w, room, a.id);
  const { s0, item } = separate(w, room, a.id, { start: c0.at + 3, end: c0.at + 11.5 }); // source 5 .. 13.5: both ends in curved segments
  for (const key of ['gain', 'pan']) {
    let worst = 0;
    for (let k = 0; k <= 100; k++) {
      const t = 5 + (8.5 * k) / 100;
      worst = Math.max(worst, Math.abs(L.valueAt(item.envelopes[key], t - s0) - L.valueAt(env[key], t)));
    }
    assert.ok(worst < 2e-3, `${key}: the same value at every second (off by ${worst})`);
  }
  // The pure rule: a part inside one curved segment.
  const p = cropPoints([[0, 0], [10, 1]], 2, 5);
  assert.deepEqual(p.map((x) => x[0]), [0, 3]);
  assert.ok(Math.abs(p[0][1] - 0.2) < 1e-9 && Math.abs(p[1][1] - 0.5) < 1e-9);
});

test('warp markers: every second of the part keeps its beat', () => {
  const wp = L.warpOf({ warp: { on: true, bpm: 120, markers: [{ s: 1, b: 2 }, { s: 3, b: 5 }, { s: 7, b: 9 }] } });
  const m = shiftMarkers(wp, 2, 4);
  const w2 = L.warpOf({ warp: { on: true, bpm: 120, markers: m } });
  for (let x = 0; x <= 4; x += 0.25) assert.ok(Math.abs(L.warpBeat(w2, x) - (L.warpBeat(wp, x + 2) - L.warpBeat(wp, 2))) < 1e-4, `second ${x}`);
});

test('the original\'s part is split off and silenced; the rest plays on as before', () => {
  const { w, room, a } = song();
  const c = clip(w, room, a.id);
  const part = stemPart(c, { start: c.at + 3, end: c.at + 6 });
  const mid = silencePart(w, c, part);
  const clips = L.clipsOf(w, room.id).filter((x) => x.lane === 1).sort((x, y) => x.at - y.at);
  assert.equal(clips.length, 3);
  assert.ok(Math.abs(clips[0].at - c.at) < 1e-9 && Math.abs(clips[2].at + clips[2].len - (c.at + c.len)) < 1e-6, 'the same span');
  assert.equal(clips[1].id, mid.id);
  assert.ok(clips[1].envelopes.gain.every((p) => p[1] === 0), 'the part is silent');
  assert.ok(!clips[0].envelopes.gain && !clips[2].envelopes.gain, 'the rest is not');
  for (const x of [clips[0], clips[2]]) for (const t of [x.at + 0.01, x.at + x.len / 2]) assert.ok(Math.abs(sourceAt(x, t) - sourceAt(c, t)) < 1e-6);
  // A part at the clip's start only splits once.
  const { w: w2, room: r2, a: a2 } = song();
  const c2 = clip(w2, r2, a2.id);
  silencePart(w2, c2, stemPart(c2, { start: 0, end: c2.at + 2 }));
  assert.equal(L.clipsOf(w2, r2.id).length, 2);
});

test('the clips a time selection covers: audio on its tracks that plays some of it', () => {
  const { w, room, a } = song();
  const c = clip(w, room, a.id);
  assert.equal(clipsInRange([c], { start: c.at + 1, end: c.at + 2, lanes: new Set([1]) }).length, 1);
  assert.equal(clipsInRange([c], { start: c.at + 1, end: c.at + 2, lanes: new Set([0]) }).length, 0, 'another track');
  assert.equal(clipsInRange([c], { start: 0, end: c.at - 0.5, lanes: new Set([1]) }).length, 0, 'before it');
  assert.equal(clipsInRange([{ ...c, midi: true }], { start: c.at, end: c.at + 2 }).length, 0, 'MIDI');
  assert.equal(clipsInRange([c], null).length, 0);
});

test('which tracks: the stems picked, or one merged track for two or three (Live 12.4)', () => {
  const all = STEMS.map(([k]) => k);
  assert.deepEqual(stemRows(STEMS, all, false).map((r) => r[0]), ['vocals', 'drums', 'bass', 'other']);
  assert.deepEqual(stemRows(STEMS, ['other', 'drums'], false).map((r) => r[0]), ['drums', 'other'], 'in track order');
  assert.deepEqual(stemRows(STEMS, ['drums', 'bass', 'other'], true), [['merged', 'Drums + Bass + Other']]);
  assert.equal(stemRows(STEMS, all, true).length, 4, 'not all four');
  assert.equal(stemRows(STEMS, ['vocals'], true).length, 1);
  assert.deepEqual([1, 2, 3, 4].map((n) => canMerge(all.slice(0, n))), [false, true, true, false]);
});
