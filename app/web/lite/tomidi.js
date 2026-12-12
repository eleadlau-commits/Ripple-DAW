// Convert Melody to MIDI and Convert Drums to MIDI (Live's Convert Audio to MIDI), Ripple's own
// DSP, no model: a monophonic pitch tracker for melodies and a band-wise onset detector for
// drums. Harmony goes through Basic Pitch (basicpitch.js). Pure functions on 48 kHz mono
// Float32Arrays; notes come back in the audio's own seconds: [{ t, d, p, v }].
//
// Melody: YIN (A. de Cheveigné and H. Kawahara, "YIN, a fundamental frequency estimator for
// speech and music", JASA 111(4), 2002): the difference function by FFT autocorrelation, its
// cumulative mean normalisation, the absolute threshold and parabolic interpolation; then
// notes from the pitch track: a run of voiced frames that stays within half a semitone, split
// where the level rises sharply (a new attack on the same pitch).
//
// Drums: spectral flux onset detection (J. P. Bello, L. Daudet, S. Abdallah, C. Duxbury,
// M. Davies and M. B. Sandler, "A Tutorial on Onset Detection in Music Signals", IEEE Trans.
// Speech and Audio Processing 13(5), 2005), in three bands (low for the kick, middle for the
// snare, high for the hi-hats, as in O. Gillet and G. Richard, "Automatic transcription of drum
// loops", ICASSP 2004), each peak-picked against a moving median, then classified by which
// bands rose together.

import { realFft, resample, hann } from './spectral.js';

export const KICK = 36, SNARE = 38, HAT = 42; // C1, D1, F#1: the Drum Rack's pads (Live's too)

const mono = (left, right) => (right && right !== left ? Float32Array.from(left, (v, i) => (v + right[i]) / 2) : left);

// ---- Melody ----

const YIN_RATE = 16000;
const YIN_W = 512; // integration window, samples at 16 kHz (32 ms)
const YIN_HOP = 160; // 10 ms
const TAU_MIN = 16000 / 1500; // 1.5 kHz at the top
const TAU_MAX = Math.ceil(16000 / 55); // A1 at the bottom

// The pitch track of mono audio at 16 kHz: { f0: Float32Array (Hz, 0 unvoiced), rms, hop (s) }.
export function pitchTrack(x, { threshold = 0.15, gate = 0.01 } = {}) {
  const n = 1 << Math.ceil(Math.log2(YIN_W + TAU_MAX + YIN_W));
  const fft = realFft(n);
  const frames = Math.max(0, Math.floor((x.length - YIN_W - TAU_MAX) / YIN_HOP) + 1);
  const f0 = new Float32Array(frames), rms = new Float32Array(frames);
  const a = new Float64Array(n), b = new Float64Array(n);
  const ar = new Float64Array(n / 2 + 1), ai = new Float64Array(n / 2 + 1), br = new Float64Array(n / 2 + 1), bi = new Float64Array(n / 2 + 1);
  const corr = new Float64Array(n);
  const d = new Float64Array(TAU_MAX + 1);
  // Running sums of squares, for the energy terms of the difference function.
  const sq = new Float64Array(x.length + 1);
  for (let i = 0; i < x.length; i++) sq[i + 1] = sq[i] + x[i] * x[i];
  for (let f = 0; f < frames; f++) {
    const t = f * YIN_HOP;
    a.fill(0); b.fill(0);
    for (let i = 0; i < YIN_W; i++) a[i] = x[t + i];
    for (let i = 0; i < YIN_W + TAU_MAX; i++) b[i] = x[t + i];
    fft.forward(a, ar, ai);
    fft.forward(b, br, bi);
    // Cross-correlation r(tau) = sum_j a[j] b[j + tau]: conj(A) B.
    for (let k = 0; k <= n / 2; k++) { const re = ar[k] * br[k] + ai[k] * bi[k], im = ar[k] * bi[k] - ai[k] * br[k]; ar[k] = re; ai[k] = im; }
    fft.inverse(ar, ai, corr);
    const e0 = sq[t + YIN_W] - sq[t];
    rms[f] = Math.sqrt(e0 / YIN_W);
    let run = 0;
    d[0] = 1;
    let best = -1;
    for (let tau = 1; tau <= TAU_MAX; tau++) {
      const et = sq[t + tau + YIN_W] - sq[t + tau];
      const diff = e0 + et - 2 * corr[tau];
      run += diff;
      d[tau] = run > 0 ? (diff * tau) / run : 1;
    }
    if (rms[f] < gate) continue;
    for (let tau = Math.ceil(TAU_MIN); tau < TAU_MAX; tau++) {
      if (d[tau] < threshold) {
        while (tau + 1 < TAU_MAX && d[tau + 1] < d[tau]) tau++;
        best = tau;
        break;
      }
    }
    if (best < 0) continue;
    const s0 = d[best - 1], s1 = d[best], s2 = d[best + 1];
    const den = s0 + s2 - 2 * s1;
    const shift = Math.abs(den) > 1e-12 ? (s0 - s2) / (2 * den) : 0;
    f0[f] = YIN_RATE / (best + Math.max(-1, Math.min(1, shift)));
  }
  return { f0, rms, hop: YIN_HOP / YIN_RATE, offset: YIN_W / 2 / YIN_RATE };
}

