//! The arithmetic under stem separation, ported from the page's `app/web/lite/spectral.js` so
//! the desktop's stems are the page's: a real FFT, the short-time Fourier transform and its
//! inverse exactly as PyTorch's `torch.stft` / `torch.istft` compute them (center, reflect
//! padding, a periodic Hann window, normalized), which is what Demucs feeds its network and
//! reads back, and a windowed-sinc resampler (Demucs runs at 44.1 kHz; the song is 48 kHz).
//!
//! Sources: the FFT is the textbook iterative radix-2 Cooley-Tukey with the usual packing of a
//! real sequence into a half-length complex one (A. V. Oppenheim and R. W. Schafer,
//! Discrete-Time Signal Processing, 3rd ed., 2010, ch. 9); the inverse STFT is the weighted
//! overlap-add of D. W. Griffin and J. S. Lim, "Signal estimation from modified short-time
//! Fourier transform", IEEE Trans. ASSP 32(2), 1984, as torch.istft implements it; the
//! resampler is J. O. Smith's bandlimited interpolation ("Digital Audio Resampling Home Page",
//! CCRMA) with a Kaiser window (J. F. Kaiser, 1974).

// Index loops, as in the page's code they port, keep the two easy to compare.
#![allow(clippy::needless_range_loop)]

use std::f64::consts::PI;

/// A complex FFT of size `n` (a power of two), in place, forward when `sign` is -1.
struct Complex {
    n: usize,
    rev: Vec<u32>,
    cos: Vec<f64>,
    sin: Vec<f64>,
}

impl Complex {
    fn new(n: usize) -> Self {
        let bits = n.trailing_zeros();
        let mut rev = vec![0u32; n];
        for i in 1..n {
            rev[i] = (rev[i >> 1] >> 1) | (((i & 1) as u32) << (bits - 1));
        }
        let cos = (0..n / 2)
            .map(|i| (2.0 * PI * i as f64 / n as f64).cos())
            .collect();
        let sin = (0..n / 2)
            .map(|i| (2.0 * PI * i as f64 / n as f64).sin())
            .collect();
        Self { n, rev, cos, sin }
    }

    fn run(&self, re: &mut [f64], im: &mut [f64], sign: f64) {
        let n = self.n;
        for i in 0..n {
            let j = self.rev[i] as usize;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut size = 2;
        while size <= n {
            let half = size >> 1;
            let step = n / size;
            let mut start = 0;
            while start < n {
                for k in 0..half {
                    let t = k * step;
                    let (wr, wi) = (self.cos[t], sign * self.sin[t]);
                    let (a, b) = (start + k, start + k + half);
                    let xr = re[b] * wr - im[b] * wi;
                    let xi = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - xr;
                    im[b] = im[a] - xi;
                    re[a] += xr;
                    im[a] += xi;
                }
                start += size;
            }
            size <<= 1;
        }
    }
}

/// A real FFT of size `n` (a power of two, 4 or more). `forward` fills bins 0..=n/2; `inverse`
/// takes them back to n samples scaled by 1/n (numpy's and torch's irfft: the imaginary parts
/// of the DC and Nyquist bins are ignored).
pub struct RealFft {
    n: usize,
    cfft: Complex,
    wr: Vec<f64>,
    wi: Vec<f64>,
    zr: Vec<f64>,
    zi: Vec<f64>,
}

impl RealFft {
    pub fn new(n: usize) -> Self {
        assert!(
            n >= 4 && n.is_power_of_two(),
            "FFT size {n} is not a power of two"
        );
        let h = n / 2;
        Self {
            n,
            cfft: Complex::new(h),
            wr: (0..h)
                .map(|k| (2.0 * PI * k as f64 / n as f64).cos())
                .collect(),
            wi: (0..h)
                .map(|k| -(2.0 * PI * k as f64 / n as f64).sin())
                .collect(),
            zr: vec![0.0; h],
            zi: vec![0.0; h],
        }
    }

