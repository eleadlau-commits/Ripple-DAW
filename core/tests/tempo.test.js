import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

const near = (a, b, eps = 1e-6) => Math.abs(a - b) <= eps;

function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Tempo' }, 1000);
  const a = M.makeItem(w, room.id, { kind: 'memo', media: 'm1', seconds: 8, at: 4, lane: 0, text: 'Loop' });
  return { w, room, a };
}

test('a steady tempo map is the old arithmetic', () => {
  const m = L.tempoMap({ bpm: 120, beats: 4, startOffset: 1 });
  assert.ok(m.steady);
  assert.equal(L.timeAt(m, 8), 5);
  assert.equal(L.beatAt(m, 3), 4);
  assert.equal(L.beatAt(m, 0), -2, 'before bar one');
  assert.deepEqual(L.barAt(m, 9), { bar: 2, b0: 8, beats: 4, num: 4, unit: 4 });
  assert.equal(L.barLength(m, 3), 2);
});

test('beats and seconds round-trip through steps and ramps', () => {
  // 120 for a bar, a step to 90, a ramp from beat 8 to 150 at 16, then steady.
  const tempo = { bpm: 120, beats: 4, startOffset: 0.5, points: [{ b: 4, bpm: 90 }, { b: 8, bpm: 90, ramp: true }, { b: 16, bpm: 150 }] };
  const m = L.tempoMap(tempo);
  assert.ok(!m.steady);
  assert.ok(near(L.timeAt(m, 4), 2.5));
  assert.ok(near(L.timeAt(m, 8), 2.5 + 4 * 60 / 90));
  // The ramp by its closed form and by summing small steps.
  let sum = 0;
  for (let i = 0; i < 100000; i++) { const b = 8 + 8 * (i + 0.5) / 100000; sum += (8 / 100000) * 60 / (90 + 60 * (b - 8) / 8); }
  assert.ok(near(L.timeAt(m, 16) - L.timeAt(m, 8), sum, 1e-6));
  for (let b = -2; b < 30; b += 0.37) assert.ok(near(L.beatAt(m, L.timeAt(m, b)), b, 1e-9), `beat ${b}`);
  assert.ok(near(L.bpmAt(m, L.timeAt(m, 12)), 120));
  assert.equal(L.bpmAt(m, L.timeAt(m, 20)), 150);
  // The same numbers the engine works out (dsp.rs, in frames): beat 16 at 48 kHz.
  assert.ok(near(L.timeAt(m, 16) * 48000, 24000 + 96000 + 4 * 32000 + 48000 * 60 / 60 * Math.log(150 / 90) * 8, 1e-3));
});

test('time signatures change at bars', () => {
  const m = L.tempoMap(L.tempoOf({ tempo: { bpm: 120, beats: 4, sigs: [{ bar: 3, beats: 3 }, { bar: 5, beats: 7 }] } }));
  assert.deepEqual(L.barAt(m, 8), { bar: 2, b0: 8, beats: 3, num: 3, unit: 4 });
  assert.deepEqual(L.barAt(m, 13.5), { bar: 3, b0: 11, beats: 3, num: 3, unit: 4 });
  assert.deepEqual(L.barAt(m, 14), { bar: 4, b0: 14, beats: 7, num: 7, unit: 4 });
  assert.equal(L.barBeatOf(m, 5), 21);
});

