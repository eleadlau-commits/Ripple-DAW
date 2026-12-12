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

test('Rhythm: a seeded pattern on one pitch with its downbeat, density, split and accents', () => {
  const a = G.rhythm([], { from: 0, len: 4, grid: 0.25, steps: 16, density: 0.5, pattern: 3, pitch: 38, accentEvery: 4, accent: 120, v: 80 });
  assert.equal(a.notes.length, 8, 'half of 16 steps');
  assert.equal(a.notes[0].t, 0, 'the downbeat plays');
  assert.ok(a.notes.every((m) => m.p === 38));
  assert.deepEqual(a.notes.map((m) => m.v).filter((v) => v === 120).length, 2, 'every 4th hit accented');
  assert.deepEqual(G.rhythm([], { pattern: 3 }), G.rhythm([], { pattern: 3 }), 'the same seed, the same rhythm');
  assert.notDeepEqual(G.rhythm([], { pattern: 3 }).notes, G.rhythm([], { pattern: 4 }).notes);
  const split = G.rhythm([], { len: 1, grid: 0.25, steps: 4, density: 1, split: 2 });
  assert.equal(split.notes.length, 8);
  close(split.notes[1].t, 0.125);
  const shifted = G.rhythm([], { len: 1, grid: 0.25, steps: 4, density: 0.25, shift: 1 });
  assert.deepEqual(shifted.notes.map((m) => m.t), [0.25]);
  // It repeats every `steps` over a longer span.
  const two = G.rhythm([], { len: 8, grid: 0.25, steps: 16, density: 0.5, pattern: 3 });
  assert.deepEqual(two.notes.slice(8).map((m) => m.t - 4), a.notes.map((m) => m.t));
});

test('Shape: pitches follow the shape between lo and hi, in the scale, tied where they repeat', () => {
  const up = G.shape([], { from: 0, len: 2, grid: 0.25, shape: 'rise', lo: 60, hi: 67, tie: false });
  assert.equal(up.notes.length, 8);
  assert.deepEqual(up.notes.map((m) => m.p), [60, 61, 62, 63, 64, 65, 66, 67]);
  const arch = G.shape([], { len: 4, grid: 0.25, shape: 'arch', lo: 48, hi: 72, tie: false });
  const ps = arch.notes.map((m) => m.p);
  assert.ok(Math.max(...ps) >= 71 && ps[0] === 48 && ps[ps.length - 1] === 48);
  const scale = { on: true, root: 0, mode: 'major' };
  const inS = G.shape([], { len: 4, grid: 0.25, lo: 60, hi: 84, shape: 'wave', scale });
  assert.ok(inS.notes.every((m) => N.inScale(m.p, scale)));
  const flat = G.shape([], { len: 2, grid: 0.25, lo: 60, hi: 60, tie: true });
  assert.equal(flat.notes.length, 1, 'one pitch tied into one note');
  close(flat.notes[0].d, 2);
  const sparse = G.shape([], { len: 4, grid: 0.25, density: 0.5, tie: false, seed: 9 });
  assert.ok(sparse.notes.length > 2 && sparse.notes.length < 14);
});

test('Connect fills the gaps between notes with steps toward the next pitch', () => {
  const out = G.connect([n(60, 0, 1), n(64, 2, 1)], new Set(), { rate: 0.25 });
  assert.equal(out.notes.length, 6, 'four fill the beat between');
  assert.deepEqual(out.notes.slice(2).map((m) => [m.t, m.p]), [[1, 61], [1.25, 62], [1.5, 62], [1.75, 63]]);
  assert.ok(out.notes.slice(2).every((m) => m.v === 80));
  const scaled = G.connect([n(60, 0, 1), n(67, 2, 1)], new Set(), { rate: 0.5, scale: { on: true, root: 0, mode: 'major' } });
  assert.ok(scaled.notes.slice(2).every((m) => N.inScale(m.p, { root: 0, mode: 'major' })));
  assert.equal(G.connect([n(60, 0, 1), n(64, 1, 1)], new Set()).notes.length, 2, 'no gap, nothing added');
});

