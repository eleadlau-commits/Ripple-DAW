// Runs the AudioWorklet processor under Node with a stand-in for the browser's worklet globals,
// to check the page-to-engine messages and the output copy. node app/web/worklet.test.mjs
import { readFileSync, existsSync } from 'node:fs';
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
const HEAD = 12 + 8; // then the eight returns' meters
const status = { position: packed[0], peaks: packed.subarray(HEAD) };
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

// A Drum Rack on track 3: a pad from a sample, hit by a MIDI clip and by an audition; the
// status says which pads played.
{
  const kick = new Float32Array(4800).map((_, i) => Math.sin(i / 10) * Math.exp(-i / 1500));
  p.port.onmessage({ data: { type: 'sample', ref: 11, left: kick, right: kick.slice() } });
  const kid = p.port.posted.find((m) => m.type === 'sample' && m.ref === 11).id;
  p.port.onmessage({ data: { type: 'clear' } });
  const synth = { osc1: 'saw', osc2: 'saw', semis: 0, cents: 7, mix: 0.5, sub: 0, cutoff: 2400, resonance: 0.2, filterEnv: 2, velocityFilter: 1, amp: { attack: 3, decay: 300, sustain: 0.7, release: 250 }, filter: { attack: 2, decay: 400, sustain: 0.2, release: 300 }, gain: -12 };
  const pad = { gain: 0, pan: 0, tune: 0, amp: { attack: 0.1, decay: 1000, sustain: 1, release: 60 }, oneShot: true, choke: 0, velocity: 0.6, start: 0, end: 1 };
  p.port.onmessage({ data: { type: 'instrument', track: 3, synth, kind: 'drums' } });
  p.port.onmessage({ data: { type: 'pad', track: 3, pad: 1, sample: kid, settings: pad } });
  p.port.onmessage({ data: { type: 'midi', track: 3, clip: 9, start: 0, len: 48000, notes: [[64, 4800, 37, 1]] } });
  p.port.onmessage({ data: { type: 'seek', frame: 0 } });
  const from = p.port.posted.length;
  let peak = 0;
  for (let i = 0; i < 8; i++) { p.process([], out); for (const x of out[0][0]) peak = Math.max(peak, Math.abs(x)); }
  assert.ok(peak > 0.2, `the drum hit rendered: ${peak}`);
  const st = p.port.posted.slice(from).find((m) => m.type === 'status').s;
  // Peaks, reductions, pads and 9 session numbers a track, then the CPU meters (two a track,
  // the returns', the master's, the watched lane's 70 and the lane), then the 8 returns'
  // sessions (9 numbers each).
  const tracks = (st.length - HEAD - 8 - 2 - 70 - 8 * 9) / (5 + 9);
  assert.equal(tracks, 4);
  assert.ok(st[HEAD + 3] > 0.2, 'track 3 metered');
  assert.equal(st[HEAD + 2 * tracks + 3], 2, 'pad 1 lit');
  p.port.onmessage({ data: { type: 'stop' } });
  for (let i = 0; i < 40; i++) p.process([], out);
  p.port.onmessage({ data: { type: 'audition', track: 3, pitch: 37, velocity: 1 } });
  peak = 0;
  for (let i = 0; i < 4; i++) { p.process([], out); for (const x of out[0][0]) peak = Math.max(peak, Math.abs(x)); }
  assert.ok(peak > 0.2, `an audition plays while stopped: ${peak}`);
  // The Sampler on the same track.
  const sampler = { root: 60, transpose: 0, fine: 0, start: 0, end: 1, loop: false, loopStart: 0, loopEnd: 1, oneShot: true, amp: { attack: 1, decay: 500, sustain: 1, release: 200 }, velocity: 0, filter: 'off', cutoff: 8000, resonance: 0.2, filterEnv: 0, filterAmp: { attack: 1, decay: 400, sustain: 0, release: 300 }, gain: 0, pan: 0 };
  p.port.onmessage({ data: { type: 'instrument', track: 3, synth, kind: 'sampler' } });
  p.port.onmessage({ data: { type: 'sampler', track: 3, sample: kid, settings: sampler } });
  for (let i = 0; i < 40; i++) p.process([], out);
  p.port.onmessage({ data: { type: 'audition', track: 3, pitch: 72, velocity: 1 } });
  peak = 0;
  for (let i = 0; i < 4; i++) { p.process([], out); for (const x of out[0][0]) peak = Math.max(peak, Math.abs(x)); }
  assert.ok(peak > 0.2, `the sampler plays: ${peak}`);
}