test('eighth-note meters: 7/8 bars are three and a half quarters, and old songs keep theirs', () => {
  // A song saved before denominators: its beats are quarters, and nothing new is written.
  const old = L.tempoOf({ tempo: { bpm: 120, beats: 3, startOffset: 0, sigs: [{ bar: 2, beats: 5 }] } });
  assert.deepEqual(old, { bpm: 120, beats: 3, startOffset: 0, sigs: [{ bar: 2, beats: 5 }] });
  assert.equal(L.barQuarters(old), 3);
  // 7/8 from bar one, 6/8 from bar 3, 4/4 from bar 4 (unit 4 is not written).
  const t = L.tempoOf({ tempo: { bpm: 120, beats: 7, unit: 8, sigs: [{ bar: 3, beats: 6, unit: 8 }, { bar: 4, beats: 4, unit: 4 }] } });
  assert.deepEqual(t.sigs, [{ bar: 3, beats: 6, unit: 8 }, { bar: 4, beats: 4 }]);
  assert.equal(t.unit, 8);
  const m = L.tempoMap(t);
  assert.ok(!m.steady);
  assert.deepEqual(L.barAt(m, 3.6), { bar: 1, b0: 3.5, beats: 3.5, num: 7, unit: 8 });
  assert.equal(L.barBeatOf(m, 2), 7);
  assert.deepEqual(L.barAt(m, 9.9), { bar: 2, b0: 7, beats: 3, num: 6, unit: 8 });
  assert.equal(L.barBeatOf(m, 3), 10);
  assert.deepEqual(L.barTicks(m, 0), [0, 0.5, 1, 1.5, 2, 2.5, 3]);
  assert.deepEqual(L.barTicks(m, 10), [10, 11, 12, 13]);
  assert.equal(L.barLength(m, 0), 1.75, '3.5 quarters at 120');
  // Steady 7/8 alone is a steady map (the engine's grid carries the unit).
  assert.ok(L.tempoMap(L.tempoOf({ tempo: { bpm: 120, beats: 7, unit: 8 } })).steady);
  // Text both ways; units round to 1, 2, 4, 8 or 16.
  assert.equal(L.meterText(t), '7/8');
  assert.equal(L.meterText(old), '3/4');
  assert.deepEqual(L.parseMeter('7/8'), { beats: 7, unit: 8 });
  assert.deepEqual(L.parseMeter(' 5 '), { beats: 5, unit: 4 });
  assert.equal(L.parseMeter('7/6'), null);
  assert.equal(L.parseMeter('0/4'), null);
  assert.equal(L.meterUnit(6), 8);
  assert.equal(L.meterUnit(undefined), 4);
});

test('setTimeSig writes a unit, keeps the bars of what follows the tempo, and undoes to old songs', () => {
  const { w, room } = song();
  L.setTempo(w, room.id, { bpm: 120 });
  const mc = L.addMidiClip(w, room.id, { lane: 1, at: 4, len: 1, notes: [{ p: 60, t: 0, d: 1, v: 100 }] });
  L.setTimeSig(w, room.id, 2, 7, 8);
  assert.deepEqual(L.tempoOf(room).sigs, [{ bar: 2, beats: 7, unit: 8 }]);
  // A time signature doesn't move the beats: the clip on beat 8 stays at 4 s.
  assert.equal(L.midiClipsOf(w, room.id).find((c) => c.id === mc.id).at, 4);
  const m = L.tempoMapOf(room);
  assert.equal(L.barBeatOf(m, 2), 7.5, 'bar 3 starts after 4 + 3.5 quarters');
  L.setTimeSig(w, room.id, 1, 5, 16);
  assert.equal(L.tempoOf(room).unit, 16);
  assert.equal(L.barBeatOf(L.tempoMapOf(room), 1), 1.25);
  L.setTimeSig(w, room.id, 1, 4);
  assert.equal(L.tempoOf(room).unit, undefined, 'back to quarters: no unit saved');
  L.removeTimeSig(w, room.id, 2);
  assert.equal(L.tempoOf(room).sigs, undefined);
  // A scene's meter carries its unit; an old scene's beats stay quarters.
  const sc = L.sessionOf(room).scenes[0];
  L.setSceneTempo(w, room.id, sc.id, { beats: 7, unit: 8 });
  assert.deepEqual([L.sessionOf(room).scenes[0].beats, L.sessionOf(room).scenes[0].unit], [7, 8]);
  L.setSceneTempo(w, room.id, sc.id, { beats: null });
  assert.equal(L.sessionOf(room).scenes[0].unit, undefined);
});

