//! Small pure arithmetic of mixing and playing: constant-power pans and balances, fades,
//! curved envelope segments, macro curves, pitch bend and semitone ratios.

/// Left and right gains for a gain and a pan (-1..1), constant power: equal loudness as a
/// sound moves across, -3 dB each side at the centre.
pub fn pan_gains(gain: f32, pan: f32) -> [f32; 2] {
    let pan = pan.clamp(-1.0, 1.0);
    // Exact at the edges: cos(pi/2) in f32 is not quite zero, and a hard pan must be silent
    // on the other side.
    if pan == -1.0 {
        return [gain, 0.0];
    }
    if pan == 1.0 {
        return [0.0, gain];
    }
    let theta = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
    [gain * theta.cos(), gain * theta.sin()]
}

/// How strongly a segment's curve at its fullest (±1) bends: the exponent's rate.
pub const CURVE_K: f64 = 6.0;

/// Where a curved segment is at `t` (0..1 of the way along it, in time), as 0..1 of the way
/// from its first value to its second: `t` itself for `curve` 0 (a straight line), above it for
/// a curve above 0 (it moves early, then settles), below it for one below 0 (it holds, then
/// moves late). An exponential, `(1 - e^(-kt)) / (1 - e^(-k))` with `k = CURVE_K * curve`,
/// as Live's curved envelope segments look. The page draws the same (core/lite.js curveShape).
pub fn curve_shape(t: f64, curve: f32) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let k = CURVE_K * curve.clamp(-1.0, 1.0) as f64;
    if k.abs() < 1e-4 {
        return t;
    }
    (1.0 - (-k * t).exp()) / (1.0 - (-k).exp())
}

/// An envelope's value at `frame` (straight lines between its points, sorted by frame; the
/// first point's value before it and the last one's after; `None` with no points), with each segment bent by its curve:
/// `curves[i]` bends the segment from point `i` to `i + 1` ([`curve_shape`]); missing curves are
/// straight lines. Exact at every frame: no table, no step.
pub fn envelope_curve_at(points: &[(u64, f32)], curves: &[f32], frame: u64) -> Option<f32> {
    let (first, last) = (points.first()?, points.last()?);
    if frame <= first.0 {
        return Some(first.1);
    }
    if frame >= last.0 {
        return Some(last.1);
    }
    // The first point past `frame`; there is one before it, since frame > first.0.
    let i = points.partition_point(|p| p.0 <= frame);
    let (a, b) = (points[i - 1], points[i]);
    let t = (frame - a.0) as f64 / (b.0 - a.0) as f64;
    let t = match curves.get(i - 1) {
        Some(&c) if c != 0.0 => curve_shape(t, c),
        _ => t,
    };
    Some(a.1 + ((b.1 - a.1) as f64 * t) as f32)
}

/// How far a full pitch bend moves the built-in instruments, semitones (the MIDI default).
pub const BEND_RANGE: f32 = 2.0;
/// How far the mod wheel at the top sways the built-in instruments' pitch (vibrato), semitones.
pub const VIBRATO_DEPTH: f32 = 0.5;
/// The vibrato's rate, Hz.
pub const VIBRATO_HZ: f32 = 5.5;

/// A 14-bit pitch bend (0..16384, 8192 the centre) as -1..1: the top is a hair under 1, as
/// MIDI has one more step below the centre than above it.
pub fn bend_value(lsb: u8, msb: u8) -> f32 {
    let v = ((msb as i32 & 127) << 7) | (lsb as i32 & 127);
    (v - 8192) as f32 / 8192.0
}

/// The pitch, in semitones, of a bend (-1..1) plus the vibrato's sway at `phase` (cycles) for
/// a mod wheel at `depth` (0..1).
pub fn bend_semitones(bend: f32, depth: f32, phase: f32) -> f32 {
    let sway = if depth > 0.0 {
        depth.min(1.0) * VIBRATO_DEPTH * (phase * std::f32::consts::TAU).sin()
    } else {
        0.0
    };
    bend.clamp(-1.0, 1.0) * BEND_RANGE + sway
}

/// The frequency ratio of `semis` semitones.
pub fn semitone_ratio(semis: f32) -> f32 {
    if semis == 0.0 {
        1.0
    } else {
        (semis * (std::f32::consts::LN_2 / 12.0)).exp()
    }
}

/// A fade's gain `x` of the way through it (0..1): a straight line, or equal power
/// (sin(x·π/2)): two clips crossfading that way keep their loudness through the crossfade.
#[inline]
pub fn fade_gain(x: f32, power: bool) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if power {
        (x * std::f32::consts::FRAC_PI_2).sin()
    } else {
        x
    }
}

/// A clip's pan as left and right gains: a balance (unity at the centre, one side turned down
/// as it moves to the other), as Ableton's clip pan envelope works.
#[inline]
pub fn balance(pan: f32) -> [f32; 2] {
    let p = pan.clamp(-1.0, 1.0);
    [(1.0 - p).min(1.0), (1.0 + p).min(1.0)]
}

/// A macro mapping's curve (Live 13's mapping curves): where macro position `x` (0..1) puts
/// the mapping between its min and max. `amount` -1..1 bends it: 0 is a straight line; a power
/// curve is `x^e` with `e = 8^amount` (above 0 it starts slowly, below 0 it starts fast); an
/// S-curve puts that bend on each half, mirrored about the middle (above 0 slow at both ends and
/// steep in the middle, below 0 the reverse). Both keep 0 at 0 and 1 at 1.
#[inline]
pub fn macro_curve(x: f32, amount: f32, s: bool) -> f32 {
    let x = if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if amount == 0.0 || !amount.is_finite() {
        return x;
    }
    let e = macro_curve_exponent(amount);
    if !s {
        return x.powf(e);
    }
    if x < 0.5 {
        0.5 * (2.0 * x).powf(e)
    } else {
        1.0 - 0.5 * (2.0 - 2.0 * x).powf(e)
    }
}

/// The exponent a curve amount (-1..1) makes: 1/8 to 8.
#[inline]
pub fn macro_curve_exponent(amount: f32) -> f32 {
    8f32.powf(amount.clamp(-1.0, 1.0))
}