// Return tracks: track 0 is silent itself but sends before its fader to return F (lane
// 0x1000 + 5), which plays it through untouched, and after its fader to G (which hears nothing);
// F's meter is in the status. Return H runs its delay (the same device a track has) half wet:
// half the sound comes straight through until the echo, a beat later.
{
  const { effectsOf } = await import('./lite/mixwasm.js');
  const L = await import('../../core/lite.js');
  const q = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: 4, clipsPerTrack: 4 } });
  const one = new Float32Array(48000).fill(0.5);
  q.port.onmessage({ data: { type: 'sample', ref: 1, left: one, right: one.slice(), now: true } });
  const sid = q.port.posted.find((m) => m.type === 'sample').id;
  q.port.onmessage({ data: { type: 'clip', track: 0, clip: 1, sample: sid, start: 0, len: 48000 } });
  q.port.onmessage({ data: { type: 'gain', track: 0, gain: 0 } });
  const sends = [0, 0, 0, 0, 0, 1, 1, 1], sendsPre = [false, false, false, false, false, true, false, true];
  q.port.onmessage({ data: { type: 'fx', track: 0, sends, sendsPre } });
  for (const r of [5, 6]) {
    q.port.onmessage({ data: { type: 'fx', track: 0x1000 + r, chain: [], effects: effectsOf({ reverb: L.reverbOf({ size: 0.5 }, true), delay: L.delayOf({ beats: 1 }, true) }) } });
    q.port.onmessage({ data: { type: 'pan', track: 0x1000 + r, pan: -1 } });
  }
  q.port.onmessage({ data: { type: 'fx', track: 0x1007, chain: ['delay'], effects: effectsOf({ delay: L.delayOf({ beats: 1, mix: 0.5, feedback: 0, pingPong: false }, true) }) } });
  q.port.onmessage({ data: { type: 'pan', track: 0x1007, pan: 1 } });
  q.port.onmessage({ data: { type: 'play' } });
  const o = [[new Float32Array(128), new Float32Array(128)]];
  for (let i = 0; i < 8; i++) q.process([], o);
  assert.ok(Math.abs(o[0][0][64] - 0.5) < 1e-6, `return F plays the pre-fader send: ${o[0][0][64]}`);
  assert.ok(Math.abs(o[0][1][64] - 0.25) < 1e-4, `return H: half dry, panned right; F and G panned left: ${o[0][1][64]}`);
  const st = q.port.posted.filter((m) => m.type === 'status').at(-1).s;
  assert.ok(st[12 + 5] > 0.4, 'return F metered');
  assert.equal(st[12 + 6], 0, 'return G heard nothing: its send is after a silent fader');
}

