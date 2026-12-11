// The arithmetic under stem separation and audio-to-MIDI: a real FFT, the short-time Fourier
// transform and its inverse exactly as PyTorch's torch.stft / torch.istft compute them (with
// center=True, reflect padding, a periodic Hann window and normalized=True), which is what Demucs
// feeds its network and reads back, and a windowed-sinc resampler for the models' own rates
// (Demucs runs at 44.1 kHz, Basic Pitch at 22.05 kHz; the song is 48 kHz).
//
// Pure functions on Float32Arrays, no DOM: the separation worker, the page and the tests share
// them. Sources: the FFT is the textbook iterative radix-2 Cooley-Tukey with the usual packing
// of a real sequence into a half-length complex one (A. V. Oppenheim and R. W. Schafer,
// Discrete-Time Signal Processing, 3rd ed., 2010, ch. 9); the inverse STFT is the weighted
// overlap-add of D. W. Griffin and J. S. Lim, "Signal estimation from modified short-time
// Fourier transform", IEEE Trans. ASSP 32(2), 1984, as torch.istft implements it; the resampler
// is J. O. Smith's bandlimited interpolation ("Digital Audio Resampling Home Page", CCRMA) with
// a Kaiser window (J. F. Kaiser, 1974).

// ---- FFT ----

const ffts = new Map();

// A complex FFT of size n (a power of two), in place on re/im (Float64Array), forward when
// sign is -1 and unscaled inverse when +1.
function complexPlan(n) {
  const bits = Math.round(Math.log2(n));
  const rev = new Uint32Array(n);
  for (let i = 0; i < n; i++) rev[i] = (rev[i >> 1] >> 1) | ((i & 1) << (bits - 1));
  const cos = new Float64Array(n / 2), sin = new Float64Array(n / 2);
  for (let i = 0; i < n / 2; i++) { cos[i] = Math.cos((2 * Math.PI * i) / n); sin[i] = Math.sin((2 * Math.PI * i) / n); }
  return (re, im, sign) => {
    for (let i = 0; i < n; i++) {
      const j = rev[i];
      if (j > i) { let t = re[i]; re[i] = re[j]; re[j] = t; t = im[i]; im[i] = im[j]; im[j] = t; }
    }
    for (let size = 2; size <= n; size <<= 1) {
      const half = size >> 1, step = n / size;
      for (let start = 0; start < n; start += size) {
        for (let k = 0, t = 0; k < half; k++, t += step) {
          const wr = cos[t], wi = sign * sin[t];
          const a = start + k, b = a + half;
          const xr = re[b] * wr - im[b] * wi, xi = re[b] * wi + im[b] * wr;
          re[b] = re[a] - xr; im[b] = im[a] - xi;
          re[a] += xr; im[a] += xi;
        }
      }
    }
  };
}

// A real FFT of size n (a power of two, 4 or more): { forward(x, re, im), inverse(re, im, out) }.
// forward fills bins 0..n/2 of x (n samples) into re/im (n/2 + 1 each); inverse takes bins
// 0..n/2 to n real samples, scaled by 1/n (numpy's and torch's irfft; the imaginary parts of the
// DC and Nyquist bins are ignored, as theirs are).
export function realFft(n) {
  if (ffts.has(n)) return ffts.get(n);
  if (n < 4 || (n & (n - 1))) throw new Error(`FFT size ${n} is not a power of two`);
  const h = n / 2;
  const cfft = complexPlan(h);
  const zr = new Float64Array(h), zi = new Float64Array(h);
  const wr = new Float64Array(h), wi = new Float64Array(h);
  for (let k = 0; k < h; k++) { wr[k] = Math.cos((2 * Math.PI * k) / n); wi[k] = -Math.sin((2 * Math.PI * k) / n); }
  const plan = {
    forward(x, re, im, offset = 0) {
      for (let i = 0; i < h; i++) { zr[i] = x[offset + 2 * i]; zi[i] = x[offset + 2 * i + 1]; }
      cfft(zr, zi, -1);
      re[0] = zr[0] + zi[0]; im[0] = 0;
      re[h] = zr[0] - zi[0]; im[h] = 0;
      for (let k = 1; k < h; k++) {
        const ar = zr[k], ai = zi[k], br = zr[h - k], bi = -zi[h - k];
        const er = (ar + br) / 2, ei = (ai + bi) / 2; // even part
        const or = (ai - bi) / 2, oi = -(ar - br) / 2; // odd part (times -i)
        re[k] = er + wr[k] * or - wi[k] * oi;
        im[k] = ei + wr[k] * oi + wi[k] * or;
      }
    },
    inverse(re, im, out, offset = 0) {
      for (let k = 0; k < h; k++) {
        const ar = re[k], ai = k === 0 ? 0 : im[k];
        const br = re[h - k], bi = h - k === h ? 0 : -im[h - k];
        const er = ar + br, ei = ai + bi;
        const dr = ar - br, di = ai - bi;
        // (a - conj(b)) times the conjugate twiddle, then i times that.
        const tr = dr * wr[k] + di * wi[k], ti = di * wr[k] - dr * wi[k];
        zr[k] = er - ti; zi[k] = ei + tr;
      }
      cfft(zr, zi, 1);
      for (let i = 0; i < h; i++) { out[offset + 2 * i] = zr[i] / n; out[offset + 2 * i + 1] = zi[i] / n; }
    },
  };
  ffts.set(n, plan);
  return plan;
}

// The periodic Hann window torch.hann_window(n) makes.
export function hann(n) {
  const w = new Float64Array(n);
  for (let i = 0; i < n; i++) w[i] = 0.5 - 0.5 * Math.cos((2 * Math.PI * i) / n);
  return w;
}

