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
