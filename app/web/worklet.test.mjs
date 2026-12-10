// Runs the AudioWorklet processor under Node with a stand-in for the browser's worklet globals,
// to check the page-to-engine messages and the output copy. node app/web/worklet.test.mjs
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';

let Processor;
globalThis.AudioWorkletProcessor = class { constructor() { this.port = { posted: [], postMessage(m) { this.posted.push(m); } }; } };
globalThis.registerProcessor = (_name, cls) => { Processor = cls; };
await import('./engine-worklet.js');

const wasm = readFileSync(new URL('./ripple_wasm.wasm', import.meta.url));
const p = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: 4, clipsPerTrack: 4 } });
const n = 4800;
p.port.onmessage({ data: { type: 'sample', ref: 1, left: new Float32Array(n).fill(0.5), right: new Float32Array(n).fill(0.25) } });
const { id } = p.port.posted.find((m) => m.type === 'sample' && m.ref === 1);
p.port.onmessage({ data: { type: 'clip', track: 0, clip: 1, sample: id, start: 0, len: n } });
p.port.onmessage({ data: { type: 'pan', track: 0, pan: -1 } });
p.port.onmessage({ data: { type: 'play' } });

const out = [[new Float32Array(128), new Float32Array(128)]];
for (let i = 0; i < 8; i++) assert.equal(p.process([], out), true);
assert.ok(Math.abs(out[0][0][5] - 0.5) < 1e-6, `left ${out[0][0][5]}`);
assert.equal(out[0][1][5], 0, 'hard left pan leaves the right side silent');
const packed = p.port.posted.find((m) => m.type === 'status').s;
const status = { position: packed[0], peaks: packed.subarray(12) };
assert.equal(status.position, 1024);
// Handed back, it is used again: no new arrays on the audio thread.
p.port.onmessage({ data: { type: 'status-back', s: packed } });
for (let i = 0; i < 8; i++) p.process([], out);
assert.equal(p.port.posted.filter((m) => m.type === 'status').at(-1).s, packed);
assert.ok(status.peaks[0] > 0.4);

// Recording: track 1 records input 1 while playing with record on.
p.port.onmessage({ data: { type: 'input', track: 1, channel: 0, stereo: false } });
p.port.onmessage({ data: { type: 'arm', track: 1, on: true } });
p.port.onmessage({ data: { type: 'monitor', track: 1, mode: 'off' } });
p.port.onmessage({ data: { type: 'record', on: true } });
p.port.onmessage({ data: { type: 'offset', frames: 28 } });
const mic = [[new Float32Array(128).fill(0.3)]];
for (let i = 0; i < 4; i++) p.process(mic, out);
p.port.onmessage({ data: { type: 'takes', ref: 7 } });
const t = p.port.posted.find((m) => m.type === 'takes' && m.ref === 7);
assert.equal(t.takes.length, 1);
assert.equal(t.takes[0].track, 1);
assert.equal(t.takes[0].start, 2048 - 28, 'moved earlier by the offset');
assert.equal(t.takes[0].left.length, 4 * 128);
assert.ok(Math.abs(t.takes[0].right[100] - 0.3) < 1e-6);
assert.equal(t.dropped, 0);
// A long import while playing arrives a slice per block, never all in one; then it plays.
{
  const long = 200000; // a dozen slices
  const left = new Float32Array(long).map((_, i) => (i % 7) / 10), right = left.slice();
  const before = p.port.posted.length;
  p.port.onmessage({ data: { type: 'sample', ref: 9, left, right } });
  assert.ok(!p.port.posted.slice(before).some((m) => m.ref === 9), 'not copied in one go');
  let blocks = 0;
  while (!p.port.posted.some((m) => m.type === 'sample' && m.ref === 9)) { p.process([], out); blocks++; }
  assert.equal(blocks, Math.ceil(long / 16384));
  const id9 = p.port.posted.find((m) => m.type === 'sample' && m.ref === 9).id;
  p.port.onmessage({ data: { type: 'clear' } });
  p.port.onmessage({ data: { type: 'clip', track: 2, clip: 5, sample: id9, start: 0, offset: 150000, len: 1000 } });
  p.port.onmessage({ data: { type: 'pan', track: 2, pan: -1 } });
  p.port.onmessage({ data: { type: 'seek', frame: 0 } });
  p.process([], out);
  // The last slice landed where it belongs: frame 150003 of the file is (150003 % 7) / 10.
  assert.ok(Math.abs(out[0][0][3] - ((150003 % 7) / 10)) < 1e-5, `got ${out[0][0][3]}`);
}

console.log('worklet: ok');
