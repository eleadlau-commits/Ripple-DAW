//! Small pieces the effects share: a fixed array of floats that defaults at any length, a fast
//! noise source, the arithmetic every rate-aware device uses to keep a time constant or a
//! length the same at another rate, and the DSP helpers they always found here.
//!
//! (Effects round two, codes 16 to 21, were first written here; each is now a file of its own
//! in [`crate::kinds`]: Echo, Drum Buss, Roar, Shifter, Vocoder and Hybrid Reverb.)

/// A fixed array of floats that can be defaulted at any length.
#[derive(Debug, Clone, Copy)]
pub struct Floats<const N: usize>(pub [f32; N]);

impl<const N: usize> Default for Floats<N> {
    fn default() -> Self {
        Floats([0.0; N])
    }
}

/// A fast pseudo-random generator (xorshift32, Marsaglia 2003), -1..1.
#[derive(Debug, Clone, Copy)]
pub struct Noise(pub u32);

impl Default for Noise {
    fn default() -> Self {
        Noise(0x9e37_79b9)
    }
}

impl Noise {
    #[inline]
    pub fn sample(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// A per-frame smoothing step `a` (`y += a (x - y)`) tuned at the standard rate, as the same
/// time constant at sample rate `fs`: `a` itself at the standard rate.
#[inline]
pub fn rescale_step(a: f32, fs: f32) -> f32 {
    if fs == crate::SAMPLE_RATE as f32 {
        a
    } else {
        1.0 - (1.0 - a).powf(crate::SAMPLE_RATE as f32 / fs)
    }
}

/// A length in frames at the standard rate as the same time at sample rate `fs`, rounded
/// (`frames` itself at the standard rate).
#[inline]
pub fn frames_at(frames: usize, fs: f32) -> usize {
    ripple_dsp::interp::scale_frames(frames as f64, fs).round() as usize
}

pub use ripple_dsp::gain::flush;
pub use ripple_dsp::interp::{hermite, note_hz, read_ring};
pub use ripple_dsp::smooth::one_pole;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_helpers_keep_the_standard_rate_and_the_time_elsewhere() {
        assert_eq!(rescale_step(0.45, 48_000.0), 0.45);
        assert_eq!(frames_at(1557, 48_000.0), 1557);
        assert_eq!(frames_at(1000, 96_000.0), 2000);
        assert_eq!(frames_at(1000, 44_100.0), 919);
        // Two steps at 96 kHz leave what one did at 48 kHz.
        let a = rescale_step(0.45, 96_000.0);
        assert!(((1.0 - a) * (1.0 - a) - 0.55).abs() < 1e-6);
    }

    #[test]
    fn hermite_passes_through_its_points_and_lines() {
        assert_eq!(hermite(0.0, 1.0, 2.0, 3.0, 0.0), 1.0);
        assert!((hermite(0.0, 1.0, 2.0, 3.0, 1.0) - 2.0).abs() < 1e-6);
        assert!((hermite(0.0, 1.0, 2.0, 3.0, 0.5) - 1.5).abs() < 1e-6);
    }

    #[test]
    fn ring_reads_whole_and_fractional_delays() {
        let mut buf = vec![0.0f32; 16];
        for (i, v) in buf.iter_mut().enumerate() {
            *v = i as f32;
        }
        // Written up to index 9 (the next write is 10): 1 frame back is 9.
        assert_eq!(read_ring(&buf, 10, 1.0), 9.0);
        assert_eq!(read_ring(&buf, 10, 4.0), 6.0);
        assert!((read_ring(&buf, 10, 2.5) - 7.5).abs() < 1e-5);
    }
}
