//! The inserts added with the Wavetable synth: Glue Compressor, Limiter, EQ Eight and Redux,
//! and the halfband oversampler the Saturator runs its curves through. Like the other devices
//! each owns its state, takes its settings as a small `Copy` struct and never allocates.
//!
//! Sources (all published descriptions; no code was copied):
//! * the biquads are Robert Bristow-Johnson's "Cookbook formulae for audio EQ biquad filter
//!   coefficients" (public), with Q for the shelves and cuts; the 48 dB/oct cuts are four
//!   sections with the Q's of an 8th-order Butterworth filter (pole angles, any DSP text);
//! * the halfband filters are windowed-sinc designs (Kaiser window, beta 8 and 7), polyphase as
//!   in Crochiere & Rabiner, "Multirate Digital Signal Processing" (1983): a halfband's every
//!   other tap is zero, so each output costs half the taps;
//! * the Glue Compressor's dual release (a fast and a slow envelope, blended) is our own take on
//!   the program-dependent release described for bus compressors; the curve is
//!   [`crate::fx::gain_reduction`];
//! * Redux is a sample-and-hold rate reducer and a uniform quantiser.

pub use ripple_dsp::oversample::{Oversampler, OS_BLOCK, OVERSAMPLE_LATENCY};

// ---- The devices ----
//
// The Glue Compressor, Limiter, EQ Eight and Redux are devices in files of their own
// ([`crate::kinds::glue`], [`crate::kinds::limiter`], [`crate::kinds::eq8`],
// [`crate::kinds::redux`]); here under their old names for the track's built-in chain and
// everything else that uses them.