    pub fn forward(&mut self, x: &[f64], re: &mut [f64], im: &mut [f64]) {
        let h = self.n / 2;
        for i in 0..h {
            self.zr[i] = x[2 * i];
            self.zi[i] = x[2 * i + 1];
        }
        self.cfft.run(&mut self.zr, &mut self.zi, -1.0);
        let (zr, zi) = (&self.zr, &self.zi);
        re[0] = zr[0] + zi[0];
        im[0] = 0.0;
        re[h] = zr[0] - zi[0];
        im[h] = 0.0;
        for k in 1..h {
            let (ar, ai, br, bi) = (zr[k], zi[k], zr[h - k], -zi[h - k]);
            let (er, ei) = ((ar + br) / 2.0, (ai + bi) / 2.0);
            let (or, oi) = ((ai - bi) / 2.0, -(ar - br) / 2.0);
            re[k] = er + self.wr[k] * or - self.wi[k] * oi;
            im[k] = ei + self.wr[k] * oi + self.wi[k] * or;
        }
    }

    pub fn inverse(&mut self, re: &[f64], im: &[f64], out: &mut [f64]) {
        let n = self.n;
        let h = n / 2;
        for k in 0..h {
            let (ar, ai) = (re[k], if k == 0 { 0.0 } else { im[k] });
            let (br, bi) = (re[h - k], if k == 0 { 0.0 } else { -im[h - k] });
            let (er, ei) = (ar + br, ai + bi);
            let (dr, di) = (ar - br, ai - bi);
            let tr = dr * self.wr[k] + di * self.wi[k];
            let ti = di * self.wr[k] - dr * self.wi[k];
            self.zr[k] = er - ti;
            self.zi[k] = ei + tr;
        }
        self.cfft.run(&mut self.zr, &mut self.zi, 1.0);
        for i in 0..h {
            out[2 * i] = self.zr[i] / n as f64;
            out[2 * i + 1] = self.zi[i] / n as f64;
        }
    }
}

/// The periodic Hann window `torch.hann_window(n)` makes.
pub fn hann(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())
        .collect()
}

/// Reflect padding (numpy's and torch's 'reflect': the edge sample is not repeated).
pub fn reflect_pad(x: &[f32], left: usize, right: usize) -> Vec<f32> {
    let n = x.len();
    assert!(
        left < n && right < n,
        "reflect padding longer than the signal"
    );
    let mut out = vec![0.0; n + left + right];
    out[left..left + n].copy_from_slice(x);
    for i in 0..left {
        out[left - 1 - i] = x[i + 1];
    }
    for i in 0..right {
        out[left + n + i] = x[n - 2 - i];
    }
    out
}

/// A spectrogram: `re` and `im` as `[bins][frames]`.
pub struct Spectrum {
    pub re: Vec<f32>,
    pub im: Vec<f32>,
    pub bins: usize,
    pub frames: usize,
}

/// `torch.stft(x, nfft, hop, window=hann, center=True, pad_mode='reflect', normalized=True)`.
pub fn stft(x: &[f32], nfft: usize, hop: usize) -> Spectrum {
    let padded = reflect_pad(x, nfft / 2, nfft / 2);
    let frames = 1 + (padded.len() - nfft) / hop;
    let bins = nfft / 2 + 1;
    let w = hann(nfft);
    let mut fft = RealFft::new(nfft);
    let scale = 1.0 / (nfft as f64).sqrt();
    let mut buf = vec![0.0; nfft];
    let (mut r, mut i_) = (vec![0.0; bins], vec![0.0; bins]);
    let mut re = vec![0.0f32; bins * frames];
    let mut im = vec![0.0f32; bins * frames];
    for t in 0..frames {
        let o = t * hop;
        for i in 0..nfft {
            buf[i] = padded[o + i] as f64 * w[i];
        }
        fft.forward(&buf, &mut r, &mut i_);
        for k in 0..bins {
            re[k * frames + t] = (r[k] * scale) as f32;
            im[k * frames + t] = (i_[k] * scale) as f32;
        }
    }
    Spectrum {
        re,
        im,
        bins,
        frames,
    }
}

