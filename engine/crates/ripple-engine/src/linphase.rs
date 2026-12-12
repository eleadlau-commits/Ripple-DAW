//! Linear-phase crossovers for Multiband Racks ([`crate::splitter`]): the bands are cut with
//! FIR filters whose phase is a pure delay, so a band's chain can change its level without
//! moving where the other bands' transients sit, and the bands always sum back to the input,
//! delayed, sample for sample.
//!
//! * Each crossover is a windowed-sinc low pass ([`LINEAR_TAPS`] taps, Blackman window;
//!   J. O. Smith, *Spectral Audio Signal Processing*, CCRMA, "The window method for FIR filter
//!   design"; A. V. Oppenheim and R. W. Schafer, *Discrete-Time Signal Processing*, 3rd ed.,
//!   §7.5). Its centre tap is the delay [`LINEAR_DELAY`]. The bands are complementary
//!   differences of those low passes: band 0 is the lowest low pass, band k the k-th low pass
//!   less the one below, the top band the delayed input less the highest low pass. So the
//!   bands add up to the input delayed by exactly [`LINEAR_LATENCY`], whatever the
//!   crossovers (perfect reconstruction by construction), and every band is linear in phase.
//! * The filters run as uniformly partitioned overlap-save convolution with a frequency-domain
//!   delay line, in hops of [`HOP`] frames (W. G. Gardner, "Efficient convolution without
//!   input-output delay", JAES 43(3), 1995; F. Wefers, *Partitioned convolution algorithms for
//!   real-time auralization*, RWTH Aachen 2015, ch. 5). Both channels share one complex FFT
//!   (left real, right imaginary): the filters are real, so the product's inverse is the left
//!   result in the real part and the right in the imaginary part.
//! * The window's transition is about 5.5 · 48000 / 4095 ≈ 65 Hz wide, so a crossover far below
//!   100 Hz is gentle; the bands still sum flat.
//!
//! A crossover that moves glides there a hop at a time, one crossover a hop, its filter's
//! spectra made again in place (about 33 FFTs of 256 points). Everything is allocated when
//! the bands are made, on the control side (they come to a rack with
//! [`crate::chain::Memory`]); [`LinearBands::split`] never allocates.

use crate::convolution::Fft;
use crate::splitter::{Branch, MAX_BANDS};

const FS: f64 = 48_000.0;
/// Each crossover's low pass, taps (odd: its centre is a whole frame).
pub const LINEAR_TAPS: usize = 4095;
/// The filters' own delay, frames.
pub const LINEAR_DELAY: usize = (LINEAR_TAPS - 1) / 2;
/// Frames gathered before each hop of the convolution.
pub const HOP: usize = 128;
const FFT: usize = 2 * HOP;
const PARTS: usize = LINEAR_TAPS.div_ceil(HOP);
/// How late the bands come out: the filters' delay and one hop.
pub const LINEAR_LATENCY: usize = LINEAR_DELAY + HOP;
/// The dry delay's ring (a power of two above the latency).
const RING: usize = 4096;
const XO: usize = MAX_BANDS - 1;

/// Linear-phase band splitting: up to [`MAX_BANDS`] bands, both channels.
pub struct LinearBands {
    fft: Fft,
    window: Box<[f32]>,
    taps: Box<[f32]>,
    /// Per crossover, per partition, its low pass's spectrum (scaled by 1 / FFT).
    h_re: Box<[f32]>,
    h_im: Box<[f32]>,
    /// The input's spectra, one per hop, newest at `fdl_at`.
    fdl_re: Box<[f32]>,
    fdl_im: Box<[f32]>,
    fdl_at: usize,
    /// The last two hops of input, left and right.
    input: [Box<[f32]>; 2],
    /// FFT scratch.
    re: Box<[f32]>,
    im: Box<[f32]>,
    /// Each crossover's low-passed hop, left and right: what is read out over the next hop.
    out: Box<[[[f32; HOP]; 2]; XO]>,
    /// The input, held back by the latency (for the top band).
    dry: Box<[[f32; RING]; 2]>,
    write: usize,
    /// Where in the hop the next frame goes.
    pos: usize,
    /// The crossovers the filters are made for, and where they glide.
    made: [f32; XO],
    to: [f32; XO],
    /// The crossover made again next, when several move.
    turn: usize,
}

impl std::fmt::Debug for LinearBands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LinearBands {:?}", self.made)
    }
}

/// The Blackman window over `n` points.
pub fn blackman(n: usize) -> Vec<f32> {
    let m = (n - 1) as f64;
    (0..n)
        .map(|i| {
            let x = std::f64::consts::TAU * i as f64 / m;
            (0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos()) as f32
        })
        .collect()
}