// The newer devices: an Auto Filter (high pass) takes a constant away; all six in a chain keep
// it sounding and finite, the Reverb and Delay with buffers the engine was given.
{
  const { effectsOf } = await import('./lite/mixwasm.js');
  const L = await import('../../core/lite.js');
  const q = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: 2, clipsPerTrack: 2 } });
  const len = 48000;
  q.port.onmessage({ data: { type: 'sample', ref: 1, left: new Float32Array(len).fill(0.5), right: new Float32Array(len).fill(0.5) } });
  const o = [[new Float32Array(128), new Float32Array(128)]];
  for (let i = 0; i < 4; i++) q.process([], o); // the import arrives over blocks
  const sid = q.port.posted.find((m) => m.type === 'sample' && m.ref === 1).id;
  q.port.onmessage({ data: { type: 'clip', track: 0, clip: 1, sample: sid, start: 0, len } });
  const t = { autoFilter: { ...L.autoFilterOf(null), on: true, type: 'highpass', cutoff: 300 } };
  q.port.onmessage({ data: { type: 'fx', track: 0, effects: effectsOf(t), chain: ['autoFilter'] } });
  q.port.onmessage({ data: { type: 'play' } });
  for (let i = 0; i < 40; i++) q.process([], o);
  assert.ok(Math.abs(o[0][0][127]) < 1e-3, `the high pass took the constant away: ${o[0][0][127]}`);
  const all = Object.fromEntries(L.EFFECT_KEYS.map((k) => [k, { ...L.DEVICE_SETTINGS[k](null), on: true }]));
  all.autoFilter.cutoff = 20000;
  q.port.onmessage({ data: { type: 'fx', track: 0, effects: effectsOf(all), chain: L.EFFECT_KEYS } });
  let peak = 0;
  for (let i = 0; i < 40; i++) {
    q.process([], o);
    for (const x of o[0][0]) { assert.ok(Number.isFinite(x)); peak = Math.max(peak, Math.abs(x)); }
  }
  assert.ok(peak > 0.1, `all six devices keep it sounding: ${peak}`);
  // All sixteen devices in a chain (it packs into two numbers): Redux, last, still runs. One
  // bit rounds the constant 0.5 up to 1.
  const off = Object.fromEntries(L.EFFECT_KEYS.map((k) => [k, { ...L.DEVICE_SETTINGS[k](null), on: false }]));
  const level = () => { for (let i = 0; i < 10; i++) q.process([], o); return o[0][0][127]; };
  const keys = L.DEVICES.map((d) => d.key).filter((k) => k !== 'redux');
  q.port.onmessage({ data: { type: 'fx', track: 0, effects: effectsOf(off), chain: [...keys, 'redux'] } });
  const plain = level();
  q.port.onmessage({ data: { type: 'fx', track: 0, effects: effectsOf({ redux: { ...L.reduxOf(null), on: true, bits: 1, rate: 48000 } }) } });
  const crushed = level();
  assert.equal(keys.length + 1, 16);
  assert.ok(Math.abs(crushed / plain - 2) < 1e-3, `the 16th device ran: ${plain} → ${crushed}`);
}

// Round two: Echo, Drum Buss, Roar, Shifter, Vocoder and Hybrid Reverb each change a sine
// (alone in the track's free chain, at their defaults, switched on) and keep it finite; off,
// it's untouched. Then a Vocoder hears the carrier track it picks (its own sidechain).
{
  const L = await import('../../core/lite.js');
  const q = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: 2, clipsPerTrack: 2 } });
  const len = 96000;
  const sine = new Float32Array(len).map((_, i) => 0.4 * Math.sin((2 * Math.PI * 220 * i) / 48000) * (1 + 0.5 * Math.sin((2 * Math.PI * 3 * i) / 48000)));
  q.port.onmessage({ data: { type: 'sample', ref: 1, left: sine, right: sine.slice() } });
  const o = [[new Float32Array(128), new Float32Array(128)]];
  for (let i = 0; i < 8; i++) q.process([], o);
  const sid = q.port.posted.find((m) => m.type === 'sample' && m.ref === 1).id;
  q.port.onmessage({ data: { type: 'clip', track: 0, clip: 1, sample: sid, start: 0, len } });
  const slots = new L.DeviceSlots();
  const run = (key, on, extra = {}) => {
    const d = { ...L.DEVICE_KINDS[key].settings(null), ...extra, id: key, kind: key, on };
    q.port.onmessage({ data: { type: 'devices', track: 0, ...L.devicesMessage([d], slots) } });
    // Its sidechain's sources go with the track's routes (routeOf).
    q.port.onmessage({ data: { type: 'route', track: 0, ...L.routeOf({ devices: [d] }) } });
    q.port.onmessage({ data: { type: 'seek', frame: 0 } });
    q.port.onmessage({ data: { type: 'play' } });
    const out = new Float32Array(128 * 150);
    for (let i = 0; i < 150; i++) { q.process([], o); out.set(o[0][0], i * 128); }
    q.port.onmessage({ data: { type: 'stop' } });
    for (let i = 0; i < 40; i++) q.process([], o);
    return out;
  };
  // Round three too (fx3): each, set to be heard, changes the sound.
  const loud3 = { autoPan: { amount: 1, sync: false, rate: 5 }, beatRepeat: { interval: 0.5, offset: 0, grid: 0.125, gate: 2, mixMode: 'gate', pitch: -12 },
    grainDelay: { mix: 1, pitch: 12 }, amp: { model: 'heavy', gain: 1 }, cabinet: { speaker: '4x12' }, corpus: { mix: 1, body: 'string', freq: 100 },
    spectralResonator: { mix: 1, pitch: 40 }, spectralTime: { mix: 1, delayMix: 1, time: 100 } };
  for (const key of ['echo', 'drumBuss', 'roar', 'shifter', 'vocoder', 'hybrid', ...Object.keys(loud3)]) {
    const plain = run(key, false, loud3[key]), shaped = run(key, true, loud3[key]);
    assert.ok(shaped.every(Number.isFinite), `${key}: finite`);
    let diff = 0, ref = 0;
    for (let i = 128 * 50; i < plain.length; i++) { diff += Math.abs(shaped[i] - plain[i]); ref += Math.abs(plain[i]); }
    assert.ok(ref > 0, `${key}: the sine plays`);
    assert.ok(diff / ref > 0.05, `${key} changes the sound: ${(diff / ref).toFixed(3)}`);
  }
  // A Vocoder with track 1 (silent) as its carrier is silent; with no carrier track it plays
  // noise shaped by the sine.
  const quiet = run('vocoder', true, { carrier: 'external', sidechain: { from: [1], pre: false }, mix: 1 });
  // The same sidechain while the carrier is noise isn't heard: it takes no sidechain.
  assert.deepEqual(L.routeOf({ devices: [{ ...L.DEVICE_KINDS.vocoder.settings(null), id: 'v', kind: 'vocoder', sidechain: { from: [1], pre: false } }] }).keys[0], [-1, -1, -1]);
  const noisy = run('vocoder', true, { carrier: 'noise', mix: 1 });
  const lvl = (x) => Math.sqrt(x.slice(128 * 50).reduce((a, v) => a + v * v, 0) / (x.length - 128 * 50));
  assert.ok(lvl(quiet) < 1e-4, `the silent carrier: ${lvl(quiet)}`);
  assert.ok(lvl(noisy) > 1e-3, `a noise carrier: ${lvl(noisy)}`);
}