const midiOf = (hz) => 69 + 12 * Math.log2(hz / 440);

// Notes from a pitch track: [{ t, d, p, v }].
export function melodyNotes({ f0, rms, hop, offset }, { minNote = 0.06, attack = 2.2 } = {}) {
  const n = f0.length;
  // A median of five frames takes out single-frame octave slips.
  const pitch = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    if (!f0[i]) continue;
    const near = [];
    for (let j = Math.max(0, i - 2); j <= Math.min(n - 1, i + 2); j++) if (f0[j]) near.push(midiOf(f0[j]));
    near.sort((a, b) => a - b);
    pitch[i] = near[near.length >> 1];
  }
  let peak = 0;
  for (const v of rms) peak = Math.max(peak, v);
  const notes = [];
  let start = -1, sum = 0, count = 0, level = 0;
  const close = (end) => {
    if (start >= 0 && (end - start) * hop >= minNote) {
      const p = Math.round(sum / count);
      notes.push({ t: start * hop + offset, d: (end - start) * hop, p, v: Math.max(20, Math.min(127, Math.round(40 + 87 * Math.sqrt(level / (peak || 1))))) });
    }
    start = -1; sum = 0; count = 0; level = 0;
  };
  for (let i = 0; i < n; i++) {
    if (!pitch[i]) { close(i); continue; }
    if (start >= 0) {
      const now = sum / count;
      const rises = i >= 2 && rms[i] > attack * Math.max(1e-6, Math.min(rms[i - 1], rms[i - 2]));
      // A step of more than half a semitone held for two frames, or a fresh attack, starts a note.
      const away = Math.abs(pitch[i] - now) > 0.6 && (i + 1 >= n || !pitch[i + 1] || Math.abs(pitch[i + 1] - now) > 0.6);
      if (away || rises) close(i);
    }
    if (start < 0) start = i;
    sum += pitch[i]; count++; level = Math.max(level, rms[i]);
  }
  close(n);
  return notes;
}

// Melody of 48 kHz audio: [{ t, d, p, v }] in seconds.
export function melodyToNotes(left, right = null, opts = {}) {
  const x = resample(mono(left, right), 48000, YIN_RATE);
  return melodyNotes(pitchTrack(x, opts), opts);
}

// ---- Drums ----

