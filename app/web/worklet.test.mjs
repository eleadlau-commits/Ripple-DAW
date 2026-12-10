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

// Session view: a launched clip loops in the output from its frame until it stops, and the
// arrangement comes back with Back to Arrangement.
{
  const q = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: 4, clipsPerTrack: 4 } });
  const ramp = new Float32Array(100).map((_, i) => (i + 1) / 1000);
  q.port.onmessage({ data: { type: 'sample', ref: 1, left: ramp, right: ramp.slice() } });
  const sid = q.port.posted.find((m) => m.type === 'sample').id;
  q.port.onmessage({ data: { type: 'pan', track: 0, pan: -1 } });
  q.port.onmessage({ data: { type: 'play' } });
  const o = [[new Float32Array(128), new Float32Array(128)]];
  q.process([], o); // frames 0..128: the track fades in
  // 50 frames of the ramp every 80 frames, from frame 256.
  q.port.onmessage({ data: { type: 'launch', track: 0, at: 256, clip: { len: 80, audio: { sample: sid, offset: 0, len: 50, gain: 1 } } } });
  const heard = [];
  for (let i = 0; i < 4; i++) { q.process([], o); heard.push(...o[0][0]); }
  // heard[0] is frame 128.
  for (let f = 128; f < 640; f++) {
    const into = (f - 256) % 80;
    const want = f < 256 || into >= 50 ? 0 : (into + 1) / 1000;
    assert.ok(Math.abs(heard[f - 128] - want) < 1e-6, `frame ${f}: ${heard[f - 128]} not ${want}`);
  }
  // Stopped from the next block on.
  q.port.onmessage({ data: { type: 'launch', track: 0, at: 0, clip: null } });
  q.process([], o);
  assert.ok(o[0][0].every((x) => x === 0), 'stopped');
  // A loop of notes on an instrument track is understood too.
  q.port.onmessage({ data: { type: 'instrument', track: 1, synth: { osc1: 'saw', osc2: 'square', semis: 0, cents: 7, mix: 0.5, sub: 0, cutoff: 2000, resonance: 0.2, filterEnv: 0.5, velocityFilter: 0.3, amp: { attack: 5, decay: 200, sustain: 0.7, release: 300 }, filter: { attack: 5, decay: 300, sustain: 0.3, release: 300 }, gain: -6 } } });
  q.port.onmessage({ data: { type: 'launch', track: 1, at: 0, clip: { len: 4800, midi: { len: 4800, notes: [[0, 2400, 60, 0.9]] } } } });
  for (let i = 0; i < 8; i++) q.process([], o);
  assert.ok(o[0][0].some((x) => Math.abs(x) > 1e-4), 'the notes played');
  q.port.onmessage({ data: { type: 'arrangement' } });
  q.process([], o);
}

console.log('worklet: ok');