// A tempo map: the metronome clicks where it says (120 bpm for a bar, then 60).
{
  const q = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: 4, clipsPerTrack: 4 } });
  q.port.onmessage({ data: { type: 'tempomap', points: [[0, 120, 0], [4, 60, 0]], meters: [[0, 4]], offset: 0 } });
  q.port.onmessage({ data: { type: 'metronome', on: true } });
  q.port.onmessage({ data: { type: 'play' } });
  const o = [[new Float32Array(128), new Float32Array(128)]];
  const heard = new Float32Array(48000 * 4);
  for (let f = 0; f < heard.length; f += 128) { q.process([], o); heard.set(o[0][0], f); }
  const loud = (at) => heard.subarray(at, at + 200).reduce((m, x) => Math.max(m, Math.abs(x)), 0) > 0.1;
  for (const at of [0, 24000, 48000, 72000, 96000, 144000]) assert.ok(loud(at), `a click at ${at}`);
  assert.ok(!loud(120000), 'none where 120 bpm would have put one');
  // Off again: back to the steady grid.
  q.port.onmessage({ data: { type: 'tempomap', points: [], meters: [], offset: 0 } });
  q.process([], o);
}

// The session clock and the beat-locked tempo: two slots following each other every beat run
// with no more messages, the status says so, and a tempo change keeps the beat (as a seek).
{
  const q = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: 4, clipsPerTrack: 4 } });
  q.port.onmessage({ data: { type: 'sample', ref: 1, left: new Float32Array(48000).fill(0.5), right: new Float32Array(48000).fill(0.5), now: true } });
  const sid = q.port.posted.find((m) => m.type === 'sample').id;
  q.port.onmessage({ data: { type: 'timing', bpm: 120, beats: 4, offset: 0, points: [], meters: [], keep: false } });
  q.port.onmessage({ data: { type: 'sessionseed', seed: 4 } });
  const info = { on: true, linked: true, times: 1, a: 4, chanceA: 1, chanceB: 0, beats: 1 };
  for (const scene of [0, 1]) q.port.onmessage({ data: { type: 'slot', track: 2, scene, clip: { len: 24000, audio: { sample: sid, offset: 0, len: 24000 } }, info } });
  q.port.onmessage({ data: { type: 'play' } });
  q.port.onmessage({ data: { type: 'launchslot', track: 2, scene: 0, at: 0 } });
  const o = [[new Float32Array(128), new Float32Array(128)]];
  for (let f = 0; f < 50000; f += 128) q.process([], o);
  const st = q.port.posted.filter((m) => m.type === 'status').at(-1).s;
  const HEAD2 = 12 + 8, t = (st.length - HEAD2 - 8 - 2 - 70 - 8 * 9) / 14;
  const ses = st.subarray(HEAD2 + 3 * t + 2 * 9, HEAD2 + 3 * t + 3 * 9); // track 2
  assert.equal(ses[2], 0, 'round to the first slot again after the second');
  assert.equal(ses[4], 48000, 'on beat 3');
  assert.equal(ses[7], 1, 'the next follow action waits');
  assert.equal(ses[8], 72000);
  q.port.onmessage({ data: { type: 'repeat', track: 2, scene: null, quant: [0, 0] } });
  q.port.onmessage({ data: { type: 'timing', bpm: 60, beats: 4, offset: 0, points: [], meters: [], keep: true, seq: 5 } });
  q.port.onmessage({ data: { type: 'status-back', s: st } });
  for (let i = 0; i < 8; i++) q.process([], o);
  const st2 = q.port.posted.filter((m) => m.type === 'status').at(-1).s;
  assert.equal(st2[4], 5, 'the seq: statuses from before are skipped');
  assert.equal((st2[0] - 2 * 50048) % 128, 0, `the same beat at 60 bpm, then on: ${st2[0]}`);
  assert.ok(st2[0] > 2 * 50048 && st2[0] <= 2 * 50048 + 8 * 128);
}

