// The round three devices' pictures as numbers (devices3.js draws them): each mirrors the
// engine's arithmetic (autopan.rs, beatrepeat.rs, amp.rs, corpus.rs, spectral.rs), so a card
// shows what it will sound like. Pure functions; node --test app/web/lite/fx3curves.test.mjs

import { lfoAt } from './eqcurve.js';

const FS = 48000;

// ---- Auto Pan ----

// The wave pushed towards a square (autopan.rs pushed).
export function pushed(w, push) {
  if (push <= 0) return w;
  const k = 1 + 24 * push * push;
  return Math.tanh(k * w) / Math.tanh(k);
}
// One side's level for a wave value w and an amount, along the sine law (autopan.rs side_gain).
export const sideGain = (w, amount) => Math.sin((Math.PI / 2) * (1 - amount * 0.5 * (1 - w)));
// Both sides' levels at a phase (cycles) of the LFO.
export function autoPanGains(s, phase) {
  const base = phase + s.offset / 360;
  return [base, base + s.phase / 360].map((p) => {
    const w = pushed(lfoAt(s.shape, p), s.push);
    return sideGain(s.invert ? -w : w, s.amount);
  });
}

// ---- Beat Repeat ----

// What one trigger plays, in beats from the trigger: slices { at, len, gain, semis } over the
// gate (beatrepeat.rs: the first slice is the sound itself; variation is drawn as none).
export function repeatSlices(s) {
  const gate = s.gate / 4;
  const out = [];
  for (let k = 0, at = 0; at < gate - 1e-9 && k < 256; k++, at += s.grid) {
    const semis = k === 0 ? 0 : Math.max(-48, s.pitch - 3 * s.pitchDecay * (k - 1));
    out.push({ at, len: Math.min(s.grid, gate - at), gain: (1 - s.decay) ** k, semis });
  }
  return out;
}
// The triggers' beats within one span of `beats` (beatrepeat.rs next_trigger).
export function repeatTriggers(s, beats) {
  const off = (s.offset / 4) % s.interval;
  const out = [];
  for (let b = off; b < beats - 1e-9; b += s.interval) out.push(b);
  return out;
}

// ---- Amp: the tone stack (Yeh & Smith, DAFx-06; amp.rs stack_analog) ----

const FENDER = { r1: 250e3, r2: 1e6, r3: 25e3, r4: 56e3, c1: 250e-12, c2: 20e-9, c3: 20e-9 };
const MARSHALL = { r1: 220e3, r2: 1e6, r3: 22e3, r4: 33e3, c1: 470e-12, c2: 22e-9, c3: 22e-9 };
export const AMP_STACKS = { clean: FENDER, boost: FENDER, blues: FENDER, rock: MARSHALL, lead: MARSHALL, heavy: MARSHALL, bass: FENDER };

