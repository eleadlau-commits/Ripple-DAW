// The audio interface's input a track records (gaps-found 7): saved only when it isn't input 1
// mono, kept only while the track records the interface (ripple-song tracks::input_of too).
import test from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../lite.js';

test('a track names the interface input it records, input 1 mono saying nothing', () => {
  assert.deepEqual(L.inputOf(undefined), { from: null, tap: 'mixer' });
  assert.deepEqual(L.inputOf({ from: null, channel: 0 }), { from: null, tap: 'mixer' });
  assert.deepEqual(L.inputOf({ from: null, channel: 1 }), { from: null, tap: 'mixer', channel: 1 });
  assert.deepEqual(L.inputOf({ from: null, channel: 0, stereo: true }), { from: null, tap: 'mixer', channel: 0, stereo: true });
  // Another track's sound: no interface input.
  assert.deepEqual(L.inputOf({ from: 2, channel: 3, stereo: true }), { from: 2, tap: 'mixer' });
  assert.deepEqual(L.inputOf({ from: 'link', channel: 3 }), { from: 'link', tap: 'mixer' });
  // Nonsense is input 1.
  assert.deepEqual(L.inputOf({ from: null, channel: -1 }), { from: null, tap: 'mixer' });
  assert.deepEqual(L.inputOf({ from: null, channel: 1.5 }), { from: null, tap: 'mixer' });
  assert.deepEqual(L.inputOf({ from: null, channel: L.INPUT_CHANNELS }), { from: null, tap: 'mixer' });
  assert.deepEqual(L.interfaceInput(undefined), { channel: 0, stereo: false });
  assert.deepEqual(L.interfaceInput({ from: null, channel: 2, stereo: true }), { channel: 2, stereo: true });
});
