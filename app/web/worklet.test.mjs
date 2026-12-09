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
const status = p.port.posted.find((m) => m.type === 'status');
assert.equal(status.position, 1024);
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
assert.equal(t.takes[0].start, 1024 - 28, 'moved earlier by the offset');
assert.equal(t.takes[0].left.length, 4 * 128);
assert.ok(Math.abs(t.takes[0].right[100] - 0.3) < 1e-6);
assert.equal(t.dropped, 0);
console.log('worklet: ok');
