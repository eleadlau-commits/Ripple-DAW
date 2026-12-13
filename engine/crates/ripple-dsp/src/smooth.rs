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
