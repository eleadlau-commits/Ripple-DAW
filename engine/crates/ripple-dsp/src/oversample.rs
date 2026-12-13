//! 2x and 4x oversampling around a curve (a saturator's): two halfband stages, windowed-sinc
//! designs (Kaiser window, beta 8 and 7), polyphase as in Crochiere & Rabiner, "Multirate
//! Digital Signal Processing" (1983): a halfband's every other tap is zero, so each output costs
//! half the taps. The rates named below are at Ripple's standard 48 kHz; the filters are
//! relative to the rate, so they hold at any rate.

/// The 96 kHz stage's taps: the even-indexed taps of a 63-tap halfband (Kaiser, beta 8); its
/// centre tap is 0.5 and the other odd ones zero. Flat to 0.001 dB below 20 kHz, -80 dB from
/// 28 kHz, so nothing the curve makes above 28 kHz folds back below 20 kHz.
#[allow(clippy::excessive_precision)]
const HALFBAND_A: [f32; 32] = [
    -2.4015252437e-05,
    1.0903623056e-04,
    -2.9356008100e-04,
    6.3810637544e-04,
    -1.2220760032e-03,
    2.1459085711e-03,
    -3.5344143021e-03,
    5.5436470172e-03,
    -8.3762104292e-03,
    1.2315583035e-02,
    -1.7804700212e-02,
    2.5637685282e-02,
    -3.7489381568e-02,
    5.7724044394e-02,
    -1.0244250878e-01,
    3.1707287210e-01,
    3.1707287210e-01,
    -1.0244250878e-01,
    5.7724044394e-02,
    -3.7489381568e-02,
    2.5637685282e-02,
    -1.7804700212e-02,
    1.2315583035e-02,
    -8.3762104292e-03,
    5.5436470172e-03,
    -3.5344143021e-03,
    2.1459085711e-03,
    -1.2220760032e-03,
    6.3810637544e-04,
    -2.9356008100e-04,
    1.0903623056e-04,
    -2.4015252437e-05,
];

/// The 192 kHz stage's: a 23-tap halfband (Kaiser, beta 7), -76 dB from 76 kHz (all it must
/// stop: the 96 kHz stage has already kept the sound below 28 kHz).
#[allow(clippy::excessive_precision)]
const HALFBAND_B: [f32; 12] = [
    -1.7161828267e-04,
    2.4218127561e-03,
    -1.0517505443e-02,
    3.1470200683e-02,
    -8.3021369318e-02,
    3.0984841793e-01,
    3.0984841793e-01,
    -8.3021369318e-02,
    3.1470200683e-02,
    -1.0517505443e-02,
    2.4218127561e-03,
    -1.7161828267e-04,
];

/// The most frames [`Oversampler::run`] takes at once.
pub const OS_BLOCK: usize = 64;

/// out[i] += Σ taps[j] s[i + h - 1 - j] (h taps, an even number), using the taps' symmetry
/// (taps[j] = taps[h - 1 - j]): each pair of inputs a tap shares is added first, so half the
/// multiplies and half the passes over `out`. Tap by tap across the block, so the inner loop
/// vectorises.
#[inline]
fn fold(taps: &[f32], s: &[f32], out: &mut [f32]) {
    let (h, n) = (taps.len(), out.len());
    debug_assert!(h % 2 == 0);
    for j in 0..h / 2 {
        let t = taps[j];
        let (a, b) = (&s[h - 1 - j..h - 1 - j + n], &s[j..j + n]);
        for ((y, x), z) in out.iter_mut().zip(a).zip(b) {
            *y += t * (x + z);
        }
    }
}

/// Doubles the rate of `x` into `out` (twice as long) through a halfband of `taps.len()` even
/// taps; `hist` holds the last `taps.len() - 1` inputs between calls. The filtered (even)
/// outputs are worked out tap by tap across the whole block, so the inner loop vectorises;
/// the odd ones land on an input (the centre tap, 0.5, times the zero-stuffing gain 2).
fn up(taps: &[f32], hist: &mut [f32], x: &[f32], out: &mut [f32]) {
    let (h, n) = (taps.len(), x.len());
    let mut s = [0.0f32; 2 * OS_BLOCK + 32];
    s[..h - 1].copy_from_slice(hist);
    s[h - 1..h - 1 + n].copy_from_slice(x);
    let mut even = [0.0f32; 2 * OS_BLOCK];
    let even = &mut even[..n];
    fold(taps, &s, even);
    let centre = &s[h - 1 - (h - 2) / 2..];
    for i in 0..n {
        out[2 * i] = 2.0 * even[i];
        out[2 * i + 1] = centre[i];
    }
    hist.copy_from_slice(&s[n..n + h - 1]);
}

/// Halves the rate of `v` into `out` (half as long); `even` holds the last `taps.len() - 1`
/// even inputs between calls, `odd` the last `taps.len() / 2` odd ones.
fn down(taps: &[f32], even: &mut [f32], odd: &mut [f32], v: &[f32], out: &mut [f32]) {
    let (h, n) = (taps.len(), v.len() / 2);
    let (mut e, mut o) = ([0.0f32; 2 * OS_BLOCK + 32], [0.0f32; 2 * OS_BLOCK + 32]);
    e[..h - 1].copy_from_slice(even);
    o[..h / 2].copy_from_slice(odd);
    for i in 0..n {
        e[h - 1 + i] = v[2 * i];
        o[h / 2 + i] = v[2 * i + 1];
    }
    let out = &mut out[..n];
    for (y, x) in out.iter_mut().zip(&o[..n]) {
        *y = 0.5 * x;
    }
    fold(taps, &e, out);
    even.copy_from_slice(&e[n..n + h - 1]);
    odd.copy_from_slice(&o[n..n + h / 2]);
}

