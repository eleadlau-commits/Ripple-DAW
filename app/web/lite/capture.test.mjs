import test from 'node:test';
import assert from 'node:assert/strict';
import { detectTempo, barsOf, passesOf, quantizeBeats, capturedSpan, onsetsOf } from './capture.js';

// A phrase played freely: n notes every `div` beats at `bpm`, a few ms off.
const phrase = (bpm, n, div, seed = 1) => Array.from({ length: n }, (_, i) => i * (60 / bpm) * div + (((i * 7919 + seed) % 11) - 5) * 0.0015);

test('the tempo of a phrase played while stopped', () => {
  for (const [bpm, n, div] of [[100, 16, 0.5], [128, 32, 0.5], [90, 8, 1], [140, 16, 0.25], [110, 12, 0.5]]) {
    const got = detectTempo(phrase(bpm, n, div));
    assert.ok(Math.abs(got.bpm - bpm) < 1, `${bpm}: ${got.bpm}`);
  }
  assert.equal(detectTempo(phrase(100, 16, 0.5)).bars, 2);
  // A tune of mixed lengths, and a chord per beat (each chord one onset).
  const b = 60 / 95;
  assert.ok(Math.abs(detectTempo([0, 1, 1.5, 2, 3, 3.5, 4, 5, 6, 6.5, 7].map((x) => x * b)).bpm - 95) < 1);
  const chords = phrase(120, 8, 1).flatMap((t) => [t, t + 0.01, t + 0.02]);
  assert.equal(onsetsOf(chords).length, 8);
  assert.ok(Math.abs(detectTempo(chords).bpm - 120) < 1);
  assert.equal(detectTempo([0, 0.5]), null);
});

test('bars are a power of two', () => {
  assert.equal(barsOf(2, 120), 1);
  assert.equal(barsOf(2.6, 120), 2);
  assert.equal(barsOf(7, 120), 4);
});

test('loop passes: each wrap begins a pass, a held note ends at the loop end', () => {
  const ev = [
    { p: 60, v: 100, t: 1 }, { p: 60, v: 0, t: 1.5 },
    { p: 62, v: 100, t: 3.8 }, // held over the wrap
    { p: 64, v: 100, t: 2.1 }, { p: 62, v: 0, t: 2.2 }, { p: 64, v: 0, t: 2.5 },
  ];
  const passes = passesOf(ev, 4, 2.6);
  assert.equal(passes.length, 2);
  assert.deepEqual(passes[0].map((n) => [n.p, n.t, +n.d.toFixed(3)]), [[60, 1, 0.5], [62, 3.8, 0.2]]);
  assert.deepEqual(passes[1].map((n) => [n.p, n.t, +n.d.toFixed(3)]), [[64, 2.1, 0.4]]);
  assert.equal(passesOf([{ p: 60, v: 100, t: 1 }], 4, 2).length, 1);
  // With steady times the wraps are counted, even when the playhead seems to move on.
  const steady = [{ p: 60, v: 100, t: 0.5, w: 10 }, { p: 60, v: 0, t: 0.7, w: 10.2 }, { p: 67, v: 100, t: 1, w: 12.5 }, { p: 67, v: 0, t: 1.2, w: 12.7 }];
  const p2 = passesOf(steady, 2, 1.3, 2);
  assert.deepEqual(p2.map((x) => x.map((n) => n.p)), [[60], [67]]);
  assert.equal(passesOf(steady.map((e, i) => (i > 1 ? { ...e, w: e.w + 4 } : e)), 2, 1.3, 2).length, 4, 'two silent passes between');
});

test('record quantisation lands on the song grid; a captured clip covers whole bars', () => {
  assert.deepEqual(quantizeBeats([{ t: 0.1 }, { t: 0.9 }], 0.5, 0.25).map((n) => n.t), [0.25, 0.75]);
  assert.deepEqual(quantizeBeats([{ t: 0.1 }], 0), [{ t: 0.1 }]);
  const bar = (b) => [Math.floor(b / 4) * 4, 4];
  assert.deepEqual(capturedSpan([{ t: 5, d: 1 }, { t: 9, d: 0.5 }], bar), { from: 4, to: 12 });
  assert.deepEqual(capturedSpan([{ t: 4, d: 1 }], bar), { from: 4, to: 8 });
});
