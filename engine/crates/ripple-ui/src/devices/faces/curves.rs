//! The arithmetic the device faces draw (the page's eqcurve.js, core/lite.js eq8Db,
//! wavetables.js, devices*.js's pictures), pure and tested: frequency axes, the EQs' and
//! filters' responses, the dynamics' transfer curves, the oscillators' and wavetables' shapes,
//! envelopes, echoes, and a meter's fall.

use std::f64::consts::{PI, SQRT_2, TAU};

const FS: f64 = 48_000.0;

/// x in 0..1 across 20 Hz .. 20 kHz, logarithmic (eqcurve.js freqAt).
pub fn freq_at(x: f64) -> f64 {
    20.0 * 1000f64.powf(x)
}

/// Where `f` Hz is across 20 Hz .. 20 kHz (eqcurve.js xOfFreq).
pub fn x_of_freq(f: f64) -> f64 {
    (f.max(1e-6) / 20.0).ln() / 1000f64.ln()
}

/// A biquad's numerator and denominator.
type Biquad = ([f64; 3], [f64; 3]);

/// The cookbook biquads the engine runs (core/lite.js biquadOf): "hp", "lp", "notch", "bell",
/// "ls", "hs".
fn biquad(kind: &str, f0: f64, gain: f64, q: f64) -> Biquad {
    let w = TAU * f0.clamp(10.0, FS * 0.49) / FS;
    let (c, al) = (w.cos(), w.sin() / (2.0 * q.max(0.05)));
    let a = 10f64.powf(gain / 40.0);
    match kind {
        "hp" => (
            [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
            [1.0 + al, -2.0 * c, 1.0 - al],
        ),
        "lp" => (
            [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
            [1.0 + al, -2.0 * c, 1.0 - al],
        ),
        "notch" => ([1.0, -2.0 * c, 1.0], [1.0 + al, -2.0 * c, 1.0 - al]),
        "bell" => (
            [1.0 + al * a, -2.0 * c, 1.0 - al * a],
            [1.0 + al / a, -2.0 * c, 1.0 - al / a],
        ),
        _ => {
            let k = 2.0 * a.sqrt() * al;
            let sg = if kind == "hs" { -1.0 } else { 1.0 };
            (
                [
                    a * (a + 1.0 - sg * (a - 1.0) * c + k),
                    sg * 2.0 * a * (a - 1.0 - sg * (a + 1.0) * c),
                    a * (a + 1.0 - sg * (a - 1.0) * c - k),
                ],
                [
                    a + 1.0 + sg * (a - 1.0) * c + k,
                    -sg * 2.0 * (a - 1.0 + sg * (a + 1.0) * c),
                    a + 1.0 + sg * (a - 1.0) * c - k,
                ],
            )
        }
    }
}

/// A biquad's gain at `f` Hz, dB.
fn biquad_db((b, a): &Biquad, f: f64) -> f64 {
    let w = TAU * f / FS;
    let re = |v: &[f64; 3]| v[0] + v[1] * w.cos() + v[2] * (2.0 * w).cos();
    let im = |v: &[f64; 3]| -(v[1] * w.sin() + v[2] * (2.0 * w).sin());
    let num = re(b).powi(2) + im(b).powi(2);
    let den = (re(a).powi(2) + im(a).powi(2)).max(1e-30);
    10.0 * (num / den).max(1e-30).log10()
}

const BUTTER8_Q: [f64; 4] = [0.5097956, 0.6013449, 0.8999762, 2.5629154];

/// One EQ Eight band (core/lite.js eq8BandDb).
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub on: bool,
    pub kind: String,
    pub freq: f64,
    pub gain: f64,
    pub q: f64,
}

impl Band {
    /// A band without gain (cuts, the notch) draws its dot on the 0 dB line.
    pub fn gainless(&self) -> bool {
        self.kind.contains("Cut") || self.kind == "notch"
    }
}

/// One band's gain at `f` Hz, dB.
pub fn eq8_band_db(b: &Band, f: f64) -> f64 {
    if !b.on {
        return 0.0;
    }
    match b.kind.as_str() {
        "lowCut48" | "highCut48" => {
            let res = b.q / std::f64::consts::FRAC_1_SQRT_2;
            let k = if b.kind == "lowCut48" { "hp" } else { "lp" };
            BUTTER8_Q
                .iter()
                .enumerate()
                .map(|(i, bq)| {
                    biquad_db(
                        &biquad(k, b.freq, 0.0, if i == 3 { bq * res } else { *bq }),
                        f,
                    )
                })
                .sum()
        }
        "bell" | "lowShelf" | "highShelf" if b.gain == 0.0 => 0.0,
        kind => {
            let k = match kind {
                "lowCut12" => "hp",
                "highCut12" => "lp",
                "lowShelf" => "ls",
                "highShelf" => "hs",
                "notch" => "notch",
                _ => "bell",
            };
            biquad_db(&biquad(k, b.freq, b.gain, b.q), f)
        }
    }
}

/// EQ Eight's whole curve at `f` Hz, dB (core/lite.js eq8Db).
pub fn eq8_db(bands: &[Band], output: f64, f: f64) -> f64 {
    output + bands.iter().map(|b| eq8_band_db(b, f)).sum::<f64>()
}

/// The plain EQ's settings (core/lite.js eqOf) the curve needs.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Eq {
    pub cut: f64,
    pub low: f64,
    pub low_freq: f64,
    pub mid: f64,
    pub mid_freq: f64,
    pub mid_q: f64,
    pub high: f64,
    pub high_freq: f64,
}