// Messages sent together (engine.js batches a sync's): a batch as one JSON text or as a list
// does what they do one by one; a devices message may carry its chain as JSON text.
{
  const L = await import('../../core/lite.js');
  const heard = (send) => {
    const q = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: 2, clipsPerTrack: 2 } });
    const o = [[new Float32Array(128), new Float32Array(128)]];
    q.port.onmessage({ data: { type: 'sample', ref: 1, left: new Float32Array(4800).fill(0.5), right: new Float32Array(4800).fill(0.5) } });
    for (let i = 0; i < 4; i++) q.process([], o);
    const sid = q.port.posted.find((m) => m.type === 'sample' && m.ref === 1).id;
    const d = { ...L.DEVICE_KINDS.utility.settings(null), id: 'u', kind: 'utility', on: true, gain: -6 };
    const devices = L.devicesMessage([d], new L.DeviceSlots());
    send(q, [{ type: 'clip', track: 0, clip: 1, sample: sid, start: 0, len: 4800 }, { type: 'pan', track: 0, pan: -1 }, { type: 'play' }], devices);
    for (let i = 0; i < 8; i++) q.process([], o);
    return [o[0][0][5], o[0][1][5]];
  };
  const oneByOne = heard((q, list, devices) => { q.port.onmessage({ data: { type: 'devices', track: 0, ...devices } }); for (const m of list) q.port.onmessage({ data: m }); });
  assert.ok(oneByOne[0] > 0.1 && oneByOne[0] < 0.45 && oneByOne[1] === 0, `the utility turns it down, panned left (${oneByOne})`);
  assert.deepEqual(heard((q, list, devices) => { q.port.onmessage({ data: { type: 'devices', track: 0, json: JSON.stringify(devices) } }); q.port.onmessage({ data: { type: 'batch', json: JSON.stringify(list) } }); }), oneByOne, 'a JSON batch');
  assert.deepEqual(heard((q, list, devices) => q.port.onmessage({ data: { type: 'batch', list: [{ type: 'devices', track: 0, ...devices }, ...list] } })), oneByOne, 'a list batch');
}

