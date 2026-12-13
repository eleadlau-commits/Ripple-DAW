//! The short-time transform that Spectral Time ([`crate::kinds::spectral_time`]), Spectral
//! Resonator ([`crate::kinds::spectral_resonator`]) and Spectral Blur
//! ([`crate::kinds::spectral_blur`]) run on, and what they share.
//!
//! Each runs a short-time Fourier transform ([`Stft`]): frames of [`N`] frames under a Hann
//! window, a new one every [`HOP`] (four times overlapped), changed in the frequency domain,
//! transformed back and overlap-added under the same window (weighted overlap-add; J. B. Allen,
//! "Short term spectral analysis, synthesis, and modification by discrete Fourier transform",
//! IEEE Trans. ASSP 25(3), 1977; J. O. Smith, *Spectral Audio Signal Processing*, CCRMA 2011).
//! Untouched, the output is the input exactly, [`N`] frames late (reported as the device's
//! latency, so the engine lines it up). Both channels share one complex FFT (the left in the
//! real part, the right in the imaginary part, split by conjugate symmetry), the same trick as
//! [`crate::convolution`].
//!
//! **Spectral Time** freezes and delays the spectrum:
//! * the freezer holds a frame: each bin keeps its level and its phase turns on at the bin's
//!   true frequency, measured from the two frames before the freeze (the phase vocoder: J. L.
//!   Flanagan and R. M. Golden, "Phase vocoder", Bell System Technical Journal 45, 1966; M.
//!   Dolson, "The phase vocoder: a tutorial", Computer Music Journal 10(4), 1986). The phase
//!   turns by multiplying with a fixed unit rotor per bin, so a held frame costs no sine or
//!   cosine; it fades in and out over `fade`, and can refreeze on the beat;
//! * the delay holds past frames in a ring and gives each bin its own delay (whole hops): the
//!   time, tilted so the highs come sooner or later, sprayed at random per bin, limited by a
//!   mask to the highs or the lows, the left and right spread apart, with feedback that shifts
//!   the spectrum up or down on each pass (the spectral delay of e.g. "Spectral delays",
//!   in V. Verfaille, U. Zölzer, D. Arfib, "Adaptive Digital Audio Effects (A-DAFx)", IEEE
//!   Trans. ASLP 14(5), 2006, and Zölzer (ed.), *DAFX*, 2nd ed., ch. 7).
//!
//! **Spectral Resonator** makes the input ring at a pitch: the input's spectrum, shifted, is
//! weighed by a comb of harmonic peaks (`harmonics` partials of the pitch, stretched, tilted,
//! up to four unison voices detuned), and each bin's level holds on and decays (`decay`) when the
//! input falls. Each bin resynthesises at the frequency of the partial it belongs to (its phase
//! turned by that partial's rotor), so the resonance is a clean tone rather than the input's
//! noise. The pitch is a MIDI note number, which automation and MIDI mapping can move.
//!
//! Everything (frames, rings, rotors) is made with the device; nothing is allocated while it
//! runs. The rotors and masks are worked out when a setting changes.

use crate::convolution::Fft;
use crate::SAMPLE_RATE;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Spreads the devices' frames over the blocks: each new one starts its hop a step on, so the
/// tracks' transforms don't all land in the same block.
static STAGGER: AtomicUsize = AtomicUsize::new(0);

/// The standard rate.
const FS: f32 = SAMPLE_RATE as f32;
/// The frame and hop, frames.
pub const N: usize = 2048;
pub const HOP: usize = N / 4;
/// Bins 0..=N/2.
pub const BINS: usize = N / 2 + 1;
/// The overlap-add's gain with a Hann window on both sides, four times overlapped: 3/8 · 4.
const OLA: f32 = 1.5;

/// The short-time transform's buffers and the overlap-add.
pub struct Stft {
    fft: Fft,
    win: Box<[f32]>,
    input: [Box<[f32]>; 2],
    out: [Box<[f32]>; 2],
    re: Box<[f32]>,
    im: Box<[f32]>,
    /// The next input write (also the oldest input) and the next output.
    w: usize,
    o: usize,
    pub(crate) count: usize,
}

impl std::fmt::Debug for Stft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Stft")
    }
}