/// The plain EQ's gain at `f` Hz, dB (eqcurve.js eqDb): a Butterworth low cut, shelves at
/// Q 1/√2·√2 and a bell.
pub fn eq_db(e: &Eq, f: f64) -> f64 {
    let mut db = 0.0;
    if e.cut > 0.0 {
        db += biquad_db(&biquad("hp", e.cut, 0.0, 1.0 / SQRT_2), f);
    }
    // eqcurve.js's shelves: k = 2√A·(sin w / 2)·√2, the cookbook's with Q = 1/√2.
    if e.low != 0.0 {
        db += biquad_db(&biquad("ls", e.low_freq, e.low, 1.0 / SQRT_2), f);
    }
    if e.mid != 0.0 {
        db += biquad_db(&biquad("bell", e.mid_freq, e.mid, e.mid_q), f);
    }
    if e.high != 0.0 {
        db += biquad_db(&biquad("hs", e.high_freq, e.high, 1.0 / SQRT_2), f);
    }
    db.max(-120.0)
}

/// The Auto Filter's gain at `f` Hz, dB (eqcurve.js filterDb): the state-variable filter.
pub fn filter_db(kind: &str, cutoff: f64, resonance: f64, f: f64) -> f64 {
    let w = f / cutoff.max(1.0);
    let k = 2.0 - 1.96 * resonance.clamp(0.0, 1.0);
    let (re, im) = (1.0 - w * w, k * w);
    let d = re.hypot(im).max(1e-12);
    let g = match kind {
        "highpass" | "hp12" | "hp24" => w * w / d,
        "bandpass" | "bp" => k * w / d,
        "notch" => re.abs() / d,
        _ => 1.0 / d,
    };
    20.0 * g.max(1e-6).log10()
}

/// A compressor's output level for an input level (dB), with a soft knee `knee` dB wide.
pub fn comp_out(input: f64, threshold: f64, ratio: f64, knee: f64) -> f64 {
    let r = ratio.max(1.0);
    let over = input - threshold;
    if knee > 0.0 && over.abs() <= knee / 2.0 {
        let x = over + knee / 2.0;
        return input + (1.0 / r - 1.0) * x * x / (2.0 * knee);
    }
    if over <= 0.0 {
        input
    } else {
        threshold + over / r
    }
}

/// A gate's output level for an input level (dB): below the threshold it falls to `floor`
/// (dB of reduction, -80 = silence).
pub fn gate_out(input: f64, threshold: f64, floor: f64) -> f64 {
    if input >= threshold {
        input
    } else {
        (input + floor).max(-120.0)
    }
}

