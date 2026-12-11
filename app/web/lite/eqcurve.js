// The EQ's response, for drawing: the same cookbook filters the engine runs (engine fx.rs),
// evaluated at a frequency. Settings as core/lite.js eqOf gives them.

const FS = 48000;

function coefs(kind, freq, db, q) {
  const f = Math.min(Math.max(freq, 10), FS * 0.49);
  const w = (2 * Math.PI * f) / FS;
  const c = Math.cos(w), s = Math.sin(w);
  const a = 10 ** (db / 40);
  let b, d;
  if (kind === 'peak') {
    const al = s / (2 * Math.max(q, 0.05));
    b = [1 + al * a, -2 * c, 1 - al * a];
    d = [1 + al / a, -2 * c, 1 - al / a];
  } else if (kind === 'low' || kind === 'high') {
    const k = 2 * Math.sqrt(a) * (s / 2) * Math.SQRT2;
    const sg = kind === 'low' ? 1 : -1;
    b = [a * ((a + 1) - sg * (a - 1) * c + k), sg * 2 * a * ((a - 1) - sg * (a + 1) * c), a * ((a + 1) - sg * (a - 1) * c - k)];
    d = [(a + 1) + sg * (a - 1) * c + k, -sg * 2 * ((a - 1) + sg * (a + 1) * c), (a + 1) + sg * (a - 1) * c - k];
  } else {
    // 'cut': a Butterworth high-pass.
    const al = s / Math.SQRT2;
    b = [(1 + c) / 2, -(1 + c), (1 + c) / 2];
    d = [1 + al, -2 * c, 1 - al];
  }
  return { b, d };
}

function magnitude({ b, d }, freq) {
  const w = (2 * Math.PI * freq) / FS;
  const re = (x) => x[0] + x[1] * Math.cos(w) + x[2] * Math.cos(2 * w);
  const im = (x) => -(x[1] * Math.sin(w) + x[2] * Math.sin(2 * w));
  return Math.hypot(re(b), im(b)) / Math.hypot(re(d), im(d));
}

// The EQ's gain at `freq`, in dB (0 when it's off).
export function eqDb(eq, freq) {
  if (!eq.on) return 0;
  let g = 1;
  if (eq.cut > 0) g *= magnitude(coefs('cut', eq.cut, 0, 0), freq);
  if (eq.low) g *= magnitude(coefs('low', eq.lowFreq, eq.low), freq);
  if (eq.mid) g *= magnitude(coefs('peak', eq.midFreq, eq.mid, eq.midQ), freq);
  if (eq.high) g *= magnitude(coefs('high', eq.highFreq, eq.high), freq);
  return 20 * Math.log10(Math.max(g, 1e-6));
}

// x in 0..1 across 20 Hz .. 20 kHz, logarithmic, and back.
export const freqAt = (x) => 20 * 1000 ** x;
export const xOfFreq = (f) => Math.log(f / 20) / Math.log(1000);

// ---- Auto Filter, LFOs and Multiband, for drawing (as engine effects.rs runs them) ----

// The Auto Filter's gain at `freq`, dB: the analogue state-variable filter it models, with the
// engine's damping for a resonance 0..1 (2 down to 0.04).
export function filterDb(type, cutoff, resonance, freq) {
  const w = freq / cutoff;
  const k = 2 - 1.96 * Math.max(0, Math.min(1, resonance));
  const re = 1 - w * w, im = k * w;
  const d = Math.hypot(re, im);
  const g = { lowpass: 1 / d, highpass: (w * w) / d, bandpass: (k * w) / d, notch: Math.abs(re) / d }[type] ?? 1 / d;
  return 20 * Math.log10(Math.max(g, 1e-6));
}

// An LFO's wave at `phase` (cycles), -1..1, as the engine's Shape::at. Random draws a fixed
// staircase (the real one is new each cycle).
export function lfoAt(shape, phase) {
  const p = phase - Math.floor(phase);
  switch (shape) {
    case 'triangle': return 1 - 4 * Math.abs(p - 0.5);
    case 'sawUp': return 2 * p - 1;
    case 'sawDown': return 1 - 2 * p;
    case 'square': return p < 0.5 ? 1 : -1;
    case 'random': return [0.6, -0.3, 0.9, -0.8][Math.floor(phase * 4) & 3];
    default: return Math.sin(2 * Math.PI * p);
  }
}

// The Multiband's three bands at `freq`, as gains (Linkwitz-Riley, 24 dB an octave): low, mid
// and high, which add up to 1 in level.
export function bandsAt(lowFreq, highFreq, freq) {
  const lp = (fc) => 1 / (1 + (freq / fc) ** 4);
  const hp = (fc) => (freq / fc) ** 4 / (1 + (freq / fc) ** 4);
  return [lp(lowFreq), hp(lowFreq) * lp(highFreq), hp(lowFreq) * hp(highFreq)];
}