/// One frame's spectra, bins 0..=N/2, per channel (real and imaginary parts apart).
pub struct Spectra {
    pub re: [Box<[f32]>; 2],
    pub im: [Box<[f32]>; 2],
}

impl Default for Spectra {
    fn default() -> Self {
        let z = || vec![0.0f32; BINS].into_boxed_slice();
        Self {
            re: [z(), z()],
            im: [z(), z()],
        }
    }
}

impl Default for Stft {
    fn default() -> Self {
        let z = || vec![0.0f32; N].into_boxed_slice();
        Self {
            fft: Fft::new(N),
            win: (0..N)
                .map(|n| 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / N as f64).cos() as f32)
                .collect(),
            input: [z(), z()],
            out: [z(), z()],
            re: z(),
            im: z(),
            w: 0,
            o: 0,
            count: (STAGGER.fetch_add(1, Ordering::Relaxed) * 128 + 64) % HOP,
        }
    }
}

impl Stft {
    /// Runs a block: the output is the frames, changed by `change` (given the spectra and the
    /// frame's position in the block), N frames late; `dry` gets the input N frames late.
    pub fn run(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        dry: &mut [[f32; 2]],
        spec: &mut Spectra,
        mut change: impl FnMut(&mut Spectra, usize),
    ) {
        let mask = N - 1;
        for i in 0..left.len().min(right.len()) {
            let w = self.w;
            dry[i] = [self.input[0][w], self.input[1][w]];
            self.input[0][w] = left[i];
            self.input[1][w] = right[i];
            self.w = (w + 1) & mask;
            let o = self.o;
            left[i] = self.out[0][o];
            right[i] = self.out[1][o];
            self.out[0][o] = 0.0;
            self.out[1][o] = 0.0;
            self.o = (o + 1) & mask;
            self.count += 1;
            if self.count == HOP {
                self.count = 0;
                self.frame(spec, i, &mut change);
            }
        }
    }

    fn frame(
        &mut self,
        spec: &mut Spectra,
        at: usize,
        change: &mut impl FnMut(&mut Spectra, usize),
    ) {
        let mask = N - 1;
        let (re, im) = (&mut self.re, &mut self.im);
        for n in 0..N {
            let j = (self.w + n) & mask;
            re[n] = self.input[0][j] * self.win[n];
            im[n] = self.input[1][j] * self.win[n];
        }
        self.fft.forward(re, im);
        for k in 0..BINS {
            let j = (N - k) & mask;
            let (a, b, c, d) = (re[k], im[k], re[j], im[j]);
            spec.re[0][k] = 0.5 * (a + c);
            spec.im[0][k] = 0.5 * (b - d);
            spec.re[1][k] = 0.5 * (b + d);
            spec.im[1][k] = -0.5 * (a - c);
        }
        change(spec, at);
        // Back: Y = L + iR, with the upper half from conjugate symmetry.
        for k in 0..BINS {
            re[k] = spec.re[0][k] - spec.im[1][k];
            im[k] = spec.im[0][k] + spec.re[1][k];
        }
        for k in BINS..N {
            let j = N - k;
            re[k] = spec.re[0][j] + spec.im[1][j];
            im[k] = -spec.im[0][j] + spec.re[1][j];
        }
        self.fft.inverse_unscaled(re, im);
        let scale = 1.0 / (N as f32 * OLA);
        for n in 0..N {
            let j = (self.o + n) & mask;
            let g = self.win[n] * scale;
            self.out[0][j] += re[n] * g;
            self.out[1][j] += im[n] * g;
        }
    }
}

/// A bin's centre frequency, Hz.
#[inline]
pub fn bin_hz(k: usize) -> f32 {
    bin_hz_at(k, FS)
}

/// [`bin_hz`] at sample rate `fs`.
#[inline]
pub fn bin_hz_at(k: usize, fs: f32) -> f32 {
    k as f32 * fs / N as f32
}

/// The phase a bin's true frequency turns by over a hop, from its phase in two frames a hop
/// apart (the phase vocoder's instantaneous frequency): the expected turn plus the deviation
/// wrapped to ±π.
pub fn hop_turn(k: usize, before: f32, now: f32) -> f32 {
    let pi = std::f32::consts::PI;
    let expected = std::f32::consts::TAU * k as f32 * HOP as f32 / N as f32;
    let mut dev = now - before - expected;
    dev -= std::f32::consts::TAU * ((dev + pi) / std::f32::consts::TAU).floor();
    expected + dev
}

