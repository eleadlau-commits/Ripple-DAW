// node --test core/tests/tempo-ramps.test.js
// Linear tempo ramps are exact on the page too (the same reference as the engine's
// tests/tempo_ramps.rs): a 4-minute song of ramps puts bar 100 where the arithmetic says, to
// well within a sample, and the page and the engine agree.
import { test, assert } from './testing.js';
import * as L from '../lite.js';

const room = {
  tempo: {
    bpm: 90, beats: 4, startOffset: 0, ramp: true,
    points: [{ b: 64, bpm: 140 }, { b: 128, bpm: 140, ramp: true }, { b: 256, bpm: 100 }, { b: 320, bpm: 100, ramp: true }, { b: 448, bpm: 128 }],
    sigs: [{ bar: 33, beats: 3 }, { bar: 41, beats: 4 }],
  },
};

// Seconds to beat b (in the last ramp), worked out by hand: a ramp of k bpm a beat puts beat x
// (60/k)·ln(1 + kx/bpm) seconds after its start.
function analytic(b) {
  const ramp = (b0, b1, len, x) => { const k = (b1 - b0) / len; return (60 / k) * Math.log(1 + (k * x) / b0); };
  return ramp(90, 140, 64, 64) + (60 * 64) / 140 + ramp(140, 100, 128, 128) + (60 * 64) / 100 + ramp(100, 128, 128, b - 320);
}

test('bar 100 of a 4-minute song of ramps falls where the arithmetic puts it', () => {
  const map = L.tempoMapOf(room);
  const b = L.barBeatOf(map, 99);
  assert.equal(b, 32 * 4 + 8 * 3 + 59 * 4);
  const want = analytic(b) * 48000, got = L.timeAt(map, b) * 48000;
  assert.ok(Math.abs(got - want) < 1e-6, `bar 100 at frame ${got}, the arithmetic says ${want}`);
  assert.ok(Math.abs(L.beatAt(map, got / 48000) - b) < 1e-9, 'and back');
  assert.ok(want / 48000 > 200 && L.timeAt(map, 472) > 240, 'four minutes long');
  for (let x = 320; x <= 448; x++) assert.ok(Math.abs(L.timeAt(map, x) - analytic(x)) < 1e-10, `beat ${x}`);
});

test('a gentle ramp is as exact as a steep one', () => {
  const k = 0.0001 / 1000;
  assert.ok(Math.abs(L.rampSeconds(120, k, 1000) - (60 / k) * Math.log1p((k * 1000) / 120)) < 1e-9);
  assert.ok(Math.abs(L.rampBeats(120, k, L.rampSeconds(120, k, 1000)) - 1000) < 1e-9);
});