test('Recombine rotates, mirrors or shuffles one quality, leaving where notes are', () => {
  const src = [n(60, 0, 1, 10), n(62, 1, 2, 20), n(64, 2, 3, 30)];
  assert.deepEqual(G.recombine(src, new Set(), { what: 'pitch', mode: 'rotate', by: 1 }).map((m) => m.p), [64, 60, 62]);
  assert.deepEqual(G.recombine(src, new Set(), { what: 'velocity', mode: 'mirror' }).map((m) => m.v), [30, 20, 10]);
  assert.deepEqual(G.recombine(src, new Set(), { what: 'length', mode: 'rotate', by: -1 }).map((m) => m.d), [2, 3, 1]);
  const sh = G.recombine(src, new Set(), { what: 'pitch', mode: 'shuffle', seed: 5 });
  assert.deepEqual(sh.map((m) => m.p).sort(), [60, 62, 64]);
  assert.deepEqual(sh.map((m) => m.t), [0, 1, 2]);
});

test('Span: legato, tenuto and staccato lengths', () => {
  const src = [n(60, 0, 0.25), n(62, 1, 0.25), n(64, 2, 0.5)];
  assert.deepEqual(G.span(src, new Set(), { mode: 'legato' }).map((m) => m.d), [1, 1, 0.5]);
  assert.deepEqual(G.span(src, new Set(), { mode: 'legato', offset: -0.25 }).map((m) => m.d), [0.75, 0.75, 0.5]);
  assert.deepEqual(G.span(src, new Set(), { mode: 'tenuto', amount: 0.5 }).map((m) => m.d), [0.5, 0.5, 0.5]);
  assert.deepEqual(G.span(src, new Set(), { mode: 'staccato', amount: 0.5 }).map((m) => m.d), [0.125, 0.125, 0.25]);
});

test('Time Warp bunches notes toward one end and keeps the span', () => {
  const src = [0, 1, 2, 3].map((t) => n(60, t, 1));
  const rit = G.timeWarp(src, new Set(), { amount: 1 });
  close(rit[0].t, 0);
  close(rit[3].t + rit[3].d, 4);
  assert.ok(rit[1].t < 1 && rit[2].t < 2, 'later notes pulled earlier: ritardando');
  const acc = G.timeWarp(src, new Set(), { amount: -1 });
  assert.ok(acc[1].t > 1 && acc[2].t > 2);
  const q = G.timeWarp(src, new Set(), { amount: 1, quantize: 0.25 });
  assert.ok(q.every((m) => Math.abs(m.t * 4 - Math.round(m.t * 4)) < 1e-9));
  assert.deepEqual(G.timeWarp(src, new Set(), { amount: 0 }).map((m) => m.t), [0, 1, 2, 3]);
});

test('Velocity Shaper follows the shape across the selection', () => {
  const src = [0, 1, 2, 3, 4].map((t) => n(60, t, 1, 64));
  assert.deepEqual(G.velocityShaper(src, new Set(), { shape: 'rise', lo: 20, hi: 100 }).map((m) => m.v), [20, 40, 60, 80, 100]);
  assert.deepEqual(G.velocityShaper(src, new Set(), { shape: 'fall', lo: 20, hi: 100 }).map((m) => m.v), [100, 80, 60, 40, 20]);
  assert.deepEqual(G.velocityShaper(src, new Set(), { shape: 'rise', lo: 64, hi: 64, amount: 0.5 }).map((m) => m.v), [64, 64, 64, 64, 64]);
  assert.deepEqual(G.velocityShaper(src, new Set([0]), { lo: 1, hi: 1 }).map((m) => m.v), [1, 64, 64, 64, 64]);
});

test('Chop cuts notes into pieces by a pattern', () => {
  const out = G.chop([n(60, 0, 1), n(72, 2, 1)], new Set([0]), { parts: 4 });
  assert.equal(out.notes.length, 5);
  assert.deepEqual(out.notes.filter((m) => m.p === 60).map((m) => m.t), [0, 0.25, 0.5, 0.75]);
  assert.equal(out.ids.size, 4);
  const pat = G.chop([n(60, 0, 1, 90)], new Set(), { parts: 4, pattern: 'x-', gate: 0.5 });
  assert.deepEqual(pat.notes.map((m) => [m.t, m.d, m.v]), [[0, 0.125, 90], [0.5, 0.125, 90]]);
});

