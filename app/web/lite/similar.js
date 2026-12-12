// Similar sounds and sound-type tags (Live 12's Similar Sample Search and its auto tags), as
// plain functions so Node tests them: node --test app/web/lite/similar.test.mjs
//
// analyse(): a sound's features, the same whatever its sample rate (it is resampled to 32 kHz
// first, every window and band is in seconds and hertz): 13 MFCC means and deviations (a 40-band
// mel filterbank, log energies, DCT-II, as in S. Davis and P. Mermelstein, "Comparison of
// parametric representations for monosyllabic word recognition", IEEE Trans. ASSP 28(4), 1980),
// spectral centroid and flatness (geometric over arithmetic mean of the power spectrum), the
// onset rate (spectral flux in the three drums-to-MIDI bands, tomidi.js), its length, loudness
// (RMS dB of the part that sounds), the bands' shares of its energy, its attack time, and how
// much of it is voiced and how its pitch glides (YIN, tomidi.js pitchTrack), which tells a voice.
// It runs in the ML worker (ml-worker.js, message type 'features'); the browser keeps the
// records in the library (library.js store 'features').
//
// soundTags(): kick, snare, hat, perc, drums, bass, pad, lead, vocal, loop, one-shot from them.
//
// createIndex(): "Show similar": every record standardised (each dimension by the set's own mean
// and spread, each group weighted), unit length, in one flat Float32Array; a query is a pass of
// dot products (cosine similarity) with a running top k. 10,000 items take about a millisecond,
// so there is no approximate structure to keep up to date.
//
// Presets and MIDI clips have no audio to analyse: presetVector() flattens a preset's settings
// and midiVector() describes a clip's notes; similarPresets() mixes the settings' cosine within
// a kind with the character tags shared across kinds (presets.js presetCharacter).

import { realFft, resample, hann } from './spectral.js';
import { bandFlux, pickPeaks, pitchTrack } from './tomidi.js';

export const FEATURE_VERSION = 1;
export const RATE = 32000; // analysis rate (Hz)
const N = 1024, HOP = 512; // 32 ms windows every 16 ms
const MELS = 40, MFCC = 13, F_LO = 30, F_HI = 15000;
export const MAX_SECONDS = 30; // longer sounds are judged on their first 30 s
// The vector's dimensions, in order.
export const DIMS = [
  ...Array.from({ length: MFCC }, (_, i) => `mfcc${i}`),
  ...Array.from({ length: MFCC }, (_, i) => `mfccSd${i}`),
  'centroid', 'flatness', 'onsetRate', 'length', 'loudness', 'low', 'mid', 'high',
];
// Each group's weight in the distance: the timbre (MFCC means) counts most.
const WEIGHTS = Float32Array.from(DIMS, (d) => (d.startsWith('mfccSd') ? 0.55 : d.startsWith('mfcc') ? (d === 'mfcc0' ? 0.6 : 1) : d === 'length' || d === 'onsetRate' ? 1.4 : 1.1));

const mono = (left, right) => (right && right !== left ? Float32Array.from(left, (v, i) => (v + right[i]) / 2) : Float32Array.from(left));
const hzToMel = (f) => 2595 * Math.log10(1 + f / 700);
const melToHz = (m) => 700 * (10 ** (m / 2595) - 1);

let bank = null; // [{ lo, hi, w: Float64Array }] the mel filters over the FFT's bins
let dct = null;
function plans() {
  if (bank) return;
  const lo = hzToMel(F_LO), hi = hzToMel(F_HI);
  const edges = Array.from({ length: MELS + 2 }, (_, i) => melToHz(lo + ((hi - lo) * i) / (MELS + 1)));
  const binHz = RATE / N;
  bank = [];
  for (let m = 0; m < MELS; m++) {
    const [a, c, b] = [edges[m], edges[m + 1], edges[m + 2]];
    const first = Math.max(1, Math.floor(a / binHz)), last = Math.min(N / 2, Math.ceil(b / binHz));
    const w = new Float64Array(last - first + 1);
    for (let k = first; k <= last; k++) {
      const f = k * binHz;
      w[k - first] = f <= a || f >= b ? 0 : f <= c ? (f - a) / (c - a) : (b - f) / (b - c);
    }
    bank.push({ first, w });
  }
  dct = new Float64Array(MFCC * MELS);
  for (let i = 0; i < MFCC; i++) for (let m = 0; m < MELS; m++) dct[i * MELS + m] = Math.cos((Math.PI * i * (m + 0.5)) / MELS) * Math.sqrt((i ? 2 : 1) / MELS);
}

