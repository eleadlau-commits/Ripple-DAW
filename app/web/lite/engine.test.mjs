import { test } from 'node:test';
import assert from 'node:assert/strict';

test('pads that played add up until the panel reads them', async () => {
  const { keepPads } = await import('./engine.js');
  const status = {};
  status.pads = keepPads(status, Uint32Array.from([1, 0]));
  status.pads = keepPads(status, Uint32Array.from([0, 4]));
  assert.deepEqual([...status.pads], [1, 4], 'two statuses in one frame');
  status.padsRead = true;
  status.pads = keepPads(status, Uint32Array.from([2, 0]));
  assert.deepEqual([...status.pads], [2, 0], 'read: starts afresh');
  assert.equal(status.padsAt, 3);
});

test('the envelopes placed in the engine are counted by lane (a sync skips lanes with none)', async () => {
  const { PlacedByLane } = await import('./song.js');
  const p = new PlacedByLane();
  assert.ok(p instanceof Map);
  p.set('3:0', '[]').set('3:5', '[]').set('12:1', '[]');
  p.set('3:0', '[[0,1]]'); // the same key again counts once
  assert.equal(p.size, 3);
  assert.ok(p.hasLane(3) && p.hasLane(12) && !p.hasLane(1) && !p.hasLane(31));
  assert.equal(p.delete('3:0'), true);
  assert.equal(p.delete('3:0'), false, 'gone already: nothing to count');
  assert.ok(p.hasLane(3));
  p.delete('3:5');
  assert.ok(!p.hasLane(3), 'its last one gone');
  assert.equal(p.get('12:1'), '[]');
  p.clear();
  assert.ok(!p.hasLane(12) && p.size === 0);
});
