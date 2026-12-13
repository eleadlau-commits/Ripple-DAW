//! Decibels and gains, exact and fast, and the soft clip drive uses.

/// Decibels to a gain.
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// A gain to decibels, -160 dB for silence.
pub fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-8).log10()
}

/// 20 log10(x) for x > 0 (silence as -160 dB), within 0.01 dB: a polynomial for log2 of the
/// mantissa, so the compressor's detector needs no library logarithm per frame (which in
/// WebAssembly is software).
#[inline]
pub fn fast_db(x: f32) -> f32 {
    let bits = x.max(1e-8).to_bits();
    let e = ((bits >> 23) & 0xff) as i32 - 127;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000) - 1.0; // 0..1
                                                                      // log2(1 + m), degree 6.
    let p = m
        * (std::f32::consts::LOG2_E
            + m * (-0.721_347_5
                + m * (0.479_381_6 + m * (-0.340_271_3 + m * (0.194_607_6 + m * -0.054_062_2)))));
    6.020_6 * (e as f32 + p)
}

/// 10^(db / 20), within 0.1% relative: 2^y as an exponent and a polynomial.
#[inline]
pub fn fast_gain(db: f32) -> f32 {
    let y = (db * 0.166_096_4).max(-126.0); // log2 of the gain
    let i = y.floor();
    let f = y - i;
    let p = 1.0
        + f * (std::f32::consts::LN_2
            + f * (0.240_226_5 + f * (0.055_504_1 + f * (0.009_618_1 + f * 0.001_333_4))));
    f32::from_bits(((i as i32 + 127) as u32) << 23) * p
}

/// A cheap tanh (a Padé approximant, exact at 0 and reaching ±1 at ±3), for drive.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Silences values too small to matter, so filter states never go denormal, and recovers from
/// a blow-up.
#[inline]
pub fn flush(x: &mut f32) {
    if !x.is_finite() || x.abs() < 1e-20 {
        *x = 0.0;
    }
}
