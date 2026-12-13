// Stem separation with Demucs v4 (htdemucs, Hybrid Transformer Demucs: A. Défossez, "Hybrid
// Spectrogram and Waveform Source Separation", 2021, and S. Rouard, F. Massa, A. Défossez,
// "Hybrid Transformers for Music Source Separation", ICASSP 2023), everything around its
// network: what demucs.separate, demucs.apply.apply_model and HTDemucs.forward do outside it,
// ported from Demucs 4.0.1 (MIT licence, Copyright (c) Meta Platforms, Inc. and affiliates,
// https://github.com/facebookresearch/demucs) step for step, so the stems are Demucs's:
//
// 1. the song (48 kHz) is resampled to the model's 44.1 kHz and normalised by its mono mix's
//    mean and standard deviation (separate.py);
// 2. with shifts, it is padded by half a second each side and separated `shifts` times from a
//    random offset each, the results averaged (apply_model's shift trick);
// 3. it is cut into segments of 7.8 s overlapping by `overlap`, each padded with its
//    neighbours' audio to the full segment, and the results overlap-added with triangular
//    weights (apply_model's split);
// 4. for each segment the spectrogram (HTDemucs._spec: reflect padding to a whole number of
//    hops, the STFT, the Nyquist bin and two frames each side dropped) and its complex-as-
//    channels form (_magnitude) go to the network with the segment (time branch); what comes
//    back is turned into audio (_mask, _ispec) and the two branches added;
// 5. the stems are scaled back and resampled to 48 kHz;
// 6. what the four stems miss of the mix (Demucs's stems never add up exactly) is shared out
//    among them in proportion to each one's loudness at that moment (shareResidual), so they
//    always add back up to the recording. The desktop app's separation
//    (engine/crates/ripple-plugin-stems, demucs.rs) is this file in Rust, step for step.
//
// The network itself (tools/models/export_htdemucs.py) runs in ONNX Runtime; `run` is handed
// in, so the tests drive all of this with a stand-in.

import { stft, istft, reflectPad, resample } from './spectral.js';

export const SOURCES = ['drums', 'bass', 'other', 'vocals']; // the model's order
export const MODEL_RATE = 44100;
export const SEGMENT = 343980; // 7.8 s at 44.1 kHz, the length htdemucs was trained on
export const NFFT = 4096;
export const HOP = 1024;

// The quality settings people pick from: Fast is one pass; Best averages two passes from
// shifted starting points (Demucs's --shifts 2), about twice as long and a little cleaner.
export const QUALITY = {
  fast: { shifts: 0, overlap: 0.25 },
  best: { shifts: 2, overlap: 0.25 },
};

// HTDemucs._spec then _magnitude (cac) for one segment ([2][L]): the network's spectrogram
// input as one Float32Array [4][nfft/2][T] (channels L.re, L.im, R.re, R.im) and T.
export function specInput(left, right, nfft = NFFT, hop = HOP) {
  const L = left.length;
  const le = Math.ceil(L / hop);
  const pad = (hop / 2) * 3;
  const bins = nfft / 2;
  const out = new Float32Array(4 * bins * le);
  [left, right].forEach((x, c) => {
    const z = stft(reflectPad(x, pad, pad + le * hop - L), nfft, hop);
    for (let k = 0; k < bins; k++) {
      for (let t = 0; t < le; t++) {
        const from = k * z.frames + t + 2;
        out[((2 * c) * bins + k) * le + t] = z.re[from];
        out[((2 * c + 1) * bins + k) * le + t] = z.im[from];
      }
    }
  });
  return { spec: out, frames: le };
}