const DRUM_N = 2048, DRUM_HOP = 256; // 43 ms frames (23 Hz apart, so the kick's band is its own) every 5.3 ms at 48 kHz
const BANDS = [[30, 110], [180, 3000], [6000, 18000]]; // kick, snare, hats (Hz)
// The least share of the loudest band's energy a band needs before any hit is found in it.
// Each band's flux is normalised by its own loudest hits, so a band with almost nothing in it
// (a kick's leakage into the snare and hat bands) would otherwise reach 1.0 on that leakage.
// Measured on the kit's sounds (tomidi.test.mjs): a kick alone leaves 0.009 of its energy in the
// snare band and 0.0005 in the hat band; a real snare under a loud kick has 0.035 or more, quiet
// closed hats 0.0065 or more; a snare's or hat's leakage into the kick band is under 0.006.
export const BAND_FLOOR = [0.02, 0.02, 0.002];
// A snare hit must also stand above the kick's own leakage into the snare band at that frame
// (M21 referee bug 2: the demo's Kick leaves 0.0208 of its energy in the snare band, just over
// the floor, and gave 7 snares). The leakage is measured on the audio's own kick hits: the snare
// band's flux over the kick band's at each, their median (a kick that lands with a snare has a
// larger share, so the median stays on the kicks alone while fewer than half carry one).
// Measured (tomidi.test.mjs): a kick's leakage frames read 0.033-0.057 of the kick band (the
// kit's kick 0.049, the demo's Kick 0.038-0.040); a snare at 0.7 of a full kick on the same step
// reads 0.097, twice the leakage; a snare alone 1.3 or more.
export const LEAK_QUANTILE = 0.5, LEAK_MARGIN = 1.3;

// The kick band's leakage into the snare band: the snare band's flux over the kick band's at the
// kick hits, their `LEAK_QUANTILE`; 0 without kick hits. `raw(k, i)` is band k's flux near i.
export function kickLeak(kicks, raw) {
  const r = kicks.map(([i]) => raw(1, i) / Math.max(1e-12, raw(0, i))).sort((a, b) => a - b);
  return r.length ? r[Math.floor(LEAK_QUANTILE * (r.length - 1))] : 0;
}

// Each band's onset strength per frame: half-wave rectified flux of the log magnitude.
export function bandFlux(x, rate = 48000) {
  const frames = Math.max(0, Math.floor((x.length - DRUM_N) / DRUM_HOP) + 1);
  const fft = realFft(DRUM_N), w = hann(DRUM_N);
  const buf = new Float64Array(DRUM_N), re = new Float64Array(DRUM_N / 2 + 1), im = new Float64Array(DRUM_N / 2 + 1);
  const bins = BANDS.map(([lo, hi]) => [Math.max(1, Math.round((lo * DRUM_N) / rate)), Math.min(DRUM_N / 2, Math.round((hi * DRUM_N) / rate))]);
  const prev = new Float64Array(DRUM_N / 2 + 1);
  const flux = BANDS.map(() => new Float32Array(frames));
  const energy = BANDS.map(() => 0); // each band's power, summed over its bins and the frames
  for (let f = 0; f < frames; f++) {
    for (let i = 0; i < DRUM_N; i++) buf[i] = x[f * DRUM_HOP + i] * w[i];
    fft.forward(buf, re, im);
    bins.forEach(([a, b], k) => {
      let s = 0;
      for (let j = a; j <= b; j++) {
        const m = Math.hypot(re[j], im[j]);
        energy[k] += m * m;
        const rise = m - prev[j];
        if (rise > 0 && f > 0) s += rise;
      }
      flux[k][f] = s / (b - a + 1);
    });
    for (let j = 0; j <= DRUM_N / 2; j++) prev[j] = Math.hypot(re[j], im[j]);
  }
  return { flux, energy, hop: DRUM_HOP / rate, frames };
}

