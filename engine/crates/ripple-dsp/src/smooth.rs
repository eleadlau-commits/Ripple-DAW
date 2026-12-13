//! Smoothing: one-pole coefficients for a time constant, and linear glides across a block.

/// The one-pole smoothing coefficient for a time constant of `ms`, at the standard rate
/// ([`crate::STANDARD_RATE`]).
#[inline]
pub fn coef_ms(ms: f32) -> f32 {
    coef_ms_at(ms, crate::STANDARD_RATE as f32)
}

/// The one-pole smoothing coefficient for a time constant of `ms` at sample rate `fs`.
#[inline]
pub fn coef_ms_at(ms: f32, fs: f32) -> f32 {
    let frames = (ms.max(0.01) * 0.001 * fs).max(1.0);
    (-1.0 / frames).exp()
}

/// The per-frame step that takes `from` to `to` over `n` frames, reaching it on the last.
#[inline]
pub fn glide_step(from: f32, to: f32, n: usize) -> f32 {
    if n == 0 {
        0.0
    } else {
        (to - from) / n as f32
    }
}

/// A one-pole low pass's coefficient for a cutoff (Hz): y += a (x - y). At the standard rate.
#[inline]
pub fn one_pole(freq: f32) -> f32 {
    one_pole_at(freq, crate::STANDARD_RATE as f32)
}

/// [`one_pole`] at sample rate `fs`.
#[inline]
pub fn one_pole_at(freq: f32, fs: f32) -> f32 {
    1.0 - (-std::f32::consts::TAU * freq.max(1.0) / fs).exp()
}

/// The pole of the DC blockers after a drive stage (`y = x - x1 + pole * y1`), about 5 Hz at
/// sample rate `fs`: 0.999 35 at 48 kHz.
#[inline]
pub fn dc_pole(fs: f32) -> f32 {
    (1.0 - 31.2 / fs as f64) as f32
}

/// A one-pole coefficient (`y = x + pole * y1`) tuned at the standard rate, as the same time
/// constant at sample rate `fs`: `pole` itself at the standard rate.
#[inline]
pub fn rescale_pole(pole: f32, fs: f32) -> f32 {
    if fs == crate::STANDARD_RATE as f32 {
        pole
    } else {
        pole.powf(crate::STANDARD_RATE as f32 / fs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_standard_rate_gives_the_constants_devices_had() {
        assert_eq!(dc_pole(48_000.0), 0.999_35);
        assert_eq!(coef_ms(10.0), coef_ms_at(10.0, 48_000.0));
        assert_eq!(one_pole(1000.0), one_pole_at(1000.0, 48_000.0));
        assert_eq!(rescale_pole(0.9993, 48_000.0), 0.9993);
        // The same decay per second at twice the rate.
        let p = rescale_pole(0.9993, 96_000.0);
        assert!((p * p - 0.9993).abs() < 1e-6);
    }
}