// A sound's features: { v, f: [DIMS], seconds, onsets, attack, decay, steady, voiced, glide, centroid, flatness }
// (f holds the raw values; embed() makes them comparable). left/right Float32Arrays at `rate`.
export function analyse(left, right = null, rate = 48000) {
  plans();
  let x = mono(left, right);
  if (x.length > MAX_SECONDS * rate) x = x.subarray(0, Math.round(MAX_SECONDS * rate));
  x = rate === RATE ? Float32Array.from(x) : resample(x, rate, RATE);
  // Trimmed to where it sounds: from the first sample within 60 dB of its peak to the last.
  let peak = 0;
  for (const v of x) peak = Math.max(peak, Math.abs(v));
  const blank = { v: FEATURE_VERSION, f: DIMS.map(() => 0), seconds: 0, onsets: 0, attack: 0, decay: 0, steady: 1, voiced: 0, glide: 0, centroid: 0, flatness: 1, silent: true };
  if (!(peak > 1e-6)) return blank;
  const floor = peak * 1e-3;
  let a = 0, b = x.length - 1;
  while (a < b && Math.abs(x[a]) < floor) a++;
  while (b > a && Math.abs(x[b]) < floor) b--;
  x = x.subarray(a, b + 1);
  const seconds = x.length / RATE;

  // Frames of the trimmed sound (padded so even a short one has a frame).
  const frames = Math.max(1, Math.ceil(x.length / HOP));
  const fft = realFft(N), w = hann(N);
  const buf = new Float64Array(N), re = new Float64Array(N / 2 + 1), im = new Float64Array(N / 2 + 1);
  const pow = new Float64Array(N / 2 + 1);
  const mf = new Float64Array(frames * MFCC), energy = new Float64Array(frames), cent = new Float64Array(frames), flat = new Float64Array(frames);
  const logMel = new Float64Array(MELS);
  const kLo = Math.ceil(50 / (RATE / N)), kHi = Math.floor(F_HI / (RATE / N));
  for (let f = 0; f < frames; f++) {
    const at = f * HOP - N / 2;
    for (let i = 0; i < N; i++) { const j = at + i; buf[i] = j >= 0 && j < x.length ? x[j] * w[i] : 0; }
    fft.forward(buf, re, im);
    let e = 0, num = 0, logSum = 0;
    for (let k = 0; k <= N / 2; k++) pow[k] = re[k] * re[k] + im[k] * im[k];
    for (let k = kLo; k <= kHi; k++) { e += pow[k]; num += pow[k] * k; logSum += Math.log(pow[k] + 1e-12); }
    energy[f] = e;
    cent[f] = e > 0 ? (num / e) * (RATE / N) : 0;
    flat[f] = e > 0 ? Math.exp(logSum / (kHi - kLo + 1)) / (e / (kHi - kLo + 1)) : 1;
    // Each band's log energy, floored 80 dB under the frame's: what is quieter than that is
    // the resampler's and the window's leakage, which differs with the source's rate.
    const fl = e * 1e-8 + 1e-12;
    for (let m = 0; m < MELS; m++) {
      const { first, w: fw } = bank[m];
      let s = 0;
      for (let k = 0; k < fw.length; k++) s += fw[k] * pow[first + k];
      logMel[m] = Math.log(Math.max(s, fl));
    }
    for (let i = 0; i < MFCC; i++) {
      let s = 0;
      for (let m = 0; m < MELS; m++) s += dct[i * MELS + m] * logMel[m];
      mf[f * MFCC + i] = s;
    }
  }
  // The frames that sound (within 50 dB of the loudest), weighted by nothing: each counts once.
  let top = 0;
  for (const e of energy) top = Math.max(top, e);
  const on = [];
  for (let f = 0; f < frames; f++) if (energy[f] >= top * 1e-5) on.push(f);
  const mean = new Float64Array(MFCC), sd = new Float64Array(MFCC);
  for (const f of on) for (let i = 0; i < MFCC; i++) mean[i] += mf[f * MFCC + i] / on.length;
  for (const f of on) for (let i = 0; i < MFCC; i++) sd[i] += (mf[f * MFCC + i] - mean[i]) ** 2 / on.length;
  let eSum = 0, cSum = 0, fSum = 0;
  for (const f of on) { eSum += energy[f]; cSum += cent[f] * energy[f]; fSum += flat[f]; }
  const centroid = eSum > 0 ? cSum / eSum : 0;
  const flatness = on.length ? fSum / on.length : 1;
  // Loudness: the RMS of the frames that sound, in dB (a full-scale sine is -3).
  let sq = 0, cnt = 0;
  for (const f of on) for (let j = f * HOP; j < Math.min(x.length, (f + 1) * HOP); j++) { sq += x[j] * x[j]; cnt++; }
  const loudness = 10 * Math.log10(sq / Math.max(1, cnt) + 1e-12);
  // Attack: from the start until it first reaches half its loudest frame's energy; decay:
  // from there until it falls 20 dB below that (to its end if it never does).
  let rise = 0;
  while (rise < frames - 1 && energy[rise] < 0.5 * top) rise++;
  let fall = rise;
  while (fall < frames - 1 && energy[fall] >= 0.01 * top) fall++;
  const attack = (rise * HOP) / RATE, decay = ((fall - rise) * HOP) / RATE;
  // How steady it is once it has risen: the quiet frames' energy over the loud ones' (10th and
  // 90th percentiles). A held pad stays near 1; a loop falls between its hits.
  const after = Array.from(energy.subarray(rise)).sort((p, q) => p - q);
  const steady = after.length > 4 ? after[Math.floor(0.1 * (after.length - 1))] / (after[Math.floor(0.9 * (after.length - 1))] || 1) : 1;

  // Onsets and the bands' shares: the drums-to-MIDI bands (tomidi.js), with silence either
  // side so the first hit rises from nothing.
  const pad = new Float32Array(x.length + 4096);
  pad.set(x, 2048);
  const { flux, energy: bandE } = bandFlux(pad, RATE);
  const tot = bandE.reduce((s, v) => s + v, 0) || 1;
  const sum = new Float32Array(flux[0].length);
  flux.forEach((o) => { let m = 0; for (const v of o) m = Math.max(m, v); if (m > 0) for (let i = 0; i < o.length; i++) sum[i] += o[i] / m; });
  const onsets = Math.max(1, pickPeaks(sum, { delta: 0.25, gap: 12 }).length);
  const onsetRate = onsets / Math.max(0.25, seconds);

  // Voicing and glide: a voice is mostly voiced and its pitch moves between frames by more than
  // an instrument's held note does, and by less than a jump to another note.
  const v16 = resample(x.length > 20 * RATE ? x.subarray(0, 20 * RATE) : x, RATE, 16000);
  let voiced = 0, glide = 0;
  if (v16.length > 1600) {
    const { f0, rms } = pitchTrack(v16);
    let loud = 0, vo = 0, moves = 0, steps = 0;
    let maxR = 0;
    for (const r of rms) maxR = Math.max(maxR, r);
    for (let i = 0; i < f0.length; i++) {
      if (rms[i] < maxR * 0.05) continue;
      loud++;
      if (f0[i] > 0) {
        vo++;
        if (i > 0 && f0[i - 1] > 0) {
          const st = Math.abs(12 * Math.log2(f0[i] / f0[i - 1]));
          if (st < 1) { moves += st; steps++; }
        }
      }
    }
    voiced = loud ? vo / loud : 0;
    glide = steps ? moves / steps : 0;
  }

  const f = [
    ...mean, ...Array.from(sd, Math.sqrt),
    centroid, flatness, onsetRate, seconds, loudness, bandE[0] / tot, bandE[1] / tot, bandE[2] / tot,
  ];
  const r4 = (v) => Math.round(v * 1e4) / 1e4;
  return { v: FEATURE_VERSION, f: f.map(r4), seconds: r4(seconds), onsets, attack: r4(attack), decay: r4(decay), steady: r4(steady), voiced: r4(voiced), glide: r4(glide), centroid: r4(centroid), flatness: r4(flatness) };
}