// Reflect padding (numpy's and torch's 'reflect': the edge sample is not repeated).
export function reflectPad(x, left, right) {
  const n = x.length;
  if (left >= n || right >= n) throw new Error('reflect padding longer than the signal');
  const out = new Float32Array(n + left + right);
  out.set(x, left);
  for (let i = 0; i < left; i++) out[left - 1 - i] = x[i + 1];
  for (let i = 0; i < right; i++) out[left + n + i] = x[n - 2 - i];
  return out;
}

// torch.stft(x, nfft, hop, window=hann, center=True, pad_mode='reflect', normalized=True,
// return_complex=True): { re, im } as Float32Arrays [bins][frames] (bins = nfft/2 + 1), frames.
export function stft(x, nfft, hop) {
  const padded = reflectPad(x, nfft / 2, nfft / 2);
  const frames = 1 + Math.floor((padded.length - nfft) / hop);
  const bins = nfft / 2 + 1;
  const w = hann(nfft), fft = realFft(nfft), scale = 1 / Math.sqrt(nfft);
  const buf = new Float64Array(nfft), r = new Float64Array(bins), i_ = new Float64Array(bins);
  const re = new Float32Array(bins * frames), im = new Float32Array(bins * frames);
  for (let t = 0; t < frames; t++) {
    const o = t * hop;
    for (let i = 0; i < nfft; i++) buf[i] = padded[o + i] * w[i];
    fft.forward(buf, r, i_);
    for (let k = 0; k < bins; k++) { re[k * frames + t] = r[k] * scale; im[k * frames + t] = i_[k] * scale; }
  }
  return { re, im, bins, frames };
}

// torch.istft(z, nfft, hop, window=hann, center=True, normalized=True, length): the signal from
// { re, im } [bins][frames] (bins = nfft/2 + 1), `length` samples.
export function istft(re, im, frames, nfft, hop, length) {
  const bins = nfft / 2 + 1;
  const w = hann(nfft), fft = realFft(nfft), scale = Math.sqrt(nfft);
  const total = nfft + hop * (frames - 1);
  const sum = new Float64Array(total), env = new Float64Array(total);
  const r = new Float64Array(bins), i_ = new Float64Array(bins), buf = new Float64Array(nfft);
  for (let t = 0; t < frames; t++) {
    for (let k = 0; k < bins; k++) { r[k] = re[k * frames + t] * scale; i_[k] = im[k * frames + t] * scale; }
    fft.inverse(r, i_, buf);
    const o = t * hop;
    for (let i = 0; i < nfft; i++) { sum[o + i] += buf[i] * w[i]; env[o + i] += w[i] * w[i]; }
  }
  const out = new Float32Array(length);
  const start = nfft / 2;
  for (let i = 0; i < length && start + i < total; i++) {
    const e = env[start + i];
    out[i] = e > 1e-11 ? sum[start + i] / e : 0;
  }
  return out;
}

// ---- Resampling ----

const gcd = (a, b) => (b ? gcd(b, a % b) : a);

// The zeroth-order modified Bessel function of the first kind (Kaiser window).
function bessel0(x) {
  let s = 1, t = 1;
  for (let k = 1; k < 50; k++) { t *= (x / (2 * k)) ** 2; s += t; if (t < 1e-12 * s) break; }
  return s;
}

const resamplers = new Map();

// Resamples x from rate `from` to rate `to` (both whole numbers of Hz): ceil(len * to / from)
// samples, band-limited to 95% of the lower rate's Nyquist (a Kaiser-windowed sinc, 32 zero
// crossings each side, beta 8.6: about 90 dB down in the stop band). Polyphase: one filter per
// output phase, made once per pair of rates.
export function resample(x, from, to) {
  if (from === to) return Float32Array.from(x);
  const g = gcd(from, to);
  const up = to / g, down = from / g;
  const key = `${up}/${down}`;
  let plan = resamplers.get(key);
  if (!plan) {
    const cutoff = 0.95 * Math.min(1, up / down); // of the input's Nyquist
    const zeros = 32;
    const half = Math.ceil(zeros / cutoff); // taps each side, input samples
    const taps = 2 * half;
    const beta = 8.6, i0b = bessel0(beta);
    const filters = new Float32Array(up * taps);
    for (let p = 0; p < up; p++) {
      const frac = p / up; // where between input samples this phase falls
      for (let j = 0; j < taps; j++) {
        const d = j - half + 1 - frac; // distance from the output point, input samples
        const u = d / half;
        const win = Math.abs(u) >= 1 ? 0 : bessel0(beta * Math.sqrt(1 - u * u)) / i0b;
        const s = d === 0 ? 1 : Math.sin(Math.PI * cutoff * d) / (Math.PI * cutoff * d);
        filters[p * taps + j] = cutoff * s * win;
      }
    }
    plan = { filters, taps, half };
    resamplers.set(key, plan);
  }
  const { filters, taps, half } = plan;
  const n = Math.ceil((x.length * up) / down);
  const out = new Float32Array(n);
  const len = x.length;
  for (let i = 0; i < n; i++) {
    const pos = i * down; // in units of 1/up input samples
    const base = Math.floor(pos / up), p = pos - base * up;
    const f = p * taps;
    const first = base - half + 1;
    let acc = 0;
    if (first >= 0 && first + taps <= len) {
      for (let j = 0; j < taps; j++) acc += x[first + j] * filters[f + j];
    } else {
      for (let j = 0; j < taps; j++) { const k = first + j; if (k >= 0 && k < len) acc += x[k] * filters[f + j]; }
    }
    out[i] = acc;
  }
  return out;
}