// HTDemucs._ispec for one source's channel: from the network's [re][im] planes ([bins][T] each,
// bins = nfft/2, without the Nyquist bin) to `length` samples.
export function ispecChannel(re, im, frames, length, nfft = NFFT, hop = HOP) {
  const bins = nfft / 2 + 1, T = frames + 4;
  const zr = new Float32Array(bins * T), zi = new Float32Array(bins * T);
  for (let k = 0; k < bins - 1; k++) {
    for (let t = 0; t < frames; t++) { zr[k * T + t + 2] = re[k * frames + t]; zi[k * T + t + 2] = im[k * frames + t]; }
  }
  const pad = (hop / 2) * 3;
  const le = hop * Math.ceil(length / hop) + 2 * pad;
  const x = istft(zr, zi, T, nfft, hop, le);
  return x.subarray(pad, pad + length);
}

// One segment through the network: { stems: [S][2] Float32Array(L) }. `run(mix, spec, frames)`
// resolves with { freq: Float32Array [S][4][bins][T], time: Float32Array [S][2][L] }.
export async function separateSegment(left, right, run, { nfft = NFFT, hop = HOP, sources = SOURCES.length } = {}) {
  const L = left.length;
  const { spec, frames } = specInput(left, right, nfft, hop);
  const mix = new Float32Array(2 * L);
  mix.set(left, 0); mix.set(right, L);
  const { freq, time } = await run(mix, spec, frames);
  const bins = nfft / 2, plane = bins * frames;
  const stems = [];
  for (let s = 0; s < sources; s++) {
    const pair = [];
    for (let c = 0; c < 2; c++) {
      const base = (s * 4 + 2 * c) * plane;
      const x = freq ? ispecChannel(freq.subarray(base, base + plane), freq.subarray(base + plane, base + 2 * plane), frames, L, nfft, hop) : new Float32Array(L);
      const t = time.subarray((s * 2 + c) * L, (s * 2 + c + 1) * L);
      const y = new Float32Array(L);
      for (let i = 0; i < L; i++) y[i] = x[i] + t[i];
      pair.push(y);
    }
    stems.push(pair);
  }
  return stems;
}

// apply_model's triangular overlap-add weights for a segment.
export function segmentWeights(segment, power = 1) {
  const w = new Float32Array(segment);
  const half = Math.floor(segment / 2);
  for (let i = 0; i < half; i++) w[i] = i + 1;
  for (let i = half; i < segment; i++) w[i] = segment - i;
  let max = 0;
  for (const v of w) max = Math.max(max, v);
  for (let i = 0; i < segment; i++) w[i] = (w[i] / max) ** power;
  return w;
}

// The segments a stretch of `length` samples is cut into: [{ offset, length }].
export function segmentPlan(length, segment, overlap) {
  const stride = Math.floor((1 - overlap) * segment);
  const out = [];
  for (let o = 0; o < length; o += stride) out.push({ offset: o, length: Math.min(segment, length - o) });
  return out;
}

// TensorChunk.padded: `target` samples of `x` centred on [offset, offset + length), zeros
// beyond x's ends.
export function paddedChunk(x, offset, length, target) {
  const out = new Float32Array(target);
  const start = offset - Math.floor((target - length) / 2);
  const from = Math.max(0, start), to = Math.min(x.length, start + target);
  if (to > from) out.set(x.subarray(from, to), from - start);
  return out;
}

// apply_model with split (no shifts) over [base, base + length) of a signal (left/right): the
// stems ([S][2] Float32Array(length)). `model(l, r)` separates one padded segment.
export async function splitApply(left, right, base, length, model, { segment, overlap, sources, onSegment = () => {} }) {
  const out = Array.from({ length: sources }, () => [new Float32Array(length), new Float32Array(length)]);
  const sum = new Float32Array(length);
  const weight = segmentWeights(segment);
  for (const { offset, length: n } of segmentPlan(length, segment, overlap)) {
    const at = base + offset;
    const l = paddedChunk(left, at, n, segment), r = paddedChunk(right, at, n, segment);
    const stems = await model(l, r);
    const trim = Math.floor((segment - n) / 2);
    for (let s = 0; s < sources; s++) {
      for (let c = 0; c < 2; c++) {
        const y = stems[s][c], o = out[s][c];
        for (let i = 0; i < n; i++) o[offset + i] += weight[i] * y[trim + i];
      }
    }
    for (let i = 0; i < n; i++) sum[offset + i] += weight[i];
    onSegment();
  }
  for (const pair of out) for (const o of pair) for (let i = 0; i < length; i++) o[i] /= sum[i];
  return out;
}

