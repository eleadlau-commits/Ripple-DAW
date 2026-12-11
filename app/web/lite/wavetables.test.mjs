import { test } from 'node:test';
import assert from 'node:assert/strict';
import { parseWav, framesIn, userFrame, builtinFrame, CYCLE, MAX_FRAMES } from './wavetables.js';
import { wavFloat32 } from './wav.js';

function pcm16(samples, rate = 44100) {
  const buf = new ArrayBuffer(44 + 2 * samples.length);
  const v = new DataView(buf);
  const text = (at, s) => { for (let i = 0; i < s.length; i++) v.setUint8(at + i, s.charCodeAt(i)); };
  text(0, 'RIFF'); v.setUint32(4, 36 + 2 * samples.length, true); text(8, 'WAVE');
  text(12, 'fmt '); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
  v.setUint32(24, rate, true); v.setUint32(28, rate * 2, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true);
  text(36, 'data'); v.setUint32(40, 2 * samples.length, true);
  samples.forEach((s, i) => v.setInt16(44 + 2 * i, Math.round(s * 32767), true));
  return new Uint8Array(buf);
}

test('a 16-bit wavetable WAV reads as written, at its own rate', () => {
  const x = Array.from({ length: 3 * CYCLE }, (_, i) => Math.sin((2 * Math.PI * i) / CYCLE) * 0.5);
  const w = parseWav(pcm16(x));
  assert.equal(w.rate, 44100);
  assert.equal(w.channels.length, 1);
  assert.equal(w.channels[0].length, 3 * CYCLE, 'not resampled');
  assert.ok(Math.abs(w.channels[0][CYCLE / 4] - 0.5) < 1e-3);
  assert.equal(framesIn(w.channels[0].length), 3);
});

test('float WAVs read too, and anything else is refused', () => {
  const left = new Float32Array([0, 0.25, -0.5, 1]);
  const w = parseWav(wavFloat32(left, left));
  assert.equal(w.rate, 48000);
  assert.deepEqual([...w.channels[1]], [...left]);
  assert.equal(parseWav(new Uint8Array([1, 2, 3])), null);
  assert.equal(parseWav(new TextEncoder().encode('RIFF....WAVEjunk')), null);
});

test('frames for the display: user cycles and the built-ins', () => {
  assert.equal(framesIn(10), 1);
  assert.equal(framesIn(1000 * CYCLE), MAX_FRAMES);
  const data = new Float32Array(2 * CYCLE);
  data.fill(0.5, CYCLE);
  assert.equal(userFrame(data, 0, 16)[3], 0);
  assert.equal(userFrame(data, 1, 16)[3], 0.5);
  for (const name of ['basic', 'pwm', 'formant', 'harmonics', 'sync', 'fold']) {
    for (const pos of [0, 0.5, 1]) {
      const f = builtinFrame(name, pos, 64);
      assert.ok(f.every((v) => Number.isFinite(v) && Math.abs(v) <= 1 + 1e-9), `${name} ${pos}`);
    }
  }
  // Basic starts as a sine and ends as a square.
  assert.ok(Math.abs(builtinFrame('basic', 0, 64)[16] - 1) < 1e-9);
  assert.equal(builtinFrame('basic', 1, 64)[40], -1);
});

test('the display\'s frames are made once: redrawing on every knob move costs next to nothing', () => {
  // The Wavetable display draws up to 16 back rows on every move of a knob or of the position;
  // the formant and harmonics shapes sum dozens of harmonics a point (about 1.4 ms a redraw).
  const rows = (name) => { for (let r = 0; r < 16; r++) builtinFrame(name, r / 15); };
  rows('formant');
  rows('harmonics');
  const t0 = performance.now();
  for (let i = 0; i < 100; i++) { rows('formant'); rows('harmonics'); }
  const per = (performance.now() - t0) / 100;
  assert.ok(per < 0.2, `${per.toFixed(3)} ms a redraw's frames`);
  assert.equal(builtinFrame('formant', 0.5), builtinFrame('formant', 0.5), 'the same frame');
  const a = builtinFrame('basic', 0), b = builtinFrame('basic', 0, 64);
  assert.equal(a.length, 128);
  assert.equal(b.length, 64);
  assert.ok(Math.abs(a[32] - 1) < 1e-6, 'a sine peaking a quarter of the way');
});
