// Following MIDI clock. node --test app/web/lite/midiclock.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { clockBpm, clockMessage, createClockIn } from './midiclock.js';

test('the tempo comes from the ticks', () => {
  const at = (bpm, n) => Array.from({ length: n }, (_, i) => (i * 60) / bpm / 24);
  assert.ok(Math.abs(clockBpm(at(128, 25)) - 128) < 1e-9);
  assert.equal(clockBpm(at(128, 5)), null, 'too few');
});

test('start, stop and the song position pointer', () => {
  assert.deepEqual(clockMessage([0xf2, 33, 0]), { kind: 'position', beat: 8.25 });
  assert.deepEqual(clockMessage([0xf2, 0, 2]), { kind: 'position', beat: 64 });
  assert.equal(clockMessage([0x90, 60, 1]), null);
  const seen = [];
  const c = createClockIn({ tempo: (b) => seen.push(['tempo', b]), start: () => seen.push(['start']), stop: () => seen.push(['stop']), position: (b) => seen.push(['pos', b]) });
  assert.equal(c.feed([0x90, 60, 100], 0), false);
  c.feed([0xf2, 16, 0], 0);
  c.feed([0xfa], 0);
  for (let i = 0; i < 48; i++) c.feed([0xf8], (i * 0.5) / 24);
  c.feed([0xfc], 2);
  assert.deepEqual(seen, [['pos', 4], ['start'], ['tempo', 120], ['stop']], 'the tempo told once, steady');
});