/// One channel's 2x and 4x oversampling around a curve.
#[derive(Debug, Clone, Copy)]
pub struct Oversampler {
    a_up: [f32; 31],
    a_even: [f32; 31],
    a_odd: [f32; 16],
    b_up: [f32; 11],
    b_even: [f32; 11],
    b_odd: [f32; 6],
    /// One 96 kHz frame of delay after the 192 kHz stage, so 4x is a whole number of frames late.
    pad: f32,
}

impl Default for Oversampler {
    fn default() -> Self {
        Self {
            a_up: [0.0; 31],
            a_even: [0.0; 31],
            a_odd: [0.0; 16],
            b_up: [0.0; 11],
            b_even: [0.0; 11],
            b_odd: [0.0; 6],
            pad: 0.0,
        }
    }
}

/// How many frames late 2x and 4x oversampling make the sound.
pub const OVERSAMPLE_LATENCY: [usize; 2] = [31, 37];

impl Oversampler {
    /// Runs `x` (at most [`OS_BLOCK`] frames) through `shape` at `factor` (2 or 4) times the
    /// rate, in place; `shape` gets the whole oversampled block.
    pub fn run(&mut self, factor: u32, x: &mut [f32], mut shape: impl FnMut(&mut [f32])) {
        let n = x.len().min(OS_BLOCK);
        let x = &mut x[..n];
        let mut a = [0.0f32; 2 * OS_BLOCK];
        let a = &mut a[..2 * n];
        up(&HALFBAND_A, &mut self.a_up, x, a);
        if factor >= 4 {
            let mut b = [0.0f32; 4 * OS_BLOCK];
            let b = &mut b[..4 * n];
            up(&HALFBAND_B, &mut self.b_up, a, b);
            shape(b);
            down(&HALFBAND_B, &mut self.b_even, &mut self.b_odd, b, a);
            // A frame (at 96 kHz) later.
            let last = a[2 * n - 1];
            a.copy_within(0..2 * n - 1, 1);
            a[0] = self.pad;
            self.pad = last;
        } else {
            shape(a);
        }
        down(&HALFBAND_A, &mut self.a_even, &mut self.a_odd, a, x);
    }

    /// The frames `factor` makes the sound late (0 for 1).
    pub fn latency(factor: u32) -> usize {
        match factor {
            0 | 1 => 0,
            2 | 3 => OVERSAMPLE_LATENCY[0],
            _ => OVERSAMPLE_LATENCY[1],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin())
            .collect()
    }

    #[test]
    fn the_folded_halfbands_match_the_tap_by_tap_sums() {
        for taps in [&HALFBAND_A[..], &HALFBAND_B[..]] {
            let h = taps.len();
            for j in 0..h {
                assert_eq!(taps[j], taps[h - 1 - j], "the taps are symmetric");
            }
            let n = 2 * OS_BLOCK;
            let x: Vec<f32> = (0..n + h)
                .map(|i| (i as f32 * 0.731).sin() * 0.9 + (i as f32 * 2.3).cos() * 0.3)
                .collect();
            let mut want = vec![0.25f32; n];
            for (j, &t) in taps.iter().enumerate() {
                for (i, y) in want.iter_mut().enumerate() {
                    *y += t * x[i + h - 1 - j];
                }
            }
            let mut got = vec![0.25f32; n];
            fold(taps, &x, &mut got);
            for (g, w) in got.iter().zip(&want) {
                assert!((g - w).abs() < 1e-6, "{g} vs {w}");
            }
        }
    }

    #[test]
    fn oversampling_passes_the_audio_band_flat_and_on_time() {
        for factor in [2, 4] {
            let mut o = Oversampler::default();
            let late = Oversampler::latency(factor);
            let x = sine(5000.0, 0.5, 4800);
            let mut y = x.clone();
            for c in y.chunks_mut(50) {
                o.run(factor, c, |_| {});
            }
            // A straight curve: the same sine, `late` frames later.
            let err = (1000..4800)
                .map(|i| (y[i] - x[i - late]).abs())
                .fold(0.0f32, f32::max);
            assert!(err < 2e-3, "{factor}x off by {err}");
        }
    }

    #[test]
    fn oversampling_keeps_a_clipped_high_note_clean() {
        // A hard-clipped 9 kHz sine makes harmonics at 27, 45, 63 kHz...: at 48 kHz they fold
        // back to 21, 3, 15 kHz. Oversampled, only what is left after the halfbands folds.
        let x = sine(9000.0, 0.9, 48_000);
        let clip = |s: f32| (s * 4.0).clamp(-1.0, 1.0);
        let alias = |y: &[f32]| {
            // Energy at 3 kHz (the fold of 45 kHz), by correlation.
            let (mut c, mut s) = (0.0f64, 0.0f64);
            for (i, v) in y.iter().enumerate().skip(4800) {
                let w = std::f64::consts::TAU * 3000.0 * i as f64 / 48_000.0;
                c += *v as f64 * w.cos();
                s += *v as f64 * w.sin();
            }
            ((c * c + s * s).sqrt() * 2.0 / (y.len() - 4800) as f64) as f32
        };
        let plain: Vec<f32> = x.iter().map(|&v| clip(v)).collect();
        let mut o = Oversampler::default();
        let mut four = x.clone();
        for c in four.chunks_mut(64) {
            o.run(4, c, |b| b.iter_mut().for_each(|v| *v = clip(*v)));
        }
        let (a1, a4) = (alias(&plain), alias(&four));
        assert!(a1 > 0.01, "plain clipping aliases: {a1}");
        assert!(20.0 * (a4 / a1).log10() < -30.0, "{a1} → {a4}");
    }
}