// The hop is a quarter of the frame, so a bin's expected turn over a hop is a whole number of
// quarter turns: [`hop_rotor`] relies on it.
const _: () = assert!(N == 4 * HOP);

/// The unit rotor (cos, sin) of [`hop_turn`]`(k, arg before, arg now)`, made without atan2, sin
/// or cos: the expected turn is a whole number of quarter turns (HOP = N/4) and the deviation is
/// wrapped by whole turns, so the turn is the phase difference itself, mod 2π; its rotor is
/// `now · conj(before)`, both made unit. A zero (or not finite) value counts as phase 0, as
/// atan2 gives for zero.
#[inline]
pub fn hop_rotor(before: [f32; 2], now: [f32; 2]) -> [f32; 2] {
    let unit = |[re, im]: [f32; 2]| {
        let m = (re * re + im * im).sqrt();
        if m > 0.0 && m.is_finite() {
            [re / m, im / m]
        } else {
            [1.0, 0.0]
        }
    };
    let ([a, b], [c, d]) = (unit(now), unit(before));
    [a * c + b * d, b * c - a * d]
}

/// A fixed pseudo-random value 0..1 for bin `k` (a hash: the same every time).
pub(crate) fn bin_random(k: usize, seed: u32) -> f32 {
    let mut x = (k as u32).wrapping_mul(0x9e37_79b9) ^ seed;
    x ^= x >> 16;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^= x >> 16;
    x as f32 / u32::MAX as f32
}

// The devices, in files of their own; here too, where they always were.
pub use crate::kinds::spectral_resonator::{
    partial_ratio, SpectralResonator, SpectralResonatorSettings, PARTIALS,
    SPECTRAL_RESONATOR_FLOATS, UNISON,
};
pub use crate::kinds::spectral_time::{
    bin_delay, SpectralTime, SpectralTimeSettings, HISTORY, SPECTRAL_TIME_FLOATS,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hop_turns_recover_a_bins_true_frequency() {
        // A 1000 Hz sine: bin 42.67; near bin 43 its phase turns 2π·1000·HOP/FS a hop.
        let want = std::f32::consts::TAU * 1000.0 * HOP as f32 / FS;
        let before = 0.3f32;
        let now = before + want;
        let wrap = |x: f32| x - std::f32::consts::TAU * (x / std::f32::consts::TAU).round();
        let got = hop_turn(43, wrap(before), wrap(now));
        assert!((wrap(got - want)).abs() < 1e-4);
        assert!((got - want).abs() < 0.1, "{got} {want}");
    }

    #[test]
    fn hop_rotors_turn_as_the_phase_vocoders_turns_do() {
        let mut x = 0x2545_f491u32;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as f32 / u32::MAX as f32
        };
        for _ in 0..20_000 {
            let k = (rnd() * (BINS - 1) as f32) as usize;
            let before = [rnd() - 0.5, rnd() - 0.5];
            let now = [rnd() - 0.5, rnd() - 0.5];
            let turn = hop_turn(k, before[1].atan2(before[0]), now[1].atan2(now[0]));
            let [p, q] = hop_rotor(before, now);
            // hop_turn's own rounding grows with k (its expected turn reaches 1,600 rad).
            assert!((p - turn.cos()).abs() < 2e-4, "{k}: {p} {}", turn.cos());
            assert!((q - turn.sin()).abs() < 2e-4, "{k}: {q} {}", turn.sin());
            assert!((p * p + q * q - 1.0).abs() < 1e-5);
        }
        // Zero is phase 0, as atan2 has it.
        let turn = hop_turn(3, 0.0, 0.7f32.atan2(0.2));
        let [p, q] = hop_rotor([0.0, 0.0], [0.2, 0.7]);
        assert!((p - turn.cos()).abs() < 1e-5 && (q - turn.sin()).abs() < 1e-5);
        assert_eq!(hop_rotor([0.0, 0.0], [0.0, 0.0]), [1.0, 0.0]);
        assert_eq!(hop_rotor([f32::NAN, 0.0], [0.0, 0.0]), [1.0, 0.0]);
    }
}