/// A windowed-sinc low pass at `freq` Hz into `taps` (as long as `window`, odd), its gain at
/// 0 Hz exactly 1. Pure arithmetic; no allocation.
pub fn low_pass_taps(freq: f32, window: &[f32], taps: &mut [f32]) {
    let n = window.len().min(taps.len());
    let d = (n - 1) / 2;
    let w = std::f64::consts::TAU * (freq as f64).clamp(1.0, 0.49 * FS) / FS;
    // sin(w m) by rotation, m = 1..=d.
    let (cw, sw) = (w.cos(), w.sin());
    let (mut c, mut s) = (1.0f64, 0.0f64);
    taps[d] = (w / std::f64::consts::PI) as f32 * window[d];
    for m in 1..=d {
        (c, s) = (c * cw - s * sw, s * cw + c * sw);
        let v = (s / (std::f64::consts::PI * m as f64)) as f32;
        taps[d + m] = v * window[d + m];
        taps[d - m] = v * window[d - m];
    }
    let sum: f64 = taps[..n].iter().map(|&v| v as f64).sum();
    if sum.abs() > 1e-9 {
        let k = (1.0 / sum) as f32;
        taps[..n].iter_mut().for_each(|v| *v *= k);
    }
}

impl LinearBands {
    /// Made on the control side (allocates), its crossovers at `freqs`.
    pub fn new(freqs: &[f32; XO]) -> Self {
        let mut b = Self {
            fft: Fft::new(FFT),
            window: blackman(LINEAR_TAPS).into_boxed_slice(),
            taps: vec![0.0; LINEAR_TAPS].into_boxed_slice(),
            h_re: vec![0.0; XO * PARTS * FFT].into_boxed_slice(),
            h_im: vec![0.0; XO * PARTS * FFT].into_boxed_slice(),
            fdl_re: vec![0.0; PARTS * FFT].into_boxed_slice(),
            fdl_im: vec![0.0; PARTS * FFT].into_boxed_slice(),
            fdl_at: 0,
            input: [
                vec![0.0; FFT].into_boxed_slice(),
                vec![0.0; FFT].into_boxed_slice(),
            ],
            re: vec![0.0; FFT].into_boxed_slice(),
            im: vec![0.0; FFT].into_boxed_slice(),
            out: Box::new([[[0.0; HOP]; 2]; XO]),
            dry: Box::new([[0.0; RING]; 2]),
            write: 0,
            pos: 0,
            made: *freqs,
            to: *freqs,
            turn: 0,
        };
        for (k, &f) in freqs.iter().enumerate() {
            b.make(k, f);
        }
        b
    }

    /// The crossovers it glides to.
    pub fn set(&mut self, freqs: &[f32; XO]) {
        self.to = *freqs;
    }

    /// Forgets the sound it holds and lands on its crossovers (a transport jump, a new layout).
    pub fn reset(&mut self) {
        self.fdl_re.fill(0.0);
        self.fdl_im.fill(0.0);
        for x in self.input.iter_mut() {
            x.fill(0.0);
        }
        *self.out = [[[0.0; HOP]; 2]; XO];
        *self.dry = [[0.0; RING]; 2];
        self.pos = 0;
        for k in 0..XO {
            if self.made[k] != self.to[k] {
                self.make(k, self.to[k]);
            }
        }
    }

    /// Crossover `k`'s spectra for a low pass at `freq`.
    fn make(&mut self, k: usize, freq: f32) {
        self.made[k] = freq;
        low_pass_taps(freq, &self.window, &mut self.taps);
        let scale = 1.0 / FFT as f32;
        for p in 0..PARTS {
            let from = p * HOP;
            let to = (from + HOP).min(LINEAR_TAPS);
            self.re.fill(0.0);
            self.im.fill(0.0);
            for (r, t) in self.re.iter_mut().zip(&self.taps[from..to]) {
                *r = *t * scale;
            }
            self.fft.forward(&mut self.re, &mut self.im);
            let at = (k * PARTS + p) * FFT;
            self.h_re[at..at + FFT].copy_from_slice(&self.re);
            self.h_im[at..at + FFT].copy_from_slice(&self.im);
        }
    }

    /// One crossover a hop glides toward where it goes (about a fifth of an octave a hop at
    /// most, so a sweep is a run of small steps).
    fn glide(&mut self, xo: usize) {
        for _ in 0..xo {
            let k = self.turn % xo;
            self.turn = self.turn.wrapping_add(1);
            let (a, b) = (self.made[k], self.to[k]);
            if a == b {
                continue;
            }
            let step = (b / a).clamp(0.87, 1.15);
            let next = if (b / a - 1.0).abs() < 0.01 {
                b
            } else {
                a * step
            };
            self.make(k, next);
            return;
        }
    }

