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
console.log('worklet: ok');
