// node --test app/web/lite/demucs.test.mjs
// Stem separation's arithmetic against Demucs's own (fixtures/ml-reference.json, made by
// tools/models/make_fixtures.py from demucs 4.0.1 and PyTorch), and the whole pipeline with a
// stand-in network, so no model is downloaded.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { realFft, stft, istft, resample } from './spectral.js';
import { specInput, ispecChannel, applyModel, segmentPlan, segmentWeights, separate, shareResidual, SOURCES, NFFT, runsFor, contextRange, keepRange, mergeStems, CONTEXT } from './demucs.js';

const ref = JSON.parse(readFileSync(new URL('./fixtures/ml-reference.json', import.meta.url)));
const close = (a, b, tol, what) => {
  assert.equal(a.length, b.length, `${what}: length`);
  let worst = 0;
  for (let i = 0; i < a.length; i++) worst = Math.max(worst, Math.abs(a[i] - b[i]));
  assert.ok(worst <= tol, `${what}: off by ${worst}`);
};

test('the real FFT matches a direct DFT, and inverts', () => {
  const n = 32, x = Float64Array.from({ length: n }, (_, i) => Math.sin(i * 0.7) + (i % 5) * 0.1);
  const re = new Float64Array(n / 2 + 1), im = new Float64Array(n / 2 + 1);
  realFft(n).forward(x, re, im);
  for (let k = 0; k <= n / 2; k++) {
    let r = 0, s = 0;
    for (let t = 0; t < n; t++) { r += x[t] * Math.cos((2 * Math.PI * k * t) / n); s -= x[t] * Math.sin((2 * Math.PI * k * t) / n); }
    assert.ok(Math.abs(re[k] - r) < 1e-9 && Math.abs(im[k] - s) < 1e-9, `bin ${k}`);
  }
  const back = new Float64Array(n);
  realFft(n).inverse(re, im, back);
  close(back, x, 1e-12, 'inverse');
});

test('stft is torch.stft (center, reflect, Hann, normalized)', () => {
  const { nfft, hop, x, re, im, frames } = ref.stft;
  const n = x.length / 2;
  for (let c = 0; c < 2; c++) {
    const z = stft(Float32Array.from(x.slice(c * n, (c + 1) * n)), nfft, hop);
    assert.equal(z.frames, frames);
    const per = z.bins * frames;
    close(z.re, re.slice(c * per, (c + 1) * per), 2e-5, 're');
    close(z.im, im.slice(c * per, (c + 1) * per), 2e-5, 'im');
  }
});

test('istft is torch.istft', () => {
  const { nfft, hop, re, im, frames, length, y } = ref.istft;
  close(istft(Float32Array.from(re), Float32Array.from(im), frames, nfft, hop, length), y, 2e-5, 'istft');
});

test("HTDemucs's _spec and _ispec, complex as channels", () => {
  const { nfft, hop, re, im, frames, back } = ref.spec;
  const x = ref.stft.x, n = x.length / 2;
  const l = Float32Array.from(x.slice(0, n)), r = Float32Array.from(x.slice(n));
  const { spec, frames: T } = specInput(l, r, nfft, hop);
  assert.equal(T, frames);
  const bins = nfft / 2, plane = bins * T;
  for (let c = 0; c < 2; c++) {
    close(spec.subarray(2 * c * plane, (2 * c + 1) * plane), re.slice(c * plane, (c + 1) * plane), 2e-5, `re ${c}`);
    close(spec.subarray((2 * c + 1) * plane, (2 * c + 2) * plane), im.slice(c * plane, (c + 1) * plane), 2e-5, `im ${c}`);
    const y = ispecChannel(spec.subarray(2 * c * plane, (2 * c + 1) * plane), spec.subarray((2 * c + 1) * plane, (2 * c + 2) * plane), T, n, nfft, hop);
    close(y, back.slice(c * n, (c + 1) * n), 2e-5, `back ${c}`);
  }
});

// The fixture's stand-in network (make_fixtures.py, Fake): depends on where in the segment a
// sample falls, so the chunking, padding and overlap-add all show in its output.
function fake(l, r) {
  const L = l.length;
  let mean = 0;
  for (let i = 0; i < L; i++) mean += l[i] + r[i];
  mean /= 2 * L;
  return Promise.resolve([0, 1, 2, 3].map((k) => [l, r].map((x) => Float32Array.from(x, (v, i) => v * (k + 1) * 0.25 + 0.01 * k * (L > 1 ? i / (L - 1) : 0) + 0.001 * mean))));
}

