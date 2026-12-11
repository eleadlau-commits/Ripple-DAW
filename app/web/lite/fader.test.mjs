import { test } from 'node:test';
import assert from 'node:assert/strict';
import { faderPos, faderDb, meterPos, FADER_MAX_DB } from './fader.js';

test('the fader runs from silence at the bottom to +6 dB at the top', () => {
  assert.equal(faderPos(-70), 0);
  assert.equal(faderPos(-Infinity), 0);
  assert.equal(faderPos(FADER_MAX_DB), 1);
  assert.equal(faderPos(20), 1);
  assert.equal(faderDb(0), -70);
  assert.ok(Math.abs(faderDb(1) - FADER_MAX_DB) < 1e-9);
  const zero = faderPos(0);
  assert.ok(zero > 0.8 && zero < 0.87, `0 dB at ${zero}`);
});

test('position and decibels go back and forth, and rise together', () => {
  let last = -1;
  for (let db = -60; db <= 6; db += 1.5) {
    const p = faderPos(db);
    assert.ok(p > last);
    last = p;
    assert.ok(Math.abs(faderDb(p) - db) < 1e-6, `${db} dB`);
  }
});

test('a meter shows a peak at the height of the fader mark for its level', () => {
  assert.equal(meterPos(0), 0);
  assert.ok(Math.abs(meterPos(1) - faderPos(0)) < 1e-12);
  assert.ok(Math.abs(meterPos(0.5) - faderPos(20 * Math.log10(0.5))) < 1e-12);
});
