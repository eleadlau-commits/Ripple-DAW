// The arithmetic the Classic dynamics and EQ devices' cards draw with (console-eq.js,
// program-eq.js, fet-comp.js, opto-comp.js, bus-comp.js): the engine's biquads (fx.rs Coefs,
// R. Bristow-Johnson's "Audio EQ Cookbook") and its compressor curve (fx.rs gain_reduction).
// A leaf module: it imports nothing.

const FS = 48000;
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));

// [[b0, b1, b2], [a0, a1, a2]] of one section: 'peak', 'lowShelf', 'highShelf' (slope 1, or
// `slope` for a gentler one), 'highPass', 'lowPass' (Butterworth).
export function biquad(type, f0, dbv = 0, q = 0.707, slope = 1) {
  const A = 10 ** (dbv / 40), w = (2 * Math.PI * clamp(f0, 10, FS * 0.49)) / FS, c = Math.cos(w), s = Math.sin(w);
  if (type === 'peak') {
    if (!dbv) return [[1, 0, 0], [1, 0, 0]];
    const al = s / (2 * Math.max(0.05, q));
    return [[1 + al * A, -2 * c, 1 - al * A], [1 + al / A, -2 * c, 1 - al / A]];
  }
  if (type === 'lowShelf' || type === 'highShelf') {
    if (!dbv) return [[1, 0, 0], [1, 0, 0]];
    const al = (s / 2) * Math.sqrt(Math.max(1e-6, (A + 1 / A) * (1 / slope - 1) + 2));
    const k = 2 * Math.sqrt(A) * al, sg = type === 'lowShelf' ? 1 : -1;
    return [
      [A * ((A + 1) - sg * (A - 1) * c + k), sg * 2 * A * ((A - 1) - sg * (A + 1) * c), A * ((A + 1) - sg * (A - 1) * c - k)],
      [(A + 1) + sg * (A - 1) * c + k, -sg * 2 * ((A - 1) + sg * (A + 1) * c), (A + 1) + sg * (A - 1) * c - k],
    ];
  }
  const al = s / Math.SQRT2;
  if (type === 'highPass') return [[(1 + c) / 2, -(1 + c), (1 + c) / 2], [1 + al, -2 * c, 1 - al]];
  if (f0 >= 20000) return [[1, 0, 0], [1, 0, 0]];
  return [[(1 - c) / 2, 1 - c, (1 - c) / 2], [1 + al, -2 * c, 1 - al]];
}

// A section's gain at `f` Hz.
export function magnitude([b, a], f) {
  const w = (2 * Math.PI * f) / FS;
  const re = (k) => k[0] + k[1] * Math.cos(w) + k[2] * Math.cos(2 * w);
  const im = (k) => -k[1] * Math.sin(w) - k[2] * Math.sin(2 * w);
  return Math.hypot(re(b), im(b)) / Math.hypot(re(a), im(a));
}

// Sections' gain at `f`, dB, plus `out` dB.
export const responseDb = (sections, f, out = 0) => 20 * Math.log10(Math.max(1e-5, sections.reduce((m, p) => m * magnitude(p, f), 1))) + out;

// fx.rs gain_reduction: how much a level `x` dB is turned down (0 or below), a soft knee
// `knee` dB wide around the threshold.
export function gainReduction(x, threshold, ratio, knee) {
  const slope = 1 / Math.max(1, ratio) - 1, over = x - threshold;
  if (knee > 0 && 2 * Math.abs(over) <= knee) { const k = over + knee / 2; return (slope * k * k) / (2 * knee); }
  return over > 0 ? slope * over : 0;
}

// Draws a compressor's transfer curve (in → out, dB, -60..0 each way) on a card's canvas.
export function drawTransfer({ grid, line }, pic, curve, color) {
  const g = pic.getContext('2d');
  const W = pic.width, H = pic.height;
  grid(g, W, H, false);
  const y = (v) => H - 3 - ((clamp(v, -60, 0) + 60) / 60) * (H - 6);
  line(g, W, (fx) => -60 + 60 * fx, y, 'rgba(255,255,255,0.25)', 1);
  line(g, W, (fx) => { const x = -60 + 60 * fx; return x + curve(x); }, y, color);
}

export const fmtDb = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
export const fmtHz = (f) => (f >= 1000 ? `${(f / 1000).toFixed(f >= 10000 ? 1 : 2)} kHz` : `${Math.round(f)} Hz`);
export const fmtPct = (v) => `${Math.round(v * 100)}%`;
export const fmtMs = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : v < 1 ? `${Math.round(v * 1000)} µs` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