// The raw features made comparable: logs of what spans decades, shares as they are.
export function embed(rec) {
  const f = rec.f;
  const out = new Float32Array(DIMS.length);
  for (let i = 0; i < 2 * MFCC; i++) out[i] = f[i];
  const c = 2 * MFCC;
  out[c] = Math.log2(Math.max(20, f[c]) / 1000) * 4; // centroid, octaves around 1 kHz
  out[c + 1] = Math.log10(Math.max(1e-4, f[c + 1])) * 3; // flatness
  out[c + 2] = Math.log2(1 + f[c + 2]) * 3; // onsets a second
  out[c + 3] = Math.log2(0.05 + f[c + 3]) * 3; // length
  out[c + 4] = f[c + 4] / 4; // loudness, dB
  for (let i = c + 5; i < DIMS.length; i++) out[i] = f[i] * 8; // band shares
  return out;
}

// ---- Sound-type tags ----

export const SOUND_TYPES = ['kick', 'snare', 'hat', 'perc', 'drums', 'bass', 'pad', 'lead', 'vocal'];
export const FORMS = ['loop', 'one-shot'];

// The tags a sound's features earn: one type (or none, when it is none of them) and its form.
export function soundTags(rec) {
  if (!rec || rec.silent || !rec.f) return [];
  const c = 2 * MFCC;
  const [centroid, flatness, , seconds] = [rec.f[c], rec.f[c + 1], rec.f[c + 2], rec.f[c + 3]];
  const [low, mid, high] = [rec.f[c + 5], rec.f[c + 6], rec.f[c + 7]];
  const loop = seconds >= 1.2 && rec.onsets >= 3 && rec.steady < 0.25;
  const tags = [loop ? 'loop' : 'one-shot'];
  const percussive = rec.attack < 0.05;
  const noisy = flatness > 0.08;
  if (rec.voiced > 0.45 && rec.glide > 0.06 && centroid > 250 && centroid < 5000 && !(loop && noisy)) tags.push('vocal');
  else if (loop) tags.push(noisy || high > 0.1 ? 'drums' : low > 0.5 || centroid < 300 ? 'bass' : 'lead');
  // A drum: it starts at once and is noise, or its pitch falls (a kick's, a tom's), or it dies
  // within 0.7 s; a held note (a bass, a lead) is none of these.
  else if (percussive && seconds < 2.5 && (noisy || rec.decay < 0.7 || (rec.glide > 0.05 && rec.decay < 1.2))) {
    if (low > 0.55 && centroid < 900) tags.push('kick');
    else if (high > 0.8) tags.push('hat');
    else if (noisy && mid > 0.3) tags.push('snare');
    else tags.push('perc');
  } else if (low > 0.5 || centroid < 350) tags.push('bass');
  else if (rec.attack > 0.12 && seconds > 1.2) tags.push('pad');
  else tags.push('lead');
  return tags;
}