// Peaks of an onset function: local maxima above a moving median plus `delta` of its 99th
// percentile, at least `gap` frames apart. [[frame, strength]].
export function pickPeaks(o, { delta = 0.2, gap = 10, span = 24 } = {}) {
  const sorted = Float32Array.from(o).sort();
  const top = sorted[Math.floor(0.99 * (sorted.length - 1))] || 0;
  if (!(top > 0)) return [];
  const out = [];
  let last = -Infinity;
  const win = [];
  for (let i = 1; i < o.length - 1; i++) {
    if (!(o[i] >= o[i - 1] && o[i] > o[i + 1])) continue;
    win.length = 0;
    for (let j = Math.max(0, i - span); j <= Math.min(o.length - 1, i + span); j++) win.push(o[j]);
    win.sort((a, b) => a - b);
    const med = win[win.length >> 1];
    if (o[i] < med + delta * top) continue;
    if (i - last < gap) { if (o[i] > out.at(-1)[1]) out[out.length - 1] = [i, o[i]]; last = i; continue; }
    out.push([i, o[i]]);
    last = i;
  }
  // Where the rise began: back along the peak's slope to half its height (a long window smears
  // the peak late when a hit lands on another's tail).
  return out.map(([i, v]) => {
    let j = i;
    while (j > 0 && i - j < 8 && o[j - 1] >= 0.5 * v && o[j - 1] <= o[j]) j--;
    return [j, v / top];
  });
}

// Drum hits of 48 kHz audio: [{ t, d, p, v }] on the kick, snare and hi-hat pads.
export function drumsToNotes(left, right = null, rate = 48000) {
  const x = mono(left, right);
  const { flux, energy, hop } = bandFlux(x, rate);
  // A band too quiet against the loudest has no hits of its own (bug 5 of the M20 referee: a
  // kick alone gave snares and hats).
  const loudest = Math.max(...energy);
  const heard = energy.map((e, k) => loudest > 0 && e >= BAND_FLOOR[k] * loudest);
  const peaks = flux.map((o, k) => (heard[k] ? pickPeaks(o) : []));
  const norm = flux.map((o) => { const s = Float32Array.from(o).sort(); return s[Math.floor(0.99 * (s.length - 1))] || 1; });
  const raw = (k, i) => { let m = 0; for (let j = Math.max(0, i - 2); j <= Math.min(flux[k].length - 1, i + 2); j++) m = Math.max(m, flux[k][j]); return m; };
  const rel = (k, i) => raw(k, i) / norm[k];
  const leak = kickLeak(peaks[0], raw);
  // A band that isn't heard has no hits to mistake another band's for; its shape still shows a
  // kick's click (`rel`), which is how a kick's top is told from a hat.
  const at = (k, i) => (heard[k] ? rel(k, i) : 0);
  const notes = [];
  const pitches = [KICK, SNARE, HAT];
  peaks.forEach((list, k) => {
    for (let [i, v] of list) {
      // A kick's click reaches the upper bands and a snare's body the lowest: a hit in a band
      // counts when that band rose as much, relative to its own hits, as the band below.
      if (k === 1 && at(0, i) > 0.9 * at(1, i)) continue; // a kick's click
      if (k === 1 && raw(1, i) < LEAK_MARGIN * leak * raw(0, i)) continue; // only the kick's leakage
      if (k === 2 && rel(1, i) > 1.6 * at(2, i)) continue; // a snare's or kick's top
      if (k === 0 && at(1, i) > 2.5 * at(0, i)) continue; // a snare's low end
      // A kick's low end swells in a little after its click: its time is the click's.
      if (k === 0) {
        const m = flux[1];
        for (let j = Math.max(1, i - 6); j < i; j++) if (m[j] >= m[j - 1] && m[j] > m[j + 1] && m[j] >= 0.3 * norm[1]) { i = j; break; }
      }
      notes.push({ t: i * hop + (DRUM_N / 2 + DRUM_HOP) / rate, d: 0.1, p: pitches[k], v: Math.max(20, Math.min(127, Math.round(30 + 97 * Math.min(1, v)))) });
    }
  });
  return notes.sort((a, b) => a.t - b.t || a.p - b.p);
}