    /// Runs one hop of the convolution: the last two hops of input through the first `xo`
    /// crossovers' low passes, into `out`.
    fn hop(&mut self, xo: usize) {
        self.re.copy_from_slice(&self.input[0]);
        self.im.copy_from_slice(&self.input[1]);
        self.fft.forward(&mut self.re, &mut self.im);
        let at = self.fdl_at * FFT;
        self.fdl_re[at..at + FFT].copy_from_slice(&self.re);
        self.fdl_im[at..at + FFT].copy_from_slice(&self.im);
        for k in 0..xo {
            self.re.fill(0.0);
            self.im.fill(0.0);
            for p in 0..PARTS {
                let x = ((self.fdl_at + PARTS - p) % PARTS) * FFT;
                let h = (k * PARTS + p) * FFT;
                mac(
                    &mut self.re,
                    &mut self.im,
                    &self.fdl_re[x..x + FFT],
                    &self.fdl_im[x..x + FFT],
                    &self.h_re[h..h + FFT],
                    &self.h_im[h..h + FFT],
                );
            }
            self.fft.inverse_unscaled(&mut self.re, &mut self.im);
            self.out[k][0].copy_from_slice(&self.re[HOP..]);
            self.out[k][1].copy_from_slice(&self.im[HOP..]);
        }
        self.fdl_at = (self.fdl_at + 1) % PARTS;
        for x in self.input.iter_mut() {
            x.copy_within(HOP.., 0);
        }
        for v in self.out.iter_mut().flatten().flatten() {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
    }

    /// Splits `l`/`r` into `bands` bands (2..=MAX_BANDS) in `branches`, `n` frames.
    pub fn split(
        &mut self,
        l: &[f32],
        r: &[f32],
        branches: &mut [Branch; MAX_BANDS],
        bands: usize,
        n: usize,
    ) {
        let xo = bands.clamp(2, MAX_BANDS) - 1;
        for i in 0..n {
            let p = self.pos;
            self.input[0][HOP + p] = l[i];
            self.input[1][HOP + p] = r[i];
            let w = self.write;
            self.dry[0][w] = l[i];
            self.dry[1][w] = r[i];
            let late = (w + RING - LINEAR_LATENCY) & (RING - 1);
            self.write = (w + 1) & (RING - 1);
            for ch in 0..2 {
                let mut below = 0.0;
                for k in 0..xo {
                    let lp = self.out[k][ch][p];
                    let b = &mut branches[k];
                    if ch == 0 {
                        b.l[i] = lp - below;
                    } else {
                        b.r[i] = lp - below;
                    }
                    below = lp;
                }
                let top = self.dry[ch][late] - below;
                let b = &mut branches[xo];
                if ch == 0 {
                    b.l[i] = top;
                } else {
                    b.r[i] = top;
                }
            }
            self.pos += 1;
            if self.pos == HOP {
                self.pos = 0;
                self.hop(xo);
                self.glide(xo);
            }
        }
    }
}

/// a += x h over complex bins (real and imaginary parts apart).
#[inline(always)]
fn mac(ar: &mut [f32], ai: &mut [f32], xr: &[f32], xi: &[f32], hr: &[f32], hi: &[f32]) {
    let n = ar.len();
    let (ai, xr, xi, hr, hi) = (&mut ai[..n], &xr[..n], &xi[..n], &hr[..n], &hi[..n]);
    for k in 0..n {
        ar[k] += xr[k] * hr[k] - xi[k] * hi[k];
        ai[k] += xr[k] * hi[k] + xi[k] * hr[k];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_low_pass_has_unity_at_dc_and_half_at_its_crossover() {
        let w = blackman(LINEAR_TAPS);
        let mut t = vec![0.0; LINEAR_TAPS];
        low_pass_taps(1000.0, &w, &mut t);
        let gain = |f: f64| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (n, &v) in t.iter().enumerate() {
                let p = std::f64::consts::TAU * f * n as f64 / FS;
                re += v as f64 * p.cos();
                im -= v as f64 * p.sin();
            }
            (re * re + im * im).sqrt()
        };
        assert!((gain(0.0) - 1.0).abs() < 1e-5);
        assert!((gain(1000.0) - 0.5).abs() < 0.01, "{}", gain(1000.0));
        assert!(gain(1200.0) < 0.01, "{}", gain(1200.0));
        assert!((gain(800.0) - 1.0).abs() < 0.01);
        // Symmetric: linear in phase.
        for m in 0..LINEAR_DELAY {
            assert_eq!(t[m], t[LINEAR_TAPS - 1 - m]);
        }
    }
}
