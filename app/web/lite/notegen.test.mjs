import test from 'node:test';
import assert from 'node:assert/strict';
import * as G from './notegen.js';
import * as N from './notes.js';
import * as L from '../../../core/lite.js';

const n = (p, t, d = 1, v = 100) => ({ p, t, d, v });
const close = (a, b) => assert.ok(Math.abs(a - b) < 1e-9, `${a} ≈ ${b}`);

test('a Euclidean pattern spreads its hits evenly and rotates', () => {
  const x = (pat) => pat.map((b) => (b ? 'x' : '.')).join('');
  assert.equal(x(G.euclidPattern(8, 3)), 'x..x..x.');
  assert.equal(x(G.euclidPattern(8, 3, 1)), '.x..x..x');
  assert.equal(G.euclidPattern(16, 5).filter(Boolean).length, 5);
  assert.equal(G.euclidPattern(4, 9).filter(Boolean).length, 4, 'no more hits than steps');
  const out = G.euclid([n(60, 0)], { from: 4, len: 2, grid: 0.25, steps: 8, pulses: 3, pitch: 38 });
  assert.equal(out.notes.length, 4);
  assert.deepEqual([...out.ids], [1, 2, 3]);
  assert.deepEqual(out.notes.slice(1).map((m) => m.t), [4, 4.75, 5.5]);
  assert.ok(out.notes.slice(1).every((m) => m.p === 38 && m.d === 0.25));
});

test('Seed gives the same notes for the same seed, in the scale and the span', () => {
  const scale = { on: true, root: 2, mode: 'minor' };
  const a = G.seed([], { from: 0, len: 4, count: 12, lo: 50, hi: 70, scale, seed: 7 });
  const b = G.seed([], { from: 0, len: 4, count: 12, lo: 50, hi: 70, scale, seed: 7 });
  const c = G.seed([], { from: 0, len: 4, count: 12, lo: 50, hi: 70, scale, seed: 8 });
  assert.deepEqual(a, b);
  assert.notDeepEqual(a.notes, c.notes);
  assert.equal(a.notes.length, 12);
  for (const m of a.notes) {
    assert.ok(N.inScale(m.p, scale) && m.p >= 50 && m.p <= 70);
    assert.ok(m.t >= 0 && m.t + m.d <= 4 + 1e-9);
    assert.ok(m.v >= 1 && m.v <= 127);
  }
});

test('Stacks builds chords on scale degrees', () => {
  const out = G.stacks([], { degrees: [1, 5, 6, 4], each: 2, voices: 3, base: 48, scale: { root: 0, mode: 'major' } });
  const at = (t) => out.notes.filter((m) => m.t === t).map((m) => m.p);
  assert.deepEqual(at(0), [48, 52, 55], 'C major');
  assert.deepEqual(at(2), [55, 59, 62], 'G major');
  assert.deepEqual(at(4), [57, 60, 64], 'A minor');
  assert.deepEqual(at(6), [53, 57, 60], 'F major');
  assert.equal(out.ids.size, 12);
  const minor = G.stacks([], { degrees: [1], voices: 4, base: 57, scale: { root: 9, mode: 'minor' } });
  assert.deepEqual(minor.notes.map((m) => m.p), [57, 60, 64, 67], 'A minor seventh');
});

test('Strum staggers a chord up or down and keeps its end', () => {
  const chord = [n(64, 1, 1), n(60, 1, 1), n(67, 1, 1), n(72, 3, 1)];
  const up = G.strum(chord, new Set(), 0.125);
  close(up[1].t, 1); close(up[0].t, 1.125); close(up[2].t, 1.25);
  for (const i of [0, 1, 2]) close(up[i].t + up[i].d, 2);
  assert.equal(up[3], chord[3], 'a single note stays');
  const down = G.strum(chord, new Set(), -0.125);
  close(down[2].t, 1); close(down[1].t, 1.25);
});

test('Flam puts a softer grace note before each note', () => {
  const out = G.flam([n(60, 1, 1, 100), n(62, 0, 1)], new Set([0]), { gap: 0.0625, soft: 0.5 });
  assert.equal(out.notes.length, 3);
  const g = out.notes[2];
  assert.equal(g.p, 60); close(g.t, 0.9375); assert.equal(g.v, 50);
  assert.ok(out.ids.has(0) && out.ids.has(2) && !out.ids.has(1));
  assert.equal(G.flam([n(60, 0)], new Set(), {}).notes.length, 1, 'no room before the clip starts');
});