// The CPU meters (cpumeter.js): the engine's load, the track's Performance Impact and its
// devices' loads, timed with the page's clock one block in 16, read back by engine.js.
{
  const L = await import('../../core/lite.js');
  const { readStatus } = await import('./lite/engine.js');
  const { CPU_ROW, rowDevice } = await import('./lite/cpumeter.js');
  const q = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: 2, clipsPerTrack: 2 } });
  assert.equal(q.w.rl_cpu_row_len(), CPU_ROW, 'the row is ripple_engine::cpu::ROW long');
  const len = 96000;
  const noise = new Float32Array(len).map(() => Math.random() * 0.2 - 0.1);
  q.port.onmessage({ data: { type: 'sample', ref: 1, left: noise, right: noise.slice() } });
  const o = [[new Float32Array(128), new Float32Array(128)]];
  for (let i = 0; i < 8; i++) q.process([], o);
  const sid = q.port.posted.find((m) => m.type === 'sample' && m.ref === 1).id;
  q.port.onmessage({ data: { type: 'clip', track: 0, clip: 1, sample: sid, start: 0, len } });
  const slots = new L.DeviceSlots();
  const devs = ['utility', 'reverb'].map((k) => ({ ...L.DEVICE_KINDS[k].settings(null), id: k, kind: k, on: true }));
  q.port.onmessage({ data: { type: 'devices', track: 0, ...L.devicesMessage(devs, slots) } });
  q.port.onmessage({ data: { type: 'cpuwatch', lane: 0 } });
  q.port.onmessage({ data: { type: 'play' } });
  for (let i = 0; i < 640; i++) {
    q.process([], o);
    const m = q.port.posted.at(-1);
    if (m?.type === 'status') { q.port.posted.length = 0; q.port.onmessage({ data: { type: 'status-back', s: m.s } }); q.last = m.s; }
  }
  const st = readStatus(q.last);
  assert.equal(st.peaks.length, 2);
  assert.ok(st.cpu.load > 0, `the engine's load: ${st.cpu.load}`);
  assert.ok(st.cpu.tracks[0] > 0, `track 0's Performance Impact: ${st.cpu.tracks[0]}`);
  assert.equal(st.cpu.watch, 0);
  assert.equal(st.cpu.row.length, CPU_ROW);
  const reverb = st.cpu.row[rowDevice(slots.slot('reverb'))];
  assert.ok(reverb > 0, `the reverb's load: ${reverb}`);
  assert.ok(st.cpu.master >= 0 && st.cpu.returns.length === 8);
  q.port.onmessage({ data: { type: 'cpuwatch', lane: null } });
  for (let i = 0; i < 8; i++) q.process([], o);
  assert.equal(readStatus(q.port.posted.findLast((m) => m.type === 'status').s).cpu.watch, null);
}

// A return's envelope clip (Live 13's): a Session clip with nothing but envelopes, on a return
// track, moves its devices while it plays. Here its reverb's dry/wet goes to dry: the tail after
// a burst sent to it is gone. The returns' session comes back in the status.
{
  const L = await import('../../core/lite.js');
  const { readStatus } = await import('./lite/engine.js');
  const tail = (withEnv) => {
    const q = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: 2, clipsPerTrack: 2 } });
    const len = 4800;
    q.port.onmessage({ data: { type: 'sample', ref: 1, left: new Float32Array(len).fill(0.5), right: new Float32Array(len).fill(0.5) } });
    const o = [[new Float32Array(128), new Float32Array(128)]];
    for (let i = 0; i < 4; i++) q.process([], o);
    const sid = q.port.posted.find((m) => m.type === 'sample' && m.ref === 1).id;
    q.port.onmessage({ data: { type: 'clip', track: 0, clip: 1, sample: sid, start: 0, len } });
    q.w.rl_track_send(0, 0, 1);
    const slots = new L.DeviceSlots();
    const devs = [{ ...L.DEVICE_KINDS.reverb.settings(null, true), id: 'reverb', kind: 'reverb', on: true, mix: 1 }];
    q.port.onmessage({ data: { type: 'devices', track: L.RETURN_LANE, ...L.devicesMessage(devs, slots) } });
    if (withEnv) {
      const param = L.unitParam(slots.slot('reverb'), 'reverb', 'mix');
      assert.ok(param != null, 'the reverb\'s dry/wet has an automation code');
      q.port.onmessage({ data: { type: 'slot', track: L.RETURN_LANE, scene: 0, clip: { len: 96000, env: { loop: 0, params: [[param, [[0, 0, 0]]]] } }, info: {} } });
      q.port.onmessage({ data: { type: 'launchslot', track: L.RETURN_LANE, scene: 0, at: 0, origin: null } });
    }
    q.port.onmessage({ data: { type: 'play' } });
    let peak = 0, st = null;
    for (let i = 0; i < 375; i++) { // 1 s
      q.process([], o);
      const m = q.port.posted.at(-1);
      if (m?.type === 'status') {
        q.port.posted.length = 0;
        st = readStatus(m.s);
        if (i > 190) peak = Math.max(peak, st.returns[0]);
        q.port.onmessage({ data: { type: 'status-back', s: m.s } });
      }
    }
    return { peak, st };
  };
  const wet = tail(false), dry = tail(true);
  assert.ok(wet.peak > 1e-3, `the reverb rings on after the burst (${wet.peak})`);
  assert.ok(dry.peak < wet.peak * 0.05, `the envelope clip took its dry/wet to dry (${dry.peak} against ${wet.peak})`);
  assert.equal(dry.st.returnSession.length, 8);
  assert.equal(dry.st.returnSession[0]?.playing?.scene, 0, 'return A plays its envelope clip');
  assert.equal(wet.st.returnSession[0]?.playing ?? null, null);
}

