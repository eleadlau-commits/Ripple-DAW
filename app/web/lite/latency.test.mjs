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
  const w = new WebAssembly.Instance(new WebAssembly.Module(wasm), WASM_ENV).exports;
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

// Export delay compensation (the referee's finding: exports were rendered with no room for it,
// so a track with a delay played late against the rest, and a look-ahead limiter on the master
// made the whole export 64 frames late). Now an export renders as playback does and skips the
// lead: the null test is that the export with the delays is the plain one, sample for sample.
import { render, renderTo, masterPass, masterOff, linedUp } from './render.js';
import { renderStems } from './stems.js';
import { WASM_ENV } from './wasmenv.js';

function clickJob(late) {
  const n = 20000;
  const x = new Float32Array(n);
  x[1000] = 0.5;
  x[n - 10] = -0.25;
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false }, { lane: 1, gain: 1, pan: 0, mute: false, solo: false }],
    samples: [{ left: x, right: x }],
    clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: n, gain: 1, fadeIn: 0, fadeOut: 0 }],
    master: 1, start: 0, end: n,
  };
  if (late) {
    job.tracks[1].devices = [L.deviceOf({ id: 'st1', kind: 'spectralTime', on: true })];
    job.masterFx = L.masterOf({ master: { limiter: { on: true, gain: 0, ceiling: 0 } } });
  }
  return job;
}

test('an export lines up with the timeline whatever the delays (null test)', () => {
  const plain = render(wasm, clickJob(false));
  const late = render(wasm, clickJob(true));
  assert.equal(plain.left.findIndex((v) => Math.abs(v) > 0.1), 1000);
  assert.deepEqual(late.left, plain.left, 'the master, to the sample');
  assert.deepEqual(late.right, plain.right);
  assert.ok(Math.abs(late.left[19990]) > 0.1, 'nothing cut off the end');
  const a = renderStems(wasm, clickJob(false), [0, 1]).stems, b = renderStems(wasm, clickJob(true), [0, 1]).stems;
  assert.deepEqual(b[0].left, a[0].left, 'the click\'s stem too');
  assert.ok(b[1].left.every((v) => v === 0));
});

test('a stem through a group with a delay lines up too', () => {
  const job = (late) => {
    const j = clickJob(false);
    j.tracks = [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, output: 2 }, { lane: 1, gain: 1, pan: 0, mute: false, solo: false }, { lane: 2, gain: 1, pan: 0, mute: false, solo: false, group: true }];
    if (late) j.tracks[2].devices = [L.deviceOf({ id: 'st2', kind: 'spectralTime', on: true, mix: 0 })];
    return j;
  };
  const a = renderStems(wasm, job(false), [0, 2]), b = renderStems(wasm, job(true), [0, 2], { master: true });
  assert.equal(b.stems[0].left.findIndex((v) => Math.abs(v) > 0.1), 1000, 'the track in the group');
  assert.deepEqual(b.stems[0].left, a.stems[0].left);
});

test('a LUFS pass over a pre-master render lines up: the limiter looks ahead, its lead taken off', () => {
  const job = clickJob(true);
  const fx = L.masterOf({ master: { limiter: { on: true, gain: 0, ceiling: 0 } } });
  const pre = render(wasm, { ...job, masterFx: masterOff(fx) });
  const out = masterPass(wasm, pre, fx, 1);
  assert.equal(out.left.findIndex((v) => Math.abs(v) > 0.1), 1000);
  assert.deepEqual(out.left, render(wasm, clickJob(false)).left);
  const t = renderTo(wasm, job, { kind: 'lufs', lufs: -30, truePeak: -1 });
  assert.equal(t.left.findIndex((v) => Math.abs(v) > 0.01), 1000, 'a mastered export starts on time');
});

test('a block lands where its lag says', () => {
  assert.deepEqual(linedUp(0, 1, 0, 100), [0, 0, 1]);
  assert.equal(linedUp(0, 1, 5, 100), null);
  assert.deepEqual(linedUp(1, 256, 5, 100), [4, 0, 100]);
  assert.equal(linedUp(257, 256, 5, 100), null);
  assert.deepEqual(linedUp(90, 20, 0, 100), [0, 90, 10]);
});