pub use crate::kinds::eq8::{
    band_coefs, band_coefs_at, high_pass_q, high_pass_q_at, low_pass_q, low_pass_q_at, BandKind,
    Eq8, Eq8Band, Eq8Settings, EQ8_BANDS,
};
pub use crate::kinds::glue::{glue_clip, Glue, GlueSettings};
pub use crate::kinds::limiter::InsertLimiter;
pub use crate::kinds::redux::{crush, Redux, ReduxSettings};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::db_to_gain;
    use crate::master::{LimiterSettings, LOOKAHEAD};

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(mut f: impl FnMut(&mut [f32], &mut [f32]), x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            f(a, b);
        }
        (l, r)
    }

    #[test]
    fn glue_turns_loud_down_and_the_clip_holds_0_dbfs() {
        let x = sine(200.0, 0.9, 24_000);
        let mut g = Glue::default();
        g.set(&GlueSettings {
            on: true,
            threshold_db: -20.0,
            ratio: 4.0,
            ..Default::default()
        });
        let (l, _) = run(|a, b| g.process(a, b), &x);
        assert!(rms(&l[12_000..]) < rms(&x) * 0.5);
        assert!(g.reduction < -6.0);
        // Driven hard with the clip on, it never passes full scale.
        let mut g = Glue::default();
        g.set(&GlueSettings {
            on: true,
            threshold_db: 0.0,
            makeup_db: 12.0,
            soft_clip: true,
            ..Default::default()
        });
        let (l, _) = run(|a, b| g.process(a, b), &x);
        assert!(l.iter().all(|v| v.abs() <= 1.0));
        assert!(rms(&l[12_000..]) > rms(&x));
        // The clip is continuous and leaves the quiet alone.
        assert_eq!(glue_clip(0.3), 0.3);
        assert!((glue_clip(0.5001) - 0.5001).abs() < 1e-3);
        assert!(glue_clip(10.0) <= 1.0 && glue_clip(10.0) > 0.99);
    }

    #[test]
    fn the_insert_limiter_holds_its_ceiling() {
        for lookahead in [false, true] {
            let mut lim = InsertLimiter {
                lookahead,
                ..Default::default()
            };
            lim.set(&LimiterSettings {
                on: true,
                gain_db: 12.0,
                ceiling_db: -1.0,
                release_ms: 50.0,
            });
            let (l, _) = run(|a, b| lim.process(a, b), &sine(100.0, 0.8, 9600));
            let top = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(top <= db_to_gain(-1.0) + 1e-4, "{top}");
            assert_eq!(lim.latency(), if lookahead { LOOKAHEAD } else { 0 });
        }
    }

    #[test]
    fn eq_eight_bands_shape_as_drawn() {
        let mut s = Eq8Settings {
            on: true,
            ..Default::default()
        };
        s.bands[0] = Eq8Band {
            on: true,
            kind: BandKind::LowCut48,
            freq: 100.0,
            gain_db: 0.0,
            q: 0.71,
        };
        s.bands[1] = Eq8Band {
            on: true,
            kind: BandKind::Bell,
            freq: 1000.0,
            gain_db: 6.0,
            q: 1.0,
        };
        s.bands[2] = Eq8Band {
            on: true,
            kind: BandKind::HighShelf,
            freq: 8000.0,
            gain_db: -6.0,
            q: 0.71,
        };
        let db = |f: f32| 20.0 * Eq8::magnitude(&s, f).log10();
        // 48 dB an octave: 50 Hz is about 48 dB under 100 Hz's -3.
        assert!((db(50.0) - db(100.0) + 48.0).abs() < 3.0, "{}", db(50.0));
        assert!((db(1000.0) - 6.0).abs() < 0.2);
        assert!((db(18000.0) + 6.0).abs() < 0.5);
        // The engine's filters agree with the curve.
        let mut eq = Eq8::default();
        eq.set(&s);
        for f in [50.0, 1000.0, 15000.0] {
            let x = sine(f, 0.25, 24_000);
            let (l, _) = run(|a, b| eq.process(a, b), &x);
            let got = 20.0 * (rms(&l[12_000..]) / rms(&x[12_000..])).log10();
            assert!((got - db(f)).abs() < 0.5, "{f}: {got} vs {}", db(f));
        }
        // A resonant 12 dB cut peaks at its Q.
        let b = Eq8Band {
            on: true,
            kind: BandKind::HighCut12,
            freq: 2000.0,
            gain_db: 0.0,
            q: 4.0,
        };
        assert!((20.0 * band_coefs(&b)[0].magnitude(2000.0).log10() - 12.0).abs() < 0.2);
    }

    #[test]
    fn eq_eight_stays_stable_at_its_extremes() {
        let mut s = Eq8Settings {
            on: true,
            ..Default::default()
        };
        for (i, k) in BandKind::ALL.iter().enumerate() {
            s.bands[i] = Eq8Band {
                on: true,
                kind: *k,
                freq: [20.0, 30.0, 40.0, 19000.0, 20000.0, 15.0, 22000.0, 21000.0][i],
                gain_db: 15.0,
                q: 18.0,
            };
        }
        let mut eq = Eq8::default();
        eq.set(&s);
        let mut noise = 1u32;
        let x: Vec<f32> = (0..48_000)
            .map(|_| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (noise >> 9) as f32 / (1u32 << 23) as f32 - 0.5
            })
            .collect();
        let (l, _) = run(|a, b| eq.process(a, b), &x);
        assert!(l.iter().all(|v| v.is_finite() && v.abs() < 1e4));
        // It rings (a 20 Hz cut at Q 65 rings for seconds) but dies away.
        let (l, _) = run(|a, b| eq.process(a, b), &vec![0.0; 480_000]);
        let top = l[..48_000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let tail = l[470_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(tail < 1e-3 * top.max(1.0), "{top} → {tail}");
    }

    #[test]
    fn redux_crushes_bits_and_rate() {
        assert_eq!(crush(0.3, 2.0), 0.5);
        assert_eq!(crush(0.2, 2.0), 0.0);
        let x = sine(440.0, 0.8, 4800);
        let mut r = Redux::default();
        r.set(&ReduxSettings {
            on: true,
            bits: 3.0,
            rate: 4000.0,
            mix: 1.0,
        });
        let (l, _) = run(|a, b| r.process(a, b), &x);
        // Only 3-bit levels, each held for 12 frames.
        assert!(l.iter().all(|v| (v * 4.0 - (v * 4.0).round()).abs() < 1e-6));
        let changes = l.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes <= 4800 / 12 + 1, "{changes}");
        // Off, or all dry, it leaves the sound alone.
        let mut r = Redux::default();
        r.set(&ReduxSettings {
            on: true,
            mix: 0.0,
            ..Default::default()
        });
        let (l, _) = run(|a, b| r.process(a, b), &x);
        assert_eq!(l, x);
    }
}