/// `torch.istft(z, nfft, hop, window=hann, center=True, normalized=True, length)`: the signal
/// from `re`/`im` as `[bins][frames]` (bins = nfft/2 + 1), `length` samples.
pub fn istft(
    re: &[f32],
    im: &[f32],
    frames: usize,
    nfft: usize,
    hop: usize,
    length: usize,
) -> Vec<f32> {
    let bins = nfft / 2 + 1;
    let w = hann(nfft);
    let mut fft = RealFft::new(nfft);
    let scale = (nfft as f64).sqrt();
    let total = nfft + hop * (frames.max(1) - 1);
    let mut sum = vec![0.0f64; total];
    let mut env = vec![0.0f64; total];
    let (mut r, mut i_) = (vec![0.0; bins], vec![0.0; bins]);
    let mut buf = vec![0.0; nfft];
    for t in 0..frames {
        for k in 0..bins {
            r[k] = re[k * frames + t] as f64 * scale;
            i_[k] = im[k * frames + t] as f64 * scale;
        }
        fft.inverse(&r, &i_, &mut buf);
        let o = t * hop;
        for i in 0..nfft {
            sum[o + i] += buf[i] * w[i];
            env[o + i] += w[i] * w[i];
        }
    }
    let start = nfft / 2;
    let mut out = vec![0.0f32; length];
    for (i, y) in out.iter_mut().enumerate() {
        if start + i >= total {
            break;
        }
        let e = env[start + i];
        *y = if e > 1e-11 {
            (sum[start + i] / e) as f32
        } else {
            0.0
        };
    }
    out
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The zeroth-order modified Bessel function of the first kind (Kaiser window).
fn bessel0(x: f64) -> f64 {
    let (mut s, mut t) = (1.0, 1.0);
    for k in 1..50 {
        t *= (x / (2.0 * k as f64)).powi(2);
        s += t;
        if t < 1e-12 * s {
            break;
        }
    }
    s
}

/// Resamples `x` from rate `from` to rate `to` (whole Hz): ceil(len * to / from) samples,
/// band-limited to 95% of the lower rate's Nyquist (a Kaiser-windowed sinc, 32 zero crossings
/// each side, beta 8.6: about 90 dB down in the stop band). Polyphase: one filter per output
/// phase. Same filters and sums as the page's `resample`.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let g = gcd(from, to);
    let (up, down) = ((to / g) as usize, (from / g) as usize);
    let cutoff = 0.95 * (up as f64 / down as f64).min(1.0);
    let zeros = 32.0;
    let half = (zeros / cutoff).ceil() as i64;
    let taps = 2 * half as usize;
    let beta = 8.6;
    let i0b = bessel0(beta);
    let mut filters = vec![0.0f32; up * taps];
    for p in 0..up {
        let frac = p as f64 / up as f64;
        for j in 0..taps {
            let d = j as f64 - half as f64 + 1.0 - frac;
            let u = d / half as f64;
            let win = if u.abs() >= 1.0 {
                0.0
            } else {
                bessel0(beta * (1.0 - u * u).sqrt()) / i0b
            };
            let s = if d == 0.0 {
                1.0
            } else {
                (PI * cutoff * d).sin() / (PI * cutoff * d)
            };
            filters[p * taps + j] = (cutoff * s * win) as f32;
        }
    }
    let n = (x.len() * up).div_ceil(down);
    let len = x.len() as i64;
    let mut out = vec![0.0f32; n];
    for (i, y) in out.iter_mut().enumerate() {
        let pos = i * down;
        let base = (pos / up) as i64;
        let p = pos - base as usize * up;
        let f = &filters[p * taps..(p + 1) * taps];
        let first = base - half + 1;
        // The page sums in f64 (JavaScript numbers); so does this.
        let mut acc = 0.0f64;
        if first >= 0 && first + taps as i64 <= len {
            let xs = &x[first as usize..first as usize + taps];
            for (a, b) in xs.iter().zip(f) {
                acc += *a as f64 * *b as f64;
            }
        } else {
            for (j, b) in f.iter().enumerate() {
                let k = first + j as i64;
                if k >= 0 && k < len {
                    acc += x[k as usize] as f64 * *b as f64;
                }
            }
        }
        *y = acc as f32;
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::Value;

    /// The page's fixture (tools/models/make_fixtures.py, from PyTorch and demucs 4.0.1).
    pub fn reference() -> Value {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../app/web/lite/fixtures/ml-reference.json"
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    pub fn floats(v: &Value) -> Vec<f32> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap() as f32)
            .collect()
    }

    pub fn close(a: &[f32], b: &[f32], tol: f32, what: &str) {
        assert_eq!(a.len(), b.len(), "{what}: length");
        let worst = a
            .iter()
            .zip(b)
            .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(worst <= tol, "{what}: off by {worst}");
    }

    #[test]
    fn the_real_fft_matches_a_direct_dft_and_inverts() {
        let n = 32;
        let x: Vec<f64> = (0..n)
            .map(|i| (i as f64 * 0.7).sin() + (i % 5) as f64 * 0.1)
            .collect();
        let (mut re, mut im) = (vec![0.0; n / 2 + 1], vec![0.0; n / 2 + 1]);
        let mut fft = RealFft::new(n);
        fft.forward(&x, &mut re, &mut im);
        for k in 0..=n / 2 {
            let (mut r, mut s) = (0.0, 0.0);
            for (t, v) in x.iter().enumerate() {
                let a = 2.0 * PI * (k * t) as f64 / n as f64;
                r += v * a.cos();
                s -= v * a.sin();
            }
            assert!(
                (re[k] - r).abs() < 1e-9 && (im[k] - s).abs() < 1e-9,
                "bin {k}"
            );
        }
        let mut back = vec![0.0; n];
        fft.inverse(&re, &im, &mut back);
        for (a, b) in back.iter().zip(&x) {
            assert!((a - b).abs() < 1e-12);
        }
    }

    #[test]
    fn stft_and_istft_are_torchs() {
        let r = reference();
        let s = &r["stft"];
        let x = floats(&s["x"]);
        let (nfft, hop) = (
            s["nfft"].as_u64().unwrap() as usize,
            s["hop"].as_u64().unwrap() as usize,
        );
        let n = x.len() / 2;
        let (re, im) = (floats(&s["re"]), floats(&s["im"]));
        for c in 0..2 {
            let z = stft(&x[c * n..(c + 1) * n], nfft, hop);
            assert_eq!(z.frames as u64, s["frames"].as_u64().unwrap());
            let per = z.bins * z.frames;
            close(&z.re, &re[c * per..(c + 1) * per], 2e-5, "re");
            close(&z.im, &im[c * per..(c + 1) * per], 2e-5, "im");
        }
        let s = &r["istft"];
        let y = istft(
            &floats(&s["re"]),
            &floats(&s["im"]),
            s["frames"].as_u64().unwrap() as usize,
            s["nfft"].as_u64().unwrap() as usize,
            s["hop"].as_u64().unwrap() as usize,
            s["length"].as_u64().unwrap() as usize,
        );
        close(&y, &floats(&s["y"]), 2e-5, "istft");
    }

    #[test]
    fn resampling_48k_to_44k1_and_back_keeps_a_tone_and_stops_aliases() {
        let n = 4800;
        let x: Vec<f32> = (0..n)
            .map(|i| (2.0 * PI * 1000.0 * i as f64 / 48000.0).sin() as f32)
            .collect();
        let down = resample(&x, 48000, 44100);
        assert_eq!(down.len(), 4410);
        for i in (200..4200).step_by(97) {
            let want = (2.0 * PI * 1000.0 * i as f64 / 44100.0).sin() as f32;
            assert!((down[i] - want).abs() < 1e-3, "sample {i}");
        }
        let back = resample(&down, 44100, 48000);
        assert_eq!(back.len(), n);
        for i in (300..n - 300).step_by(101) {
            assert!((back[i] - x[i]).abs() < 2e-3);
        }
        let high: Vec<f32> = (0..n)
            .map(|i| (2.0 * PI * 23000.0 * i as f64 / 48000.0).sin() as f32)
            .collect();
        let gone = resample(&high, 48000, 44100);
        let peak = gone[300..gone.len() - 300]
            .iter()
            .fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 1e-3, "aliasing {peak}");
    }
}