test("chunks with overlap-add, and shifts, as Demucs's apply_model", async () => {
  const { rate, segment, mix, plain, shifted, offsets } = ref.apply;
  const n = mix.length / 2;
  const l = Float32Array.from(mix.slice(0, n)), r = Float32Array.from(mix.slice(n));
  const flat = (stems) => stems.flatMap((pair) => pair.flatMap((x) => [...x]));
  close(flat(await applyModel(l, r, fake, { segment, rate, overlap: 0.25 })), plain, 2e-5, 'split');
  close(flat(await applyModel(l, r, fake, { segment, rate, overlap: 0.25, shifts: 2, offsets })), shifted, 2e-5, 'shifts');
});

test('segment plan and weights', () => {
  assert.deepEqual(segmentPlan(250, 100, 0.25), [{ offset: 0, length: 100 }, { offset: 75, length: 100 }, { offset: 150, length: 100 }, { offset: 225, length: 25 }]);
  const w = segmentWeights(6);
  assert.deepEqual([...w].map((v) => Math.round(v * 3)), [1, 2, 3, 3, 2, 1]);
});

test('resampling 48 kHz to 44.1 kHz and back keeps a tone', () => {
  const n = 4800;
  const x = Float32Array.from({ length: n }, (_, i) => Math.sin((2 * Math.PI * 1000 * i) / 48000));
  const down = resample(x, 48000, 44100);
  assert.equal(down.length, 4410);
  for (let i = 200; i < 4200; i += 97) assert.ok(Math.abs(down[i] - Math.sin((2 * Math.PI * 1000 * i) / 44100)) < 1e-3, `sample ${i}`);
  const back = resample(down, 44100, 48000);
  assert.equal(back.length, n);
  for (let i = 300; i < n - 300; i += 101) assert.ok(Math.abs(back[i] - x[i]) < 2e-3);
  // Above the lower rate's Nyquist nothing comes through.
  const high = Float32Array.from({ length: n }, (_, i) => Math.sin((2 * Math.PI * 23000 * i) / 48000));
  const gone = resample(high, 48000, 44100);
  let peak = 0;
  for (let i = 300; i < gone.length - 300; i++) peak = Math.max(peak, Math.abs(gone[i]));
  assert.ok(peak < 1e-3, `aliasing ${peak}`);
});

test('the whole separation, with a stand-in network that splits the mix in four, adds back up to the mix', async () => {
  // The stand-in: each source is a quarter of the spectrogram (frequency branch) plus nothing
  // in time; HTDemucs's output is scaled back from its normalisation, so this is a quarter of
  // the (normalised) mix per source.
  let calls = 0;
  const run = async (mix, spec, frames) => {
    calls++;
    const freq = new Float32Array(4 * spec.length);
    for (let s = 0; s < 4; s++) for (let i = 0; i < spec.length; i++) freq[s * spec.length + i] = spec[i] / 4;
    assert.equal(frames, 336);
    assert.equal(spec.length, 4 * (NFFT / 2) * frames);
    return { freq, time: new Float32Array(4 * mix.length) };
  };
  const n = 48000 * 9; // two segments
  const left = Float32Array.from({ length: n }, (_, i) => 0.3 * Math.sin(i * 0.01) + 0.1 * Math.sin(i * 0.31));
  const right = Float32Array.from({ length: n }, (_, i) => 0.2 * Math.sin(i * 0.013 + 1));
  const seen = [];
  const out = await separate(left, right, run, { quality: 'fast', progress: (p) => seen.push(p) });
  assert.equal(calls, runsFor(n, { shifts: 0, overlap: 0.25 }));
  assert.deepEqual(Object.keys(out).sort(), [...SOURCES].sort());
  assert.equal(seen.at(-1), 1);
  for (const [x, ch] of [[left, 'left'], [right, 'right']]) {
    const sum = new Float32Array(n);
    for (const k of SOURCES) { const y = out[k][ch]; assert.equal(y.length, n); for (let i = 0; i < n; i++) sum[i] += y[i]; }
    let worst = 0;
    for (let i = 0; i < n; i++) worst = Math.max(worst, Math.abs(sum[i] - x[i]));
    assert.ok(worst < 1e-5, `${ch} off by ${worst}: the residual is shared out`);
  }
});

