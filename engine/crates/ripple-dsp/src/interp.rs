//! Reading between samples, and pitch.

/// A 4-point, 3rd-order Hermite interpolation between `x1` and `x2` at `t` (0..1), from
/// Olli Niemitalo's "Polynomial Interpolators for High-Quality Resampling of Oversampled Audio"
/// (2001).
#[inline]
pub fn hermite(x0: f32, x1: f32, x2: f32, x3: f32, t: f32) -> f32 {
    let c1 = 0.5 * (x2 - x0);
    let c2 = x0 - 2.5 * x1 + 2.0 * x2 - 0.5 * x3;
    let c3 = 0.5 * (x3 - x0) + 1.5 * (x1 - x2);
    ((c3 * t + c2) * t + c1) * t + x1
}

/// Reads a power-of-two ring `buf` `delay` frames (fractional, at least 1) behind `write`.
#[inline]
pub fn read_ring(buf: &[f32], write: usize, delay: f32) -> f32 {
    let mask = buf.len() - 1;
    let d = delay.max(1.0);
    let whole = d as usize;
    let t = d - whole as f32;
    // Reading back from `write - whole` towards older samples as t grows.
    let i1 = write.wrapping_sub(whole) & mask;
    let i0 = (i1 + 1) & mask;
    let i2 = i1.wrapping_sub(1) & mask;
    let i3 = i1.wrapping_sub(2) & mask;
    hermite(buf[i0], buf[i1], buf[i2], buf[i3], t)
}

/// The frequency of a MIDI note.
#[inline]
pub fn note_hz(note: f32) -> f32 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

/// The length of a power-of-two ring that holds at sample rate `fs` what `frames` hold at the
/// standard rate ([`crate::STANDARD_RATE`]); `frames` itself at the standard rate when it is a
/// power of two.
pub fn ring_for(frames: usize, fs: f32) -> usize {
    ((frames as f64 * fs as f64 / crate::STANDARD_RATE as f64).ceil() as usize)
        .max(1)
        .next_power_of_two()
}

/// `frames` at the standard rate ([`crate::STANDARD_RATE`]) as frames at sample rate `fs` (the
/// same time): exactly `frames` at the standard rate.
#[inline]
pub fn scale_frames(frames: f64, fs: f32) -> f64 {
    frames * fs as f64 / crate::STANDARD_RATE as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_keep_their_length_at_the_standard_rate_and_grow_with_the_rate() {
        assert_eq!(ring_for(1 << 18, 48_000.0), 1 << 18);
        assert_eq!(ring_for(1 << 17, 96_000.0), 1 << 18);
        assert_eq!(ring_for(1 << 17, 44_100.0), 1 << 17);
        assert_eq!(scale_frames(14_400.0, 48_000.0), 14_400.0);
        assert_eq!(scale_frames(14_400.0, 96_000.0), 28_800.0);
    }
}
