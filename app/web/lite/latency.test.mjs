// node --test app/web/lite/latency.test.mjs (build the wasm first: scripts/build-web.sh)
// Delay compensation in the browser's engine (M19): the page's engine keeps room for 4096
// frames (engine-worklet.js), so a track with Spectral Time (2048 frames late) no longer plays
// 42.7 ms behind the others: they wait for it.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { applyDevices } from './mixwasm.js';
import * as L from '../../../core/lite.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));

// Where a click on track 0 comes out (frames) when track 1 has Spectral Time, in an engine
// made with `room` frames for delay compensation.
function clickAt(room) {
  const w = new WebAssembly.Instance(new WebAssembly.Module(wasm), {}).exports;
  w.rl_init(128, 2, 2, room);
  const n = 48000;
  const id = w.rl_sample_new(n);
  const x = new Float32Array(n);
  x[1000] = 1;
  new Float32Array(w.memory.buffer, w.rl_sample_ptr(id, 0), n).set(x);
  new Float32Array(w.memory.buffer, w.rl_sample_ptr(id, 1), n).set(x);
  w.rl_sample_commit(id);
  w.rl_clip_add(0, 1, id, 0, 0, n, 1, 0, 0);
  const dev = L.deviceOf({ id: 'st1', kind: 'spectralTime', on: true });
  applyDevices(w, 1, L.devicesMessage([dev], new L.DeviceSlots()));
  w.rl_play();
  for (let b = 0; b < 400; b++) {
    w.rl_process(128);
    const out = new Float32Array(w.memory.buffer, w.rl_out_ptr(0), 128);
    const i = out.findIndex((v) => Math.abs(v) > 0.1);
    if (i >= 0) return b * 128 + i;
  }
  return -1;
}

test('the browser engine waits for a track with a spectral device', () => {
  assert.equal(clickAt(0), 1000, 'no room: the plain track plays at once (the spectral one 42.7 ms late)');
  assert.equal(clickAt(4096), 1000 + 2048, 'with room: it waits the 2048 frames the spectral track is late');
});