test('Arpeggiate turns chords into runs over their length', () => {
  const chord = [n(60, 0, 1), n(64, 0, 1), n(67, 0, 1), n(48, 2, 1)];
  const up = G.arpeggiate(chord, new Set(), { grid: 0.25 });
  const run = up.notes.filter((m) => m.p !== 48);
  assert.deepEqual(run.map((m) => m.p), [60, 64, 67, 60]);
  assert.deepEqual(run.map((m) => m.t), [0, 0.25, 0.5, 0.75]);
  assert.ok(up.notes.some((m) => m.p === 48), 'single notes stay');
  const ud = G.arpeggiate(chord, new Set([0, 1, 2]), { grid: 0.125, style: 'updown' });
  assert.deepEqual(ud.notes.filter((m) => m.p !== 48).map((m) => m.p), [60, 64, 67, 64, 60, 64, 67, 64]);
  const cv = G.arpeggiate(chord.slice(0, 3), new Set(), { grid: 1 / 3, style: 'converge' });
  assert.deepEqual(cv.notes.map((m) => m.p), [60, 67, 64]);
});

test('chance and velocity range: set, read, kept by the song, sent to the engine', () => {
  let notes = [n(60, 0), n(62, 1), n(64, 2)];
  notes = N.setChance(notes, new Set([0, 1]), 40);
  notes = N.setVelRange(notes, new Set([1]), -30);
  assert.deepEqual(N.chanceOf(notes, new Set()), { lo: 40, hi: 100 });
  assert.deepEqual(N.velRangeOf(notes, new Set([1])), { lo: -30, hi: -30 });
  assert.equal(N.setChance(notes, new Set(), 100)[0].chance, undefined, '100% takes it off');
  assert.equal(N.setVelRange(notes, new Set(), 0)[1].velRange, undefined);
  // The song keeps them, and only when they say something.
  assert.deepEqual(L.noteOf(notes[1]), { p: 62, t: 1, d: 1, v: 100, chance: 0.4, velRange: -30 });
  assert.deepEqual(Object.keys(L.noteOf(notes[2])), ['p', 't', 'd', 'v']);
  assert.deepEqual(L.noteOf({ ...notes[2], chance: 1.5, velRange: 900 }), { p: 64, t: 2, d: 1, v: 100, velRange: 127 });
  // Packed above the pitch: pitch + 128 * (lost + 101 * zigzag(range)), as ripple_engine::odds.
  assert.equal(L.notePitchCode(notes[2]), 64);
  assert.equal(L.notePitchCode(notes[1]), 62 + 128 * (60 + 101 * 59));
  assert.equal(L.notePitchCode({ p: 1, velRange: 127, chance: 0 }), 1 + 128 * (100 + 101 * 254));
  assert.deepEqual(L.noteFrames({ ...notes[0], t: 0.5, d: 0.25 }, 48000), [24000, 12000, 60 + 128 * 60, 100 / 127]);
  // The clip's view (what is sent to the engine) carries them.
  const view = L.midiView({ at: 0, len: 8, offset: 0, notes, cc: {} }, { bpm: 120, beats: 4 });
  assert.equal(view.notes[1].chance, 0.4);
  assert.equal(view.notes[1].velRange, -30);
});

test('a note keeps its own expression and sends it as per-note steps', () => {
  const n = L.noteOf({ p: 60, t: 1, d: 2, v: 90, bend: [[1, 2], [0, 0]], slide: [[0.5, 3]], pressure: [], junk: 1 });
  assert.deepEqual(n.bend, [[0, 0], [1, 2]], 'in time order');
  assert.deepEqual(n.slide, [[0.5, 1]], 'in range');
  assert.equal(n.pressure, undefined, 'only when it has points');
  assert.equal(n.junk, undefined);
  assert.deepEqual(L.noteExpr({ bend: [[0, 99]] }), { bend: [[0, 48]] });
  const steps = L.noteExprSteps([n], 0, 8, 0.5);
  assert.ok(steps.every((x) => x[2] === 60), 'numbered by the pitch');
  assert.deepEqual(steps[0], [0.5, 3, 60, 0], 'from the note start, in seconds');
  assert.ok(steps.some((x) => x[1] === 3 && x[3] === 2 && Math.abs(x[0] - 1) < 1e-9), 'the bend reaches +2 at beat 2');
  assert.ok(steps.some((x) => x[1] === 4 && x[3] === 1), 'the slide');
  // Cut by the span and by the clip's offset.
  assert.ok(L.noteExprSteps([n], 1.6, 8, 1).every((x) => x[0] >= 0));
  assert.equal(L.noteExprSteps([n], 0, 1, 1).length, 0, 'the note starts after the span');
  // In the clip's controls the engine gets, with the controller lanes.
  const view = L.midiView({ at: 0, len: 8, offset: 0, notes: [n], cc: {} }, { bpm: 120, beats: 4 });
  assert.ok(view.controls.some((x) => x[1] === 3 && x[2] === 60));
  const slot = L.slotTiming({ kind: 'midi', loop: 4, notes: [n], cc: {} }, { bpm: 120, beats: 4 });
  assert.ok(slot.controls.some((x) => x[1] === 4 && x[2] === 60));
});