// apply_model (split, with or without shifts) on a whole signal at the model's rate. `offsets`
// are the shifts' random starts (0..rate/2); left out, they are drawn from a seeded generator
// so the same song gives the same stems.
export async function applyModel(left, right, model, { segment = SEGMENT, rate = MODEL_RATE, overlap = 0.25, shifts = 0, offsets = null, sources = SOURCES.length, onSegment } = {}) {
  const length = left.length;
  if (!shifts) return splitApply(left, right, 0, length, model, { segment, overlap, sources, onSegment });
  const maxShift = Math.floor(0.5 * rate);
  const pl = paddedChunk(left, 0, length, length + 2 * maxShift), pr = paddedChunk(right, 0, length, length + 2 * maxShift);
  const out = Array.from({ length: sources }, () => [new Float32Array(length), new Float32Array(length)]);
  const draw = seeded(length);
  for (let k = 0; k < shifts; k++) {
    const offset = offsets ? offsets[k] : Math.floor(draw() * (maxShift + 1));
    const n = length + maxShift - offset;
    const part = await splitApply(pl, pr, offset, n, model, { segment, overlap, sources, onSegment });
    for (let s = 0; s < sources; s++) for (let c = 0; c < 2; c++) {
      const o = out[s][c], y = part[s][c];
      for (let i = 0; i < length; i++) o[i] += y[maxShift - offset + i] / shifts;
    }
  }
  return out;
}

// How many times the network runs for `frames` samples at 48 kHz.
export function runsFor(frames, { shifts = 0, overlap = 0.25 } = {}, segment = SEGMENT) {
  const n = Math.ceil((frames * MODEL_RATE) / 48000);
  if (!shifts) return segmentPlan(n, segment, overlap).length;
  const maxShift = Math.floor(0.5 * MODEL_RATE);
  return shifts * segmentPlan(n + maxShift, segment, overlap).length; // the longest case
}