test('tempo points: add, move, ramp, remove, and everything keeps its bars', () => {
  const { w, room, a } = song();
  L.setTempo(w, room.id, { bpm: 120 });
  L.setWarp(w, a.id, { on: true, bpm: 120 });
  const mc = L.addMidiClip(w, room.id, { lane: 1, at: 8, len: 2, notes: [{ p: 60, t: 0, d: 1, v: 100 }, { p: 62, t: 2, d: 1, v: 100 }] });
  L.setLoop(w, room.id, { start: 8, end: 10, on: true });
  // From beat 8 (4 s) on, 60 bpm: beat 16 (8 s at 120) is now at 4 + 8 = 12 s.
  L.addTempoPoint(w, room.id, 8, 60);
  assert.deepEqual(L.tempoOf(room).points, [{ b: 8, bpm: 60 }]);
  const clip = () => L.midiClipsOf(w, room.id).find((c) => c.id === mc.id);
  assert.equal(clip().at, 12);
  assert.equal(clip().len, 4);
  assert.equal(a.at, 4, 'the warped clip starts on beat 8: still at 4 s');
  assert.deepEqual(L.loopOf(room), { start: 12, end: 16, on: true });
  // MIDI notes in beats follow the map.
  const v = L.midiView(clip(), L.tempoOf(room));
  assert.deepEqual(v.notes.map((n) => [n.t, n.d]), [[0, 1], [2, 1]]);
  // A ramp from 120 to 60 over the first two bars.
  L.setTempoRamp(w, room.id, 0, true);
  const m = L.tempoMapOf(room);
  assert.ok(L.timeAt(m, 8) > 4 && L.timeAt(m, 8) < 8);
  assert.ok(near(clip().at, L.timeAt(m, 16), 1e-3), 'the clip is still on beat 16');
  // Moving the point keeps it between its neighbours; removing it brings the bars back.
  L.moveTempoPoint(w, room.id, 1, { b: 4, bpm: 90 });
  assert.deepEqual(L.tempoOf(room).points, [{ b: 4, bpm: 90 }]);
  L.removeTempoPoint(w, room.id, 1);
  L.setTempoRamp(w, room.id, 0, false);
  assert.equal(L.tempoOf(room).points, undefined);
  assert.ok(near(clip().at, 8, 1e-3));
  assert.ok(near(a.at, 4, 1e-3));
});

test('MIDI notes in a clip that crosses a tempo change', () => {
  const { w, room } = song();
  L.setTempo(w, room.id, { bpm: 120 });
  L.addTempoPoint(w, room.id, 4, 60);
  const c = L.addMidiClip(w, room.id, { lane: 1, at: 0, len: 6, notes: [0, 2, 4, 5].map((t) => ({ p: 60, t, d: 1, v: 90 })) });
  const v = L.midiView(c, L.tempoOf(room));
  // Beats 0 and 2 at 120 (0 s, 1 s), then beats 4 and 5 at 60 (2 s, 3 s), each a beat long.
  assert.deepEqual(v.notes.map((n) => [n.t, n.d]), [[0, 0.5], [1, 0.5], [2, 1], [3, 1]]);
  // Splitting keeps the right part's notes on their beats.
  const right = L.splitClip(w, c.id, 2.5);
  assert.equal(right.offset, 4.5);
  assert.equal(L.addMidiClip(w, room.id, { lane: 2, at: 2 }).len, 4, 'a new clip is a bar of the tempo there');
});

test('warp markers pin a recording\'s seconds to beats; the clip map follows', () => {
  const { w, room, a } = song();
  L.setTempo(w, room.id, { bpm: 120 });
  L.setWarp(w, a.id, { on: true, bpm: 120, mode: 'beats' });
  let c = L.clipOf(a, room);
  assert.equal(c.len, 8);
  assert.equal(L.warpMode(c.warp), 'beats');
  const i = L.addWarpMarker(w, a.id, 2);
  const j = L.addWarpMarker(w, a.id, 4);
  assert.deepEqual([i, j], [1, 2], 'the first brings one on the recording\'s start');
  assert.deepEqual(L.warpOf(a).markers, [{ s: 0, b: 0 }, { s: 2, b: 4 }, { s: 4, b: 8 }]);
  assert.equal(L.clipOf(a, room).len, 8, 'adding markers moves nothing');
  // Drag the third marker from beat 8 to beat 10: seconds 2..4 now last 3 s; the rest follows.
  L.moveWarpMarker(w, a.id, 2, 10);
  c = L.clipOf(a, room);
  assert.equal(c.len, 9);
  assert.equal(L.clipSource(c, 2), 2);
  assert.equal(L.clipSource(c, 3.5), 3);
  assert.equal(L.clipSource(c, 5), 4);
  assert.equal(L.clipOffset(c, 6), 7);
  // It can't pass its neighbour.
  L.moveWarpMarker(w, a.id, 2, 1);
  assert.ok(L.warpOf(a).markers[2].b > 4);
  // Dragging the middle one stretches between the start and the third; the clip stays put.
  L.moveWarpMarker(w, a.id, 2, 10);
  L.moveWarpMarker(w, a.id, 1, 6);
  c = L.clipOf(a, room);
  assert.equal(c.at, 4);
  assert.equal(c.len, 9, 'nothing past the third marker moved');
  assert.equal(L.clipSource(c, 3), 2, 'the second marker now plays at 3 s into the clip');
  // A trimmed start keeps its beat: the recording under it follows the markers.
  L.resizeClip(w, a.id, 'start', c.at + 1.5); // 1.5 s in: the recording's 1 s
  assert.equal(a.trim.start, 1);
  const atBefore = L.clipOf(a, room).at;
  L.moveWarpMarker(w, a.id, 1, 4);
  c = L.clipOf(a, room);
  assert.equal(c.at, atBefore, 'the clip start stays');
  assert.equal(a.trim.start, 1.5, 'its beat (3) now holds the recording\'s 1.5 s');
  L.moveWarpMarker(w, a.id, 1, 6);
  L.resizeClip(w, a.id, 'start', c.at - 1.5);
  // Trims and splits stay in the recording's own seconds.
  c = L.clipOf(a, room);
  assert.equal(a.trim.start, 0);
  const right = L.splitClip(w, a.id, c.at + 3, 9);
  assert.deepEqual(right.trim, { start: 2, end: 8 });
  assert.equal(L.clipOf(right, room).at, c.at + 3);
  L.removeWarpMarker(w, a.id, 1);
  assert.deepEqual(L.warpOf(a).markers, [{ s: 0, b: 0 }, { s: 4, b: 10 }]);
  L.removeWarpMarker(w, a.id, 0);
  L.removeWarpMarker(w, a.id, 0);
  assert.equal(L.warpOf(a).markers, undefined);
});

