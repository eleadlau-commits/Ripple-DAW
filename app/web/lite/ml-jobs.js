// The jobs the ML worker runs (ml-worker.js), here so the tests drive them without a worker:
// separate (Demucs), harmony (Basic Pitch), melody and drums (tomidi.js). Each takes 48 kHz
// audio and reports progress as { phase: 'download' | 'load' | 'run', share }.
//
// With `mock` the networks are stand-ins (no download): the separation gives each stem a
// quarter of the mix, the harmony hears a C major chord all through. The page's checks
// (scripts/check-lite.cjs) run Separate to Stems and Convert Harmony this way.

import { separate } from './demucs.js';
import { transcribe, RATE as BP_RATE, WINDOW, WINDOW_FRAMES, PITCHES } from './basicpitch.js';
import { melodyToNotes, drumsToNotes } from './tomidi.js';
import { resample } from './spectral.js';
import { fetchFile, NEEDS, FILES } from './ml.js';

let ort = null;
const sessions = new Map();

// ONNX Runtime Web, from its checked files (imported from a blob, its WebAssembly handed over
// as bytes, so nothing else is fetched), WebGPU where there is one, else WebAssembly.
async function session(key, base, progress) {
  if (sessions.has(key)) return sessions.get(key);
  const keys = NEEDS[key === 'htdemucs' ? 'separate' : 'harmony'];
  const total = keys.reduce((a, k) => a + FILES[k].size, 0) || 1;
  let before = 0;
  const bytes = {};
  for (const k of keys) {
    bytes[k] = await fetchFile(k, base, (loaded) => progress({ phase: 'download', share: Math.min(1, (before + loaded) / total) }));
    before += FILES[k].size;
  }
  progress({ phase: 'load', share: 0 });
  if (!ort) {
    const url = URL.createObjectURL(new Blob([bytes.ort], { type: 'text/javascript' }));
    ort = await import(url);
    ort.env.wasm.wasmBinary = bytes.ortWasm;
    ort.env.wasm.numThreads = globalThis.crossOriginIsolated ? Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 2) - 1)) : 1;
  }
  const model = new Uint8Array(bytes[key]);
  let s;
  try {
    if (!globalThis.navigator?.gpu) throw new Error('no WebGPU');
    s = await ort.InferenceSession.create(model, { executionProviders: ['webgpu'] });
  } catch {
    s = await ort.InferenceSession.create(model, { executionProviders: ['wasm'] });
  }
  sessions.set(key, s);
  return s;
}

// The Demucs network as demucs.js wants it.
function demucsRun(s) {
  return async (mix, spec, frames) => {
    const o = await s.run({ mix: new ort.Tensor('float32', mix, [1, 2, mix.length / 2]), spec: new ort.Tensor('float32', spec, [1, 4, 2048, frames]) });
    return { freq: o.freq.data, time: o.time.data };
  };
}
const mockDemucs = async (mix, spec) => {
  const freq = new Float32Array(4 * spec.length);
  for (let s = 0; s < 4; s++) freq.set(spec.map((v) => v / 4), s * spec.length);
  return { freq, time: new Float32Array(4 * mix.length) };
};

function pitchRun(s) {
  return async (input, n) => {
    const o = await s.run({ [s.inputNames[0]]: new ort.Tensor('float32', input, [n, WINDOW, 1]) });
    return { note: o['StatefulPartitionedCall:1'].data, onset: o['StatefulPartitionedCall:2'].data };
  };
}
const mockPitch = async (input, n) => {
  const per = WINDOW_FRAMES * PITCHES, note = new Float32Array(n * per), onset = new Float32Array(n * per);
  for (let j = 0; j < n; j++) for (const p of [60, 64, 67]) {
    for (let t = 0; t < WINDOW_FRAMES; t++) note[j * per + t * PITCHES + p - 21] = 0.8;
    if (j === 0) onset[j * per + 16 * PITCHES + p - 21] = 0.9;
  }
  return { note, onset };
};

// Runs one job: { job, left, right, quality, base, mock }. Resolves with its result.
// For separate, `keep` [a, b) cuts the stems to that part (demucs.js contextRange).
export async function runJob({ job, left, right = null, quality = 'fast', base, mock = false, keep = null }, progress = () => {}, cancelled = () => false) {
  if (job === 'separate') {
    const run = mock ? mockDemucs : demucsRun(await session('htdemucs', base, progress));
    return separate(left, right || left, run, { quality, keep, progress: (share) => progress({ phase: 'run', share }), cancelled });
  }
  if (job === 'harmony') {
    const run = mock ? mockPitch : pitchRun(await session('basicPitch', base, progress));
    const mono = right ? Float32Array.from(left, (v, i) => (v + right[i]) / 2) : left;
    const audio = resample(mono, 48000, BP_RATE);
    return { notes: await transcribe(audio, run, { progress: (share) => progress({ phase: 'run', share }), cancelled }) };
  }
  progress({ phase: 'run', share: 0.1 });
  const notes = job === 'melody' ? melodyToNotes(left, right) : job === 'drums' ? drumsToNotes(left, right) : null;
  if (!notes) throw new Error(`no job ${job}`);
  progress({ phase: 'run', share: 1 });
  return { notes };
}