// Threads (M23): the threads build on shared memory, its worker threads started as the page
// starts them (here Node workers running lite/wasi-threads.js), the tracks rendered side by side
// and several blocks ahead. The same song comes out bit for bit as on one thread of the same
// build, and as the plain build's within float rounding (its maths library differs).
{
  const { Worker } = await import('node:worker_threads');
  const { threadsMemory } = await import('./lite/wasi-threads.js');
  const module = new WebAssembly.Module(readFileSync(new URL('./ripple_wasm_threads.wasm', import.meta.url)));
  const lib = new URL('./lite/wasi-threads.js', import.meta.url).href;
  const src = `const { parentPort } = require('node:worker_threads');
parentPort.once('message', async (d) => { const { startThread } = await import(${JSON.stringify(lib)}); startThread(d); });`;
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const tracks = 8;
  const render = async (threads, patch = null) => {
    const memory = threads && threadsMemory();
    const opts = { wasm, maxBlock: 1024, tracks, clipsPerTrack: 4 };
    if (threads) opts.threads = { module, memory, workers: threads.workers, depth: threads.depth };
    const q = new Processor({ processorOptions: opts });
    if (patch) {
      // A patch device on track 0 (Pure Data, M23 W4): Pd lives on this thread alone.
      q.port.onmessage({ data: { type: 'pdmodule', module: patch.module } });
      assert.equal(q.port.posted.find((m) => m.type === 'pdready')?.ok, true, `Pd loads (${threads ? 'threads' : 'plain'} build)`);
      q.port.onmessage({ data: { type: 'pdpatch', text: patch.text } });
      q.port.onmessage({ data: { type: 'devices', track: 0, json: patch.json } });
    }
    const started = [];
    const answer = () => {
      for (const m of q.port.posted) {
        if (m.type !== 'spawn' || m.answered) continue;
        m.answered = true;
        const w = new Worker(src, { eval: true });
        w.postMessage({ module, memory, tid: m.tid, arg: m.arg });
        started.push(w);
      }
    };
    answer();
    for (let t = 0; t < tracks; t++) {
      const len = 48000 * 3;
      const left = new Float32Array(len).map((_, i) => Math.sin(i * (0.01 + 0.003 * t)) * 0.2);
      q.port.onmessage({ data: { type: 'sample', ref: 100 + t, left, right: left.map((x, i) => x * Math.cos(i * 0.0007)), now: true } });
      const sid = q.port.posted.find((m) => m.type === 'sample' && m.ref === 100 + t).id;
      q.port.onmessage({ data: { type: 'clip', track: t, clip: 1, sample: sid, start: 0, len, fadeIn: 64, fadeOut: 64 } });
      q.port.onmessage({ data: { type: 'gain', track: t, gain: 0.3 + 0.07 * t } });
      q.port.onmessage({ data: { type: 'pan', track: t, pan: -0.8 + 0.2 * t } });
    }
    q.port.onmessage({ data: { type: 'loop', start: 1000, end: 1000 + 128 * 700 + 50 } });
    q.port.onmessage({ data: { type: 'play' } });
    const o = [[new Float32Array(128), new Float32Array(128)]];
    const out = [];
    for (let i = 0; i < 900; i++) {
      q.process([], o);
      out.push(o[0][0].slice(), o[0][1].slice());
      if (threads && i % 4 === 0) { answer(); await sleep(1); } // a gap: the workers get ahead
    }
    const w = q.w;
    const r = { out, workers: w.rl_workers(), threaded: w.rl_threaded(), ahead: w.rl_ahead_tracks(), spawned: started.length };
    for (const t of started) await t.terminate();
    return r;
  };
  const plain = await render(null);
  const one = await render({ workers: 0, depth: 4 });
  const many = await render({ workers: 3, depth: 4 });
  assert.equal(plain.threaded, 0);
  assert.equal(one.threaded, 1);
  assert.equal(one.workers, 0);
  assert.equal(many.workers, 3, 'three worker threads');
  assert.equal(many.spawned, 3, 'each started as a worker');
  assert.ok(many.ahead > 1000, `tracks went ahead on the workers (${many.ahead})`);
  assert.equal(one.ahead, 0);
  let diff = 0, sound = 0;
  for (let b = 0; b < one.out.length; b++) {
    for (let i = 0; i < 128; i++) {
      assert.ok(Object.is(one.out[b][i], many.out[b][i]), `threads: block ${b} frame ${i}: ${one.out[b][i]} against ${many.out[b][i]}`);
      diff = Math.max(diff, Math.abs(one.out[b][i] - plain.out[b][i]));
      sound = Math.max(sound, Math.abs(plain.out[b][i]));
    }
  }
  assert.ok(sound > 0.1, 'the song sounds');
  assert.ok(diff < 1e-5, `the threads build sounds as the plain one (${diff})`);
  console.log(`worklet threads: ${many.workers} workers, ${many.ahead} track blocks ahead, plain build within ${diff.toExponential(1)}`);

  // A song with a patch device plays in both builds: the threads build keeps it on the
  // AudioWorklet's thread (where the PdBridge is), so it sounds as the plain one does.
  const pdPath = new URL('./ripple_pd.wasm', import.meta.url);
  if (existsSync(pdPath)) {
    const { devicesMessage, DeviceSlots } = await import('../../core/lite.js');
    const { withPatch } = await import('../../core/devices/pd-patch.js');
    const patches = new URL('./patches/', import.meta.url);
    const ring = JSON.parse(readFileSync(new URL('index.json', patches), 'utf8')).find((x) => x.name === 'Ring Modulator');
    const text = readFileSync(new URL(ring.file, patches), 'utf8');
    const dev = { id: 'pd1', kind: 'pdEffect', on: true, ...withPatch(ring.file, text) };
    const patch = { module: new WebAssembly.Module(readFileSync(pdPath)), text, json: JSON.stringify(devicesMessage([dev], new DeviceSlots(), {})) };
    const pPlain = await render(null, patch);
    const pMany = await render({ workers: 3, depth: 4 }, patch);
    assert.equal(pMany.workers, 3);
    assert.equal(pMany.ahead, 0, 'nothing goes ahead while a patch is loaded');
    let pd = 0, moved = 0;
    for (let b = 0; b < pPlain.out.length; b++) {
      for (let i = 0; i < 128; i++) {
        pd = Math.max(pd, Math.abs(pMany.out[b][i] - pPlain.out[b][i]));
        moved = Math.max(moved, Math.abs(pPlain.out[b][i] - plain.out[b][i]));
      }
    }
    assert.ok(moved > 0.01, `the patch is heard (${moved})`);
    assert.ok(pd < 1e-5, `a song with a patch sounds the same in the threads build (${pd})`);
    console.log(`worklet threads: a patch device plays on the worklet's thread, plain build within ${pd.toExponential(1)}`);
  } else {
    console.log('worklet threads: ripple_pd.wasm not built, patch check skipped');
  }
}

console.log('worklet: ok');