test('a part of a recording (Live 12.4): separated with context, only the part comes back, the same as the whole gives there', async () => {
  // A stand-in that hears the sources apart: shares of 10, 20, 30 and 40% of the spectrogram.
  const share = [0.1, 0.2, 0.3, 0.4];
  const run = async (mix, spec) => {
    const freq = new Float32Array(4 * spec.length);
    for (let s = 0; s < 4; s++) for (let i = 0; i < spec.length; i++) freq[s * spec.length + i] = spec[i] * share[s];
    return { freq, time: new Float32Array(4 * mix.length) };
  };
  const n = 48000 * 12;
  const left = Float32Array.from({ length: n }, (_, i) => 0.3 * Math.sin(i * 0.01) + 0.1 * Math.sin(i * 0.31));
  const right = Float32Array.from({ length: n }, (_, i) => 0.2 * Math.sin(i * 0.013 + 1));
  const from = 48000 * 4 + 123, to = 48000 * 7 + 77;
  const ctx = contextRange(n, from, to);
  assert.deepEqual([ctx.start, ctx.end, ...ctx.keep], [from - CONTEXT, to + CONTEXT, CONTEXT, CONTEXT + to - from]);
  const part = await separate(left.slice(ctx.start, ctx.end), right.slice(ctx.start, ctx.end), run, { keep: ctx.keep });
  const whole = keepRange(await separate(left, right, run), [from, to]);
  for (const [x, ch] of [[left, 'left'], [right, 'right']]) {
    const sum = new Float32Array(to - from);
    let off = 0;
    for (const k of SOURCES) {
      const y = part[k][ch];
      assert.equal(y.length, to - from, `${k}: the part's length`);
      for (let i = 0; i < y.length; i++) { sum[i] += y[i]; off = Math.max(off, Math.abs(y[i] - whole[k][ch][i])); }
    }
    let worst = 0;
    for (let i = 0; i < sum.length; i++) worst = Math.max(worst, Math.abs(sum[i] - x[from + i]));
    assert.ok(worst < 1e-5, `${ch}: the part's stems add up to the part (${worst})`);
    assert.ok(off < 2e-3, `${ch}: the same stems as the whole recording's there (${off})`);
  }
  // Each stem is its own share, not a quarter: the separation is heard, the edges are clean.
  const v = part.vocals.left, d = part.drums.left;
  let rv = 0, rd = 0;
  for (let i = 0; i < v.length; i++) { rv += v[i] * v[i]; rd += d[i] * d[i]; }
  assert.ok(Math.abs(Math.sqrt(rv / rd) - 4) < 0.1, `vocals four times drums (${Math.sqrt(rv / rd)})`);
});

test('context stops at the recording\'s ends; Merge to Single Track sums the stems picked', () => {
  assert.deepEqual(contextRange(100000, 1000, 99000), { start: 0, end: 100000, keep: [1000, 99000] });
  assert.deepEqual(contextRange(100000, -5, 200000), { start: 0, end: 100000, keep: [0, 100000] });
  const st = (v) => ({ left: Float32Array.from([v, 2 * v]), right: Float32Array.from([-v, 0]) });
  const m = mergeStems({ drums: st(1), bass: st(10), other: st(100), vocals: st(1000) }, ['drums', 'bass', 'other']);
  assert.deepEqual([...m.left], [111, 222]);
  assert.deepEqual([...m.right], [-111, 0]);
});

test('a cancelled separation stops before the next segment', async () => {
  let calls = 0;
  const run = async (mix, spec) => { calls++; return { freq: new Float32Array(4 * spec.length), time: new Float32Array(4 * mix.length) }; };
  const x = Float32Array.from({ length: 48000 * 9 }, (_, i) => Math.sin(i * 0.02));
  await assert.rejects(separate(x, x, run, { cancelled: () => calls >= 1 }), /cancelled/);
  assert.equal(calls, 1);
});

test("the residual is shared by loudness, so the stems add up (as the desktop's demucs.rs)", () => {
  const n = 5000;
  const mix = Float32Array.from({ length: n }, (_, i) => Math.sin(i * 0.05));
  const a = Float32Array.from(mix, (v, i) => (i < n / 2 ? 0.9 * v : 0));
  const b = Float32Array.from(mix, (v, i) => (i >= n / 2 ? 0.9 * v : 0));
  const c = new Float32Array(n);
  shareResidual(mix, [a, b, c], 256);
  for (let i = 0; i < n; i++) assert.ok(Math.abs(a[i] + b[i] + c[i] - mix[i]) < 1e-6, `${i}`);
  assert.ok(Math.abs(a[100] - mix[100]) < 1e-6 && b[100] === 0 && c[100] === 0);
  assert.ok(Math.abs(b[4900] - mix[4900]) < 1e-6 && a[4900] === 0);
  const x = new Float32Array(10), y = new Float32Array(10);
  shareResidual(new Float32Array(10).fill(0.3), [x, y], 4);
  assert.ok([...x, ...y].every((v) => Math.abs(v - 0.15) < 1e-7));
});