test('Glissando bends each note into the next one\'s pitch with its own bend', () => {
  const out = G.glissando([n(60, 0, 1), n(65, 1, 1), n(62, 2, 1)], new Set(), { start: 0.5 });
  const a = out[0].bend, b = out[1].bend;
  assert.deepEqual(a[0], [0, 0]);
  assert.deepEqual(a[1], [0.5, 0]);
  assert.deepEqual(a[a.length - 1], [1, 5], 'reaches the next pitch at its end');
  assert.deepEqual(b[b.length - 1], [1, -3]);
  assert.equal(out[2].bend, undefined, 'the last keeps its own');
  // It survives the song's note check.
  assert.deepEqual(L.noteOf(out[0]).bend, a);
});

test('LFO moves the velocities, pitches, lengths and chance of the notes in a wave', () => {
  const src = [0, 1, 2, 3, 4].map((t) => n(60, t, 1, 64));
  // Sine, one cycle in four beats from the first note: 0, 0.5, 1, 0.5, 0.
  assert.deepEqual(G.lfo(src, new Set(), { target: 'velocity', rate: 0.25, lo: 20, hi: 100 }).map((m) => m.v), [20, 60, 100, 60, 20]);
  assert.deepEqual(G.lfo(src, new Set(), { target: 'pitch', rate: 0.25, depth: 12 }).map((m) => m.p), [48, 60, 72, 60, 48]);
  assert.deepEqual(G.lfo(src, new Set(), { target: 'length', wave: 'sawUp', rate: 0.25, lo: 0.5, hi: 1 }).map((m) => m.d), [0.5, 0.625, 0.75, 0.875, 0.5]);
  const ch = G.lfo(src, new Set(), { target: 'chance', rate: 0.25, lo: 0.2, hi: 1 });
  assert.deepEqual(ch.map((m) => m.chance), [0.2, 0.6, undefined, 0.6, 0.2], 'a sure note keeps no chance');
  assert.deepEqual(G.lfo(src, new Set([1]), { lo: 1, hi: 1 }).map((m) => m.v), [64, 1, 64, 64, 64], 'only the selection');
  assert.deepEqual(G.lfo(src, new Set(), { target: 'velocity', amount: 0, lo: 1, hi: 1 }).map((m) => m.v), [64, 64, 64, 64, 64]);
  // In a scale (C major) a pitch lands on its notes.
  const sc = { root: 0, mode: 'major' };
  for (const m of G.lfo(src, new Set(), { target: 'pitch', rate: 0.3, depth: 7, scale: sc })) assert.ok(N.inScale(m.p, sc), String(m.p));
  // Its output survives the song's note check.
  assert.equal(L.noteOf(ch[0]).chance, 0.2);
});

test('Ornament adds grace notes, mordents, turns and trills', () => {
  const g = G.ornament([n(60, 1, 1, 100)], new Set(), { type: 'grace', gap: 0.125, interval: 1, soft: 0.5 });
  assert.deepEqual(g.notes.map((m) => [m.p, m.t, m.d, m.v]), [[60, 1, 1, 100], [59, 0.875, 0.125, 50]]);
  const mo = G.ornament([n(60, 0, 1, 100)], new Set(), { type: 'mordent', gap: 0.125, interval: 2, soft: 0.5 });
  assert.deepEqual(mo.notes.map((m) => [m.p, m.t, m.d]), [[60, 0, 0.125], [62, 0.125, 0.125], [60, 0.25, 0.75]]);
  assert.equal(mo.ids.size, 3);
  const tu = G.ornament([n(60, 0, 1)], new Set(), { type: 'turn', gap: 0.125, interval: 2 });
  assert.deepEqual(tu.notes.map((m) => m.p), [62, 60, 58, 60]);
  assert.equal(tu.notes[3].t, 0.375);
  const tr = G.ornament([n(60, 0, 1), n(72, 4, 1)], new Set([0]), { type: 'trill', gap: 0.25, interval: 1 });
  assert.deepEqual(tr.notes.map((m) => [m.p, m.t]), [[60, 0], [61, 0.25], [60, 0.5], [61, 0.75], [72, 4]]);
  assert.equal(tr.notes.slice(0, 4).reduce((a, m) => a + m.d, 0), 1, 'the trill fills the note');
  // A note too short for the turn is left as it is.
  assert.deepEqual(G.ornament([n(60, 0, 0.25)], new Set(), { type: 'turn', gap: 0.125 }).notes.map((m) => m.p), [60]);
});