function stackCoefs(p, t, m, l) {
  const { r1, r2, r3, r4, c1, c2, c3 } = p;
  const m2 = m * m, ccc = c1 * c2 * c3;
  const b1 = t * c1 * r1 + m * c3 * r3 + l * (c1 * r2 + c2 * r2) + (c1 * r3 + c2 * r3);
  const b2 = t * (c1 * c2 * r1 * r4 + c1 * c3 * r1 * r4) - m2 * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
    + m * (c1 * c3 * r1 * r3 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
    + l * (c1 * c2 * r1 * r2 + c1 * c2 * r2 * r4 + c1 * c3 * r2 * r4) + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
    + (c1 * c2 * r1 * r3 + c1 * c2 * r3 * r4 + c1 * c3 * r3 * r4);
  const b3 = l * m * (ccc * r1 * r2 * r3 + ccc * r2 * r3 * r4) - m2 * (ccc * r1 * r3 * r3 + ccc * r3 * r3 * r4)
    + m * (ccc * r1 * r3 * r3 + ccc * r3 * r3 * r4) + t * ccc * r1 * r3 * r4 - t * m * ccc * r1 * r3 * r4 + t * l * ccc * r1 * r2 * r4;
  const a1 = (c1 * r1 + c1 * r3 + c2 * r3 + c2 * r4 + c3 * r4) + m * c3 * r3 + l * (c1 * r2 + c2 * r2);
  const a2 = m * (c1 * c3 * r1 * r3 - c2 * c3 * r3 * r4 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
    + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3) - m2 * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
    + l * (c1 * c2 * r2 * r4 + c1 * c2 * r1 * r2 + c1 * c3 * r2 * r4 + c2 * c3 * r2 * r4)
    + (c1 * c2 * r1 * r4 + c1 * c3 * r1 * r4 + c1 * c2 * r3 * r4 + c1 * c2 * r1 * r3 + c1 * c3 * r3 * r4 + c2 * c3 * r3 * r4);
  const a3 = l * m * (ccc * r1 * r2 * r3 + ccc * r2 * r3 * r4) - m2 * (ccc * r1 * r3 * r3 + ccc * r3 * r3 * r4)
    + m * (ccc * r3 * r3 * r4 + ccc * r1 * r3 * r3 - ccc * r1 * r3 * r4) + l * ccc * r1 * r2 * r4 + ccc * r1 * r3 * r4;
  return [[0, b1, b2, b3], [1, a1, a2, a3]];
}
// |Σ c_k (jω)^k|.
function analogMag(c, w) {
  let re = 0, im = 0;
  for (let k = 0; k < c.length; k++) {
    const p = w ** k;
    // j^k: 1, j, -1, -j
    const r = [1, 0, -1, 0][k & 3], i = [0, 1, 0, -1][k & 3];
    re += c[k] * p * r;
    im += c[k] * p * i;
  }
  return Math.hypot(re, im);
}
const stackMag = (p, bass, middle, treble, f) => {
  const [b, a] = stackCoefs(p, treble, middle, Math.exp((bass - 1) * 3.4));
  const w = 2 * Math.PI * f;
  return analogMag(b, w) / analogMag(a, w);
};
// The tone stack's gain at `f` (dB), made up to 0 dB at 500 Hz with the knobs at noon (as the
// engine does).
export function stackDb(model, bass, middle, treble, f) {
  const p = AMP_STACKS[model] || FENDER;
  return 20 * Math.log10(stackMag(p, bass, middle, treble, f) / stackMag(p, 0.5, 0.5, 0.5, 500));
}

// ---- Cabinet (amp.rs cabinet_coefs; RBJ cookbook biquads) ----

function biquadMag(c, f) {
  const w = (2 * Math.PI * f) / FS;
  const [b0, b1, b2, a1, a2] = c;
  const nr = b0 + b1 * Math.cos(w) + b2 * Math.cos(2 * w), ni = -(b1 * Math.sin(w) + b2 * Math.sin(2 * w));
  const dr = 1 + a1 * Math.cos(w) + a2 * Math.cos(2 * w), di = -(a1 * Math.sin(w) + a2 * Math.sin(2 * w));
  return Math.sqrt((nr * nr + ni * ni) / (dr * dr + di * di));
}
const norm = (b, a) => [b[0] / a[0], b[1] / a[0], b[2] / a[0], a[1] / a[0], a[2] / a[0]];
const wcs = (f) => { const w = (2 * Math.PI * Math.min(f, FS * 0.49)) / FS; return [Math.cos(w), Math.sin(w)]; };
const peak = (f, db, q) => {
  const A = 10 ** (db / 40), [c, s] = wcs(f), al = s / (2 * q);
  return norm([1 + al * A, -2 * c, 1 - al * A], [1 + al / A, -2 * c, 1 - al / A]);
};
const lowPass = (f) => {
  if (f >= 20000) return [1, 0, 0, 0, 0];
  const [c, s] = wcs(f), al = s / Math.SQRT2;
  return norm([(1 - c) / 2, 1 - c, (1 - c) / 2], [1 + al, -2 * c, 1 - al]);
};
const highPassQ = (f, q) => {
  const [c, s] = wcs(f), al = s / (2 * q);
  return norm([(1 + c) / 2, -(1 + c), (1 + c) / 2], [1 + al, -2 * c, 1 - al]);
};
const lowShelf = (f, db) => {
  const A = 10 ** (db / 40), [c, s] = wcs(f), k = 2 * Math.sqrt(A) * (s / 2) * Math.SQRT2;
  return norm(
    [A * ((A + 1) - (A - 1) * c + k), 2 * A * ((A - 1) - (A + 1) * c), A * ((A + 1) - (A - 1) * c - k)],
    [(A + 1) + (A - 1) * c + k, -2 * ((A - 1) + (A + 1) * c), (A + 1) + (A - 1) * c - k],
  );
};
const SPEAKERS = {
  '1x12': [95, 1.1, 180, 1, 5200, [[1400, 2.5, 1.2], [2600, 4, 1.6], [3900, -5, 3]]],
  '2x12': [85, 1, 140, 2, 4900, [[1200, 2, 1], [2400, 4.5, 1.5], [3600, -6, 3]]],
  '4x12': [75, 1.2, 110, 3.5, 4300, [[900, -2, 1], [2100, 5, 1.4], [3300, -6, 2.5]]],
  '4x10': [90, 0.9, 160, 1.5, 5600, [[1600, 3, 1.2], [3000, 4, 1.8], [4300, -4, 3]]],
  '4x10bass': [48, 0.8, 90, 3, 3800, [[700, -2.5, 0.9], [1800, 3, 1.2], [2900, -5, 2.5]]],
};
export function cabinetSections(s) {
  const [res, q, thump, thumpDb, rolloff, peaks] = SPEAKERS[s.speaker] || SPEAKERS['2x12'];
  const [micF, micDb, top] = s.mic === 'condenser' ? [9000, 2, 1.25] : [5000, 4, 1];
  const [lpScale, presence, prox] = { near: [1, 1, 3], offAxis: [0.62, 0.5, 2.5], far: [0.85, 0.7, -2] }[s.position] || [1, 1, 3];
  const lp = Math.min(16000, rolloff * top * lpScale);
  return [
    highPassQ(res, q), peak(thump, thumpDb, 1.4), lowPass(lp), lowPass(lp * 1.15),
    peak(peaks[0][0], peaks[0][1], peaks[0][2]), peak(peaks[1][0], peaks[1][1] * presence, peaks[1][2]), peak(peaks[2][0], peaks[2][1], peaks[2][2]),
    peak(micF * Math.max(0.75, lpScale), micDb * presence, 1.5), lowShelf(160, prox),
  ];
}
// The cabinet's gain at `f`, dB.
export function cabinetDb(s, f, sections = cabinetSections(s)) {
  return 20 * Math.log10(Math.max(1e-6, sections.reduce((g, c) => g * biquadMag(c, f), 1)));
}

// ---- Corpus (corpus.rs body_modes) ----

const MEMBRANE = [1, 1.5933, 2.1355, 2.2954, 2.6531, 2.9173, 3.1555, 3.5001, 3.5985, 3.6475, 4.0589, 4.1317,
  4.2304, 4.601, 4.8077, 4.9028, 5.13, 5.4126, 5.4523, 5.5233, 5.6476, 5.9772, 6.0578, 6.1529];
export const CORPUS_MODES = 24;
// A body's mode ratios and shapes [a, b] (the mode's shape along the body is sin(π a x + b)).
export function bodyModes(body, ratio) {
  const r = [], shape = [];
  for (let k = 0; k < CORPUS_MODES; k++) {
    switch (body) {
      case 'string': case 'tube': case 'pipe': r.push(k + 1); shape.push([k + 1, 0]); break;
      case 'beam': { const beta = k === 0 ? 3.0112 : k === 1 ? 4.9994 : 2 * k + 3; r.push((beta / 3.0112) ** 2); shape.push([k + 1, 0.25 * Math.PI * (k % 2)]); break; }
      case 'marimba': r.push([1, 3.99, 9.2][k] ?? 1.02 * (k + 1) ** 2); shape.push([k + 1, 0]); break;
      case 'membrane': r.push(MEMBRANE[k] ** (0.85 + 0.3 * ratio)); shape.push([1 + 0.61 * k, 0.37 * k]); break;
      default: break;
    }
  }
  if (body === 'plate') {
    const a = 2 ** (2 * ratio - 1);
    const cand = [];
    for (let m = 1; m <= 8; m++) for (let n = 1; n <= 8; n++) cand.push([m * m + (n / a) ** 2, m, n]);
    cand.sort((x, y) => x[0] - y[0]);
    for (let k = 0; k < CORPUS_MODES; k++) { r.push(cand[k][0] / cand[0][0]); shape.push([cand[k][1], 0.25 * Math.PI * (cand[k][2] % 2)]); }
  }
  return { r, shape };
}
// The modes that ring: { freq, level } with level 0..1 (the hit and the left pickup).
export function corpusModes(s) {
  const { r, shape } = bodyModes(s.body, s.ratio);
  const f0 = s.freq * 2 ** (s.fine / 1200);
  const at = ([a, b], x) => Math.sin(Math.PI * a * (0.02 + 0.96 * x) + b);
  const out = [];
  for (let k = 0; k < r.length; k++) {
    const ratio = r[k] * r[k] ** (0.12 * s.inharmonic);
    const f = f0 * ratio;
    if (f > 0.45 * FS) break;
    let level = ratio ** (0.6 * s.brightness - 0.5) * at(shape[k], s.hit);
    if (s.body === 'pipe' && k % 2 === 1) level *= s.ratio;
    out.push({ freq: f, level: Math.abs(level * at(shape[k], s.listenL)) });
  }
  const top = Math.max(1e-9, ...out.map((m) => m.level));
  return out.map((m) => ({ freq: m.freq, level: m.level / top }));
}
// The fundamental's ring time, seconds (corpus.rs t60).
export const corpusT60 = (decay) => 0.02 * 600 ** decay;

// ---- Spectral devices (spectral.rs) ----

export const noteHz = (n) => 440 * 2 ** ((n - 69) / 12);
// The resonator's partials: { freq, level } for every voice.
export function resonatorPartials(s) {
  const out = [];
  const f0 = noteHz(s.pitch);
  for (let v = 0; v < s.unison; v++) {
    const cents = s.unison > 1 ? s.detune * ((2 * v) / (s.unison - 1) - 1) : 0;
    const fv = f0 * 2 ** (cents / 1200);
    for (let hh = 1; hh <= s.harmonics; hh++) {
      const f = fv * hh ** (1 + 0.25 * s.stretch);
      if (f > 0.45 * FS) break;
      out.push({ freq: f, level: hh ** (1.5 * s.tilt) / Math.sqrt(s.unison) });
    }
  }
  const top = Math.max(1e-9, ...out.map((p) => p.level));
  return out.map((p) => ({ freq: p.freq, level: p.level / top }));
}
// Spectral Time's delay (seconds) at a frequency for one side (0 left, 1 right), without the
// spray; 0 where the mask leaves it undelayed (spectral.rs bin_delay).
export function spectralDelayAt(s, seconds, freq, side) {
  const x = Math.min(1, freq / (FS / 2));
  if ((s.mask > 0 && x < s.mask) || (s.mask < 0 && x > 1 + s.mask)) return 0;
  const spread = side === 0 ? 1 - 0.5 * s.stereo : 1 + 0.5 * s.stereo;
  const tilt = Math.max(0.05, 1 + s.tilt * (2 * x - 1));
  return Math.min(seconds * spread * tilt, (191 * 512) / FS);
}