// A small seeded generator in [0, 1) (mulberry32).
function seeded(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// Shares out what `stems` (Float32Arrays) miss of `mix` (one channel), so they add up to it:
// each sample's residual goes to the stems in proportion to their energy around it (per window
// of `window` samples, the proportions eased linearly from one window's centre to the next, an
// equal share where all are silent). The proportions add to 1 at every sample.
export function shareResidual(mix, stems, window = RESIDUAL_WINDOW) {
  const n = mix.length, S = stems.length;
  if (!n || !S) return;
  const windows = Math.ceil(n / window);
  const share = new Float64Array(windows * S);
  for (let w = 0; w < windows; w++) {
    const a = w * window, b = Math.min(n, (w + 1) * window);
    const e = stems.map((x) => { let t = 0; for (let i = a; i < b; i++) t += x[i] * x[i]; return t; });
    const total = e.reduce((p, q) => p + q, 0);
    for (let k = 0; k < S; k++) share[w * S + k] = total > 1e-20 ? e[k] / total : 1 / S;
  }
  const centre = (w) => w * window + (Math.min(n, (w + 1) * window) - w * window) / 2;
  for (let i = 0; i < n; i++) {
    let residual = mix[i];
    for (const x of stems) residual -= x[i];
    const w = Math.floor(i / window);
    const [w0, w1] = i < centre(w) && w > 0 ? [w - 1, w] : [w, Math.min(w + 1, windows - 1)];
    const c0 = centre(w0), c1 = centre(w1);
    const t = w1 === w0 ? 0 : Math.min(1, Math.max(0, (i - c0) / (c1 - c0)));
    for (let k = 0; k < S; k++) stems[k][i] += residual * (share[w0 * S + k] * (1 - t) + share[w1 * S + k] * t);
  }
}
export const RESIDUAL_WINDOW = 1024;

// The whole separation of a 48 kHz recording: { drums, bass, other, vocals } each
// { left, right } at 48 kHz, as long as the input. `run` is the network (see separateSegment);
// `progress(share)` reports 0..1; `cancelled()` stops between segments (throws 'cancelled').
//
// `keep` [a, b): only those samples of the stems come back (the part asked for, separated with
// the audio around it as context: see contextRange). They still add up to the mix's [a, b).
export async function separate(left, right, run, { quality = 'fast', rate = 48000, progress = () => {}, cancelled = () => false, offsets = null, keep = null } = {}) {
  const q = QUALITY[quality] || QUALITY.fast;
  progress(0);
  const l = resample(left, rate, MODEL_RATE), r = resample(right || left, rate, MODEL_RATE);
  // separate.py: normalise by the mono mix (torch's std is the unbiased one).
  const n = l.length;
  let mean = 0;
  for (let i = 0; i < n; i++) mean += (l[i] + r[i]) / 2;
  mean /= n;
  let v = 0;
  for (let i = 0; i < n; i++) { const d = (l[i] + r[i]) / 2 - mean; v += d * d; }
  const std = Math.sqrt(v / Math.max(1, n - 1));
  const silent = !(std > 1e-8);
  const total = runsFor(left.length, q);
  let done = 0;
  const model = (a, b) => {
    if (cancelled()) throw new Error('cancelled');
    return separateSegment(a, b, run);
  };
  let stems;
  if (silent) {
    stems = SOURCES.map(() => [new Float32Array(n), new Float32Array(n)]);
  } else {
    for (let i = 0; i < n; i++) { l[i] = (l[i] - mean) / std; r[i] = (r[i] - mean) / std; }
    stems = await applyModel(l, r, model, { ...q, offsets, onSegment: () => progress(Math.min(0.99, ++done / total)) });
    for (const pair of stems) for (const x of pair) for (let i = 0; i < n; i++) x[i] = x[i] * std + mean;
  }
  const out = {};
  SOURCES.forEach((name, s) => {
    const a = resample(stems[s][0], MODEL_RATE, rate), b = resample(stems[s][1], MODEL_RATE, rate);
    out[name] = { left: fit(a, left.length), right: fit(b, left.length) };
  });
  shareResidual(left, SOURCES.map((k) => out[k].left));
  shareResidual(right || left, SOURCES.map((k) => out[k].right));
  progress(1);
  return keep ? keepRange(out, keep) : out;
}

// ---- Separating a part of a recording (Live 12.4: the audible part of a clip, or a time
// selection) ----

// The context a part is separated with on each side: one second, so the network hears what
// leads into the part and the stems' edges are as clean as their middles.
export const CONTEXT = 48000;

// What to separate for the part [from, to) of a recording `frames` long: the stretch with its
// context, [start, end), and the part within it, keep = [a, b).
export function contextRange(frames, from, to, pad = CONTEXT) {
  const a = Math.max(0, Math.min(frames, Math.floor(from))), b = Math.max(a, Math.min(frames, Math.ceil(to)));
  const start = Math.max(0, a - pad), end = Math.min(frames, b + pad);
  return { start, end, keep: [a - start, b - start] };
}

// The stems ({ name: { left, right } }) cut to [a, b).
export function keepRange(stems, [a, b]) {
  const out = {};
  for (const [name, s] of Object.entries(stems)) out[name] = { left: s.left.slice(a, b), right: s.right.slice(a, b) };
  return out;
}

// Live 12.4's Merge to Single Track: the stems named in `keys` summed into one { left, right }.
export function mergeStems(stems, keys) {
  const n = stems[keys[0]].left.length;
  const left = new Float32Array(n), right = new Float32Array(n);
  for (const k of keys) {
    const s = stems[k];
    for (let i = 0; i < n; i++) { left[i] += s.left[i]; right[i] += s.right[i]; }
  }
  return { left, right };
}

const fit = (x, n) => (x.length === n ? x : (() => { const y = new Float32Array(n); y.set(x.subarray(0, Math.min(n, x.length))); return y; })());