test('a warped clip on a tempo change renders to the map', () => {
  const { w, room, a } = song();
  L.setTempo(w, room.id, { bpm: 120 });
  L.setWarp(w, a.id, { on: true, bpm: 120 });
  // The clip (8 s at 120 = 16 beats from beat 8) meets 60 bpm at beat 16: its second half
  // takes twice as long.
  L.addTempoPoint(w, room.id, 16, 60);
  const c = L.clipOf(a, room);
  assert.equal(c.at, 4);
  assert.equal(c.len, 12);
  assert.deepEqual(c.map, [[0, 0], [4, 4], [12, 8]]);
  // A ramp is followed in eighths of a beat.
  L.setTempoRamp(w, room.id, 0, true);
  const r = L.clipOf(a, room);
  assert.ok(r.map.length > 60);
  for (let k = 1; k < r.map.length; k++) assert.ok(r.map[k][0] > r.map[k - 1][0] && r.map[k][1] > r.map[k - 1][1]);
});

test('a room\'s tempo map is kept until its tempo changes', () => {
  const { w, room } = song();
  const a = L.tempoMapOf(room);
  assert.equal(L.tempoMapOf(room), a, 'the same map while the tempo stands');
  L.addTempoPoint(w, room.id, 8, 90);
  const b = L.tempoMapOf(room);
  assert.ok(b !== a);
  assert.equal(b.segs.length, 2);
  L.removeTempoPoint(w, room.id, 1);
  assert.equal(L.tempoMapOf(room).segs.length, 1);
});

test('automation and clip maps with thousands of points read as a plain scan does', () => {
  const scanValue = (points, t) => {
    if (t <= points[0][0]) return points[0][1];
    const last = points[points.length - 1];
    if (t >= last[0]) return last[1];
    let i = 1;
    while (points[i][0] <= t) i++;
    const [ta, va] = points[i - 1], [tb, vb] = points[i];
    return va + ((vb - va) * (t - ta)) / (tb - ta);
  };
  const pts = Array.from({ length: 3000 }, (_, i) => [i * 0.25 + (i % 4 === 0 ? 0 : 0.01), Math.sin(i)]);
  pts.splice(10, 0, [pts[9][0], 5]); // two points at one time (a jump)
  for (const t of [-1, 0, 0.1, 0.25, 2.26, pts[9][0], 100.13, 749.9, 760]) assert.equal(L.valueAt(pts, t), scanValue(pts, t), `at ${t}`);
  const map = Array.from({ length: 3000 }, (_, i) => [i * 0.1, i * 0.12]);
  const c = { map };
  for (const s of [-1, 0, 0.05, 12.34, 299.9, 400]) {
    assert.ok(near(L.clipOffset(c, L.clipSource(c, s)), s, 1e-9), `round trip at ${s}`);
  }
  assert.ok(near(L.clipSource(c, 12.34), 12.34 * 1.2, 1e-9));
});
