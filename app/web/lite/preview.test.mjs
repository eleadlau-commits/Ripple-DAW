// The browser's preview: loops synced to the song's tempo. node --test app/web/lite/preview.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { syncRate, toNextBeat } from './preview.js';

test('a loop plays at the song\'s tempo, half or double time folded in', () => {
  assert.equal(syncRate(120, 120), 1);
  assert.equal(syncRate(100, 120), 1.2);
  assert.equal(syncRate(60, 120), 1, 'half time is the same groove');
  assert.equal(syncRate(170, 85), 1);
  assert.ok(Math.abs(syncRate(128, 120) - 120 / 128) < 1e-9);
  assert.equal(syncRate(null, 120), 1, 'no tempo found: as it is');
});

test('a synced preview starts on the next beat', () => {
  assert.equal(toNextBeat(0, 120), 0);
  assert.ok(Math.abs(toNextBeat(0.1, 120) - 0.4) < 1e-9);
  assert.ok(Math.abs(toNextBeat(0.6, 120, 0.5) - 0.4) < 1e-9);
});