// ---- The index ----

// A cosine-similarity index over records: entries [{ key, vec: Float32Array }] (embed()ed, or
// any vectors of one length). Standardised by the set's own statistics, so the dimensions count
// by the weights, not their units; then unit length.
export function createIndex(entries, { weights = null } = {}) {
  const n = entries.length, d = n ? entries[0].vec.length : 0;
  const keys = entries.map((e) => e.key);
  const at = new Map(keys.map((k, i) => [k, i]));
  const mean = new Float64Array(d), sd = new Float64Array(d);
  for (const e of entries) for (let j = 0; j < d; j++) mean[j] += e.vec[j] / n;
  for (const e of entries) for (let j = 0; j < d; j++) sd[j] += (e.vec[j] - mean[j]) ** 2 / n;
  const w = weights || (d === DIMS.length ? WEIGHTS : null);
  const scale = Float64Array.from(sd, (v, j) => (w ? w[j] : 1) / Math.max(Math.sqrt(v), 0.05));
  const mat = new Float32Array(n * d);
  const unit = (vec, out, o) => {
    let s = 0;
    for (let j = 0; j < d; j++) { const z = (vec[j] - mean[j]) * scale[j]; out[o + j] = z; s += z * z; }
    const inv = s > 0 ? 1 / Math.sqrt(s) : 0;
    for (let j = 0; j < d; j++) out[o + j] *= inv;
  };
  entries.forEach((e, i) => unit(e.vec, mat, i * d));
  const q = new Float32Array(d);
  return {
    size: n,
    keys,
    has: (k) => at.has(k),
    // The k nearest to `key` (or to a vector), best first: [{ key, score }] (cosine, -1 to 1),
    // without the item itself; `keep(key)` narrows the candidates.
    nearest(of, k = 50, keep = null) {
      const self = typeof of === 'string' ? at.get(of) : -1;
      if (typeof of === 'string') { if (self == null) return []; q.set(mat.subarray(self * d, self * d + d)); } else unit(of, q, 0);
      const best = []; // [score, i], sorted high to low, at most k
      for (let i = 0; i < n; i++) {
        if (i === self) continue;
        let s = 0;
        const o = i * d;
        for (let j = 0; j < d; j++) s += mat[o + j] * q[j];
        if (best.length === k && s <= best[k - 1][0]) continue;
        if (keep && !keep(keys[i])) continue;
        let p = best.length < k ? best.length : k - 1;
        if (best.length < k) best.push(null);
        while (p > 0 && best[p - 1][0] < s) { best[p] = best[p - 1]; p--; }
        best[p] = [s, i];
      }
      return best.map(([score, i]) => ({ key: keys[i], score }));
    },
  };
}

