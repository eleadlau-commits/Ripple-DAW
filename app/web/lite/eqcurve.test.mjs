import test from 'node:test';
import assert from 'node:assert/strict';
import { eqDb, freqAt, xOfFreq } from './eqcurve.js';
import { eqOf } from '../../../core/lite.js';

const near = (a, b, tol) => assert.ok(Math.abs(a - b) <= tol, `${a} vs ${b}`);

test('the curve matches each band where it should', () => {
  assert.equal(eqDb(eqOf({ mid: 6 }), 1000), 0, 'off is flat');
  const eq = eqOf({ on: true, mid: 6, midFreq: 1000, midQ: 1, low: -9, lowFreq: 100, high: 4, highFreq: 8000 });
  near(eqDb(eqOf({ on: true, mid: 6, midQ: 1 }), 1000), 6, 0.05);
  near(eqDb(eqOf({ on: true, low: -9, lowFreq: 100 }), 20), -9, 0.3);
  near(eqDb(eqOf({ on: true, high: 4, highFreq: 5000 }), 20000), 4, 0.3);
  near(eqDb(eqOf({ on: true, cut: 100 }), 100), -3.01, 0.05);
  assert.ok(eqDb(eq, 1000) > 5);
});

test('the frequency axis is logarithmic from 20 Hz to 20 kHz', () => {
  near(freqAt(0), 20, 1e-9);
  near(freqAt(1), 20000, 1e-6);
  near(freqAt(0.5), 632.46, 0.01);
  near(xOfFreq(2000), 2 / 3, 1e-9);
});

test('the auto filter, LFO and multiband drawings follow the engine', async () => {
  const { filterDb, lfoAt, bandsAt } = await import('./eqcurve.js');
  // Resonance 0.3 is about Butterworth: -3 dB at the cutoff, 12 dB an octave beyond.
  near(filterDb('lowpass', 1000, 0.3, 1000), -3.0, 0.1);
  near(filterDb('highpass', 1000, 0.3, 1000), -3.0, 0.1);
  near(filterDb('bandpass', 1000, 0.3, 1000), 0, 1e-9);
  assert.ok(filterDb('notch', 1000, 0.3, 1000) < -100);
  assert.ok(filterDb('lowpass', 1000, 0.3, 4000) < -22);
  near(lfoAt('sine', 0.25), 1, 1e-12);
  near(lfoAt('sawUp', 0), -1, 1e-12);
  near(lfoAt('triangle', 0.5), 1, 1e-12);
  // Each band is -6 dB at its crossover, and the three together are flat in level.
  near(bandsAt(200, 2500, 200)[0], 0.5, 1e-9);
  for (const f of [20, 200, 1000, 2500, 15000]) {
    const [l, m, h] = bandsAt(200, 2500, f);
    near(l + m + h, 1, 1e-9);
  }
});