/// The Saturator's curves at `v` (-1..1 in), as the engine shapes them.
pub fn saturate(curve: &str, v: f64) -> f64 {
    match curve {
        "soft" => {
            if v.abs() >= 1.0 {
                v.signum()
            } else {
                1.5 * (v - v.powi(3) / 3.0)
            }
        }
        "hard" => v.clamp(-1.0, 1.0),
        "tape" => (2.0 / PI) * (v * PI / 2.0).atan(),
        "fold" => (v * PI / 2.0).sin(),
        _ => v.tanh(),
    }
}

/// The Saturator's picture: out for in `v` at `drive` dB, levelled as the engine levels it
/// (a -12 dB peak stays put), mixed with the dry `mix`.
pub fn saturator_at(curve: &str, drive: f64, mix: f64, v: f64) -> f64 {
    let d = 10f64.powf(drive / 20.0);
    let makeup = 0.25 / saturate(curve, 0.25 * d).abs().max(0.0625);
    (mix * makeup * saturate(curve, v * d) + (1.0 - mix) * v).clamp(-1.0, 1.0)
}

/// An LFO's wave at `phase` (cycles), -1..1 (registry.js lfoAt).
pub fn lfo_at(shape: &str, phase: f64) -> f64 {
    let p = phase - phase.floor();
    match shape {
        "triangle" => 1.0 - 4.0 * (p - 0.5).abs(),
        "sawUp" | "saw" => 2.0 * p - 1.0,
        "sawDown" => 1.0 - 2.0 * p,
        "square" => {
            if p < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        "random" => [0.6, -0.3, 0.9, -0.8][((phase * 4.0).floor() as i64 & 3) as usize],
        _ => (TAU * p).sin(),
    }
}

/// An ADSR's outline over its own time, as points (x 0..1 across, y 0..1 up): attack,
/// decay to the sustain, a held stretch, release. Times in ms; the held stretch is a fifth.
pub fn adsr_points(attack: f64, decay: f64, sustain: f64, release: f64) -> [(f64, f64); 5] {
    let (a, d, r) = (attack.max(0.0), decay.max(0.0), release.max(0.0));
    let total = (a + d + r).max(1e-9);
    let span = 0.8;
    let xa = a / total * span;
    let xd = xa + d / total * span;
    let xs = xd + 0.2;
    let s = sustain.clamp(0.0, 1.0);
    [(0.0, 0.0), (xa, 1.0), (xd, s), (xs, s), (1.0, 0.0)]
}

/// Drift's oscillator 1 at phase `p` with its shape `k` (devices2.js driftDevice).
pub fn drift_wave(osc: &str, k: f64, p: f64) -> f64 {
    match osc {
        "sine" => (TAU * (p + k * 0.25 * (TAU * p).sin())).sin(),
        "triangle" => ((1.0 - 4.0 * (p - 0.5).abs()) * (1.0 + 2.0 * k)).clamp(-1.0, 1.0),
        "shark" => {
            if p < 0.5 {
                (PI * p * 2.0).sin().powf(1.0 + 3.0 * k)
            } else {
                -(1.0 - 4.0 * (p - 0.75).abs()).powi(2)
            }
        }
        "saw" => 2.0 * ((p * (1.0 + k)) % 1.0) - 1.0,
        "pulse" => {
            if p < 0.5 - 0.45 * k {
                1.0
            } else {
                -1.0
            }
        }
        _ => ((2.0 * p - 1.0) * (1.0 + 6.0 * k)).tanh(),
    }
}

/// One FM algorithm: who modulates whom (from, to), who is heard.
pub type Wiring = (&'static [(u8, u8)], &'static [u8]);

/// FM's algorithms (devices2.js FM_WIRING).
pub const FM_WIRING: [Wiring; 11] = [
    (&[(4, 3), (3, 2), (2, 1)], &[1]),
    (&[(3, 2), (4, 2), (2, 1)], &[1]),
    (&[(3, 2), (2, 1), (4, 1)], &[1]),
    (&[(4, 3), (3, 1), (2, 1)], &[1]),
    (&[(2, 1), (4, 3)], &[1, 3]),
    (&[(4, 1), (4, 2), (4, 3)], &[1, 2, 3]),
    (&[(4, 3)], &[1, 2, 3]),
    (&[], &[1, 2, 3, 4]),
    (&[(4, 3), (3, 2)], &[1, 2]),
    (&[(2, 1), (3, 1), (4, 1)], &[1]),
    (&[(4, 2), (4, 3), (2, 1), (3, 1)], &[1]),
];

/// Each operator's row in algorithm `alg`'s picture (0: heard, at the bottom), and the rows.
pub fn fm_depths(alg: usize) -> ([usize; 5], usize) {
    let (mods, _) = FM_WIRING[alg.min(FM_WIRING.len() - 1)];
    let mut depth = [0usize; 5];
    for _ in 0..4 {
        for &(from, to) in mods {
            depth[from as usize] = depth[from as usize].max(depth[to as usize] + 1);
        }
    }
    let rows = depth[1..].iter().max().copied().unwrap_or(0) + 1;
    (depth, rows)
}

/// The frames a built-in wavetable has (wavetables.js BUILTIN_FRAMES).
pub fn table_frames(name: &str) -> usize {
    match name {
        "pwm" | "formant" | "sync" | "fold" => 16,
        "harmonics" => 24,
        _ => 4,
    }
}

/// A built-in wavetable's shape at frame position `x` (0..1) and phase `t` (0..1), unscaled
/// (wavetables.js SHAPES).
pub fn table_shape(name: &str, x: f64, t: f64) -> f64 {
    match name {
        "pwm" => {
            if t < 0.5 - 0.45 * x {
                1.0
            } else {
                -1.0
            }
        }
        "formant" => {
            const V: [(f64, f64); 5] = [
                (800.0, 1150.0),
                (400.0, 1600.0),
                (270.0, 2300.0),
                (450.0, 800.0),
                (325.0, 700.0),
            ];
            let f = x * 4.0;
            let i = (f.floor() as usize).min(3);
            let k = f - i as f64;
            let f1 = V[i].0 + (V[i + 1].0 - V[i].0) * k;
            let f2 = V[i].1 + (V[i + 1].1 - V[i].1) * k;
            let mut y = 0.0;
            for h in 1..=40 {
                let hz = 110.0 * h as f64;
                let peak = |c: f64, w: f64| 1.0 / (1.0 + ((hz - c) / w).powi(2));
                y += ((peak(f1, 90.0) + 0.7 * peak(f2, 120.0) + 0.02) / h as f64)
                    * (TAU * h as f64 * t).sin();
            }
            y * 1.6
        }
        "harmonics" => {
            let top = 2f64.powf(x * 23.0 / 3.0).round() as usize;
            let mut y = 0.0;
            for h in 1..=top.min(64) {
                y += (TAU * h as f64 * t).sin() / h as f64;
            }
            y * 0.6
        }
        "sync" => {
            let p = t * 2f64.powf(4.0 * x);
            2.0 * (p - p.floor()) - 1.0
        }
        "fold" => ((1.0 + 7.0 * x) * (TAU * t).sin() * PI / 2.0).sin(),
        _ => {
            let f = x * 3.0;
            let i = (f.floor() as usize).min(2);
            let k = f - i as f64;
            let s = [
                (TAU * t).sin(),
                1.0 - 4.0 * (((t + 0.75) % 1.0) - 0.5).abs(),
                2.0 * ((t + 0.5) % 1.0) - 1.0,
                if t < 0.5 { 1.0 } else { -1.0 },
            ];
            s[i] + (s[i + 1] - s[i]) * k
        }
    }
}

/// One frame of a built-in table, `points` long, peak 1 (wavetables.js makeFrame).
pub fn table_frame(name: &str, pos: f64, points: usize) -> Vec<f32> {
    let mut out: Vec<f32> = (0..points)
        .map(|i| table_shape(name, pos, i as f64 / points as f64) as f32)
        .collect();
    let peak = out.iter().fold(0f32, |m, v| m.max(v.abs()));
    if peak > 0.0 {
        out.iter_mut().for_each(|v| *v /= peak);
    }
    out
}

/// Echo's taps on one side (devices2.js echo): (where 0..1 across, height 0..1), the
/// first at `t` seconds, each `feedback` of the last, over a span of eight of the longer side;
/// ping-pong takes the side's turns (`side` 0 left, 1 right).
pub fn echo_taps(
    t: f64,
    longer: f64,
    feedback: f64,
    ping_pong: bool,
    side: usize,
) -> Vec<(f64, f64)> {
    let span = (longer * 8.0).max(1e-6);
    let mut out = Vec::new();
    let mut a = 1.0;
    for k in 1..=12 {
        if a <= 0.02 {
            break;
        }
        let at = if ping_pong {
            (2.0 * k as f64 - 1.0 + side as f64) * t / 2.0
        } else {
            k as f64 * t
        } / span;
        if at > 1.0 {
            break;
        }
        out.push((at, a));
        a *= feedback.min(1.0);
    }
    out
}

/// A reverb's tail at `sec` seconds (devices2.js hybrid): silent through the pre-delay, then
/// falling 60 dB over `decay` seconds (`damp` shortens it); a gated space holds, then stops.
pub fn reverb_env(sec: f64, predelay_s: f64, decay: f64, damp: f64, gated: bool) -> f64 {
    let t = sec - predelay_s;
    if t < 0.0 {
        return 0.0;
    }
    if gated {
        return if t < decay * 0.25 {
            0.8
        } else {
            (0.8 - (t - decay * 0.25) * 40.0).max(0.0)
        };
    }
    10f64.powf(-3.0 * t / (decay * damp).max(1e-3))
}

/// A meter's needle: rises at once to `now`, falls back `fall` a frame at most.
pub fn meter_fall(shown: f32, now: f32, fall: f32) -> f32 {
    now.max(shown - fall)
}

/// A spectrum band's height 0..1 for its level in dB (-90 at the floor, 0 at the top).
pub fn spectrum_y(db: f32) -> f32 {
    ((db + 90.0) / 90.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn the_frequency_axis_runs_twenty_to_twenty_thousand() {
        assert!(close(freq_at(0.0), 20.0, 1e-9));
        assert!(close(freq_at(1.0), 20_000.0, 1e-6));
        assert!(close(x_of_freq(632.455_532), 0.5, 1e-6));
        assert!(close(x_of_freq(freq_at(0.37)), 0.37, 1e-12));
    }

    fn band(kind: &str, freq: f64, gain: f64, q: f64) -> Band {
        Band {
            on: true,
            kind: kind.into(),
            freq,
            gain,
            q,
        }
    }

    #[test]
    fn eq_eight_bands_lift_cut_and_pass() {
        // A bell lifts by its gain at its frequency, and leaves far ones alone.
        let b = band("bell", 1000.0, 6.0, 1.0);
        assert!(close(eq8_band_db(&b, 1000.0), 6.0, 0.05));
        assert!(eq8_band_db(&b, 20.0).abs() < 0.1);
        // Off, or a bell at 0 dB: flat.
        assert_eq!(
            eq8_band_db(
                &Band {
                    on: false,
                    ..b.clone()
                },
                1000.0
            ),
            0.0
        );
        assert_eq!(eq8_band_db(&band("bell", 1000.0, 0.0, 1.0), 1000.0), 0.0);
        // A 48 dB low cut is -3 dB-ish at its corner and far down an octave below.
        let cut = band("lowCut48", 200.0, 0.0, 0.71);
        assert!(eq8_band_db(&cut, 100.0) < -40.0);
        assert!(eq8_band_db(&cut, 5000.0).abs() < 0.1);
        // Shelves reach their gain past their corner.
        assert!(close(
            eq8_band_db(&band("highShelf", 1000.0, -6.0, 0.71), 18_000.0),
            -6.0,
            0.3
        ));
        // The output adds.
        assert!(close(eq8_db(&[b], 3.0, 1000.0), 9.0, 0.05));
    }

    #[test]
    fn the_plain_eq_and_the_auto_filter() {
        let e = Eq {
            cut: 0.0,
            low: 0.0,
            low_freq: 100.0,
            mid: -6.0,
            mid_freq: 2000.0,
            mid_q: 0.9,
            high: 0.0,
            high_freq: 8000.0,
        };
        assert!(close(eq_db(&e, 2000.0), -6.0, 0.05));
        assert!(
            eq_db(
                &Eq {
                    cut: 400.0,
                    ..e.clone()
                },
                50.0
            ) < -20.0
        );
        // A low pass passes the lows, resonates at its cutoff with resonance, cuts the highs.
        assert!(filter_db("lowpass", 1000.0, 0.0, 50.0).abs() < 0.1);
        assert!(filter_db("lowpass", 1000.0, 0.9, 1000.0) > 10.0);
        assert!(filter_db("lowpass", 1000.0, 0.0, 10_000.0) < -30.0);
        assert!(filter_db("highpass", 1000.0, 0.0, 50.0) < -40.0);
    }

    #[test]
    fn dynamics_curves() {
        // Under the threshold nothing changes; above it, 4:1.
        assert_eq!(comp_out(-30.0, -18.0, 4.0, 0.0), -30.0);
        assert!(close(comp_out(-6.0, -18.0, 4.0, 0.0), -15.0, 1e-9));
        // The knee meets both lines at its ends.
        assert!(close(comp_out(-21.0, -18.0, 4.0, 6.0), -21.0, 1e-9));
        assert!(close(comp_out(-15.0, -18.0, 4.0, 6.0), -17.25, 1e-9));
        // A gate drops what is under its threshold by its floor.
        assert_eq!(gate_out(-10.0, -40.0, -80.0), -10.0);
        assert_eq!(gate_out(-50.0, -40.0, -20.0), -70.0);
    }

    #[test]
    fn shapes_stay_in_range() {
        for c in ["warm", "soft", "hard", "tape", "fold"] {
            for i in 0..=40 {
                let v = i as f64 / 20.0 - 1.0;
                assert!(saturator_at(c, 24.0, 1.0, v).abs() <= 1.0);
            }
        }
        // Dry passes straight through.
        assert!(close(saturator_at("warm", 24.0, 0.0, 0.3), 0.3, 1e-12));
        assert!(close(lfo_at("sine", 0.25), 1.0, 1e-12));
        assert_eq!(lfo_at("square", 0.75), -1.0);
        for o in ["sine", "triangle", "shark", "saw", "pulse", "noise"] {
            for i in 0..50 {
                assert!(
                    drift_wave(o, 0.7, i as f64 / 50.0).abs() <= 1.0 + 1e-9,
                    "{o}"
                );
            }
        }
    }

    #[test]
    fn envelopes_and_algorithms() {
        let p = adsr_points(10.0, 300.0, 0.5, 200.0);
        assert_eq!(p[0], (0.0, 0.0));
        assert_eq!(p[1].1, 1.0);
        assert_eq!(p[2].1, 0.5);
        assert_eq!(p[4], (1.0, 0.0));
        assert!(p.windows(2).all(|w| w[0].0 <= w[1].0));
        // Algorithm 1 is a stack of four; 8 is four carriers in a row.
        assert_eq!(fm_depths(0), ([0, 0, 1, 2, 3], 4));
        assert_eq!(fm_depths(7).1, 1);
    }

    #[test]
    fn wavetables_echoes_and_tails() {
        let f = table_frame("basic", 0.0, 128);
        assert_eq!(f.len(), 128);
        assert!(close(f[32] as f64, 1.0, 1e-6));
        assert_eq!(table_frames("harmonics"), 24);
        for name in ["basic", "pwm", "formant", "harmonics", "sync", "fold"] {
            let f = table_frame(name, 0.6, 64);
            assert!(f.iter().all(|v| v.abs() <= 1.0 + 1e-6), "{name}");
        }
        let taps = echo_taps(0.25, 0.25, 0.5, false, 0);
        assert_eq!(taps[0], (0.125, 1.0));
        assert_eq!(taps[1], (0.25, 0.5));
        assert!(taps.len() <= 8);
        assert_eq!(reverb_env(0.01, 0.02, 2.0, 1.0, false), 0.0);
        assert!(close(reverb_env(2.02, 0.02, 2.0, 1.0, false), 1e-3, 1e-9));
        assert_eq!(meter_fall(10.0, 2.0, 1.5), 8.5);
        assert_eq!(meter_fall(1.0, 2.0, 1.5), 2.0);
        assert_eq!(spectrum_y(-90.0), 0.0);
        assert_eq!(spectrum_y(0.0), 1.0);
    }
}