// ---- Presets and MIDI clips ----

// A preset's settings as named numbers: each number (signed log, so hertz and shares count
// alike), each switch 0 or 1, each choice ('saw') a 1 under its own name. Ids and samples skip.
export function presetVector(settings) {
  const out = new Map();
  const walk = (x, path) => {
    if (x == null) return;
    if (typeof x === 'number') { if (Number.isFinite(x)) out.set(path, Math.sign(x) * Math.log1p(Math.abs(x))); return; }
    if (typeof x === 'boolean') { out.set(path, x ? 1 : 0); return; }
    if (typeof x === 'string') { if (x.length < 24 && !/^(m-|id|pad-)/.test(x) && !/id$/i.test(path)) out.set(`${path}=${x}`, 1); return; }
    if (Array.isArray(x)) { x.slice(0, 32).forEach((v, i) => walk(v, `${path}.${i}`)); return; }
    if (typeof x === 'object') for (const k of Object.keys(x).sort()) if (k !== 'id' && k !== 'media' && k !== 'samples' && k !== 'name') walk(x[k], path ? `${path}.${k}` : k);
  };
  walk(settings, '');
  return out;
}

const jaccard = (a, b) => {
  if (!a.length && !b.length) return 0;
  const s = new Set(a);
  let both = 0;
  for (const t of new Set(b)) if (s.has(t)) both++;
  return both / (s.size + new Set(b).size - both);
};

// The presets most like `query` among `all` ([{ key, kind, settings, tags }]): within its kind
// by the settings' cosine (standardised over that kind's presets), and across kinds by the
// character tags they share. [{ key, score }] best first.
export function similarPresets(query, all, k = 50) {
  const same = all.filter((p) => p.kind === query.kind);
  const vecs = new Map(same.map((p) => [p.key, presetVector(p.settings)]));
  const names = [...new Set([...vecs.values()].flatMap((m) => [...m.keys()]))];
  const entries = same.map((p) => ({ key: p.key, vec: Float32Array.from(names, (nm) => vecs.get(p.key).get(nm) ?? 0) }));
  const idx = entries.length > 1 ? createIndex(entries) : null;
  const cos = new Map((idx?.nearest(query.key, entries.length) || []).map((r) => [r.key, r.score]));
  const out = [];
  for (const p of all) {
    if (p.key === query.key) continue;
    const t = jaccard(query.tags || [], p.tags || []);
    const s = p.kind === query.kind ? 0.55 + 0.25 * (cos.get(p.key) ?? 0) + 0.2 * t : 0.5 * t;
    if (s > 0) out.push({ key: p.key, score: s });
  }
  return out.sort((a, b) => b.score - a.score).slice(0, k);
}

// A MIDI clip as numbers: its pitch classes (shares), mean pitch and spread, notes a beat,
// mean length (beats, log), mean velocity and how many notes sound at once.
export function midiVector(notes, loop = 4) {
  const v = new Float32Array(18);
  if (!notes?.length) return v;
  let sum = 0, len = 0, vel = 0;
  for (const n of notes) { v[((n.p % 12) + 12) % 12] += 1 / notes.length; sum += n.p; len += n.d; vel += n.v ?? 100; }
  const mean = sum / notes.length;
  let sp = 0;
  for (const n of notes) sp += (n.p - mean) ** 2;
  const starts = new Set(notes.map((n) => Math.round(n.t * 48)));
  v[12] = mean / 12;
  v[13] = Math.sqrt(sp / notes.length) / 6;
  v[14] = Math.log2(1 + notes.length / Math.max(1, loop)) * 2;
  v[15] = Math.log2(0.02 + len / notes.length);
  v[16] = vel / notes.length / 64;
  v[17] = notes.length / starts.size;
  return v;
}
