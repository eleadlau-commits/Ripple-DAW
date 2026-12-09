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
