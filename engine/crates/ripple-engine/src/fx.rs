//! The arithmetic the effects share (biquads, gains, smoothing; from [`ripple_dsp`]), and the
//! round-one EQ, Compressor, Delay and Reverb under the names they had when they lived here.

pub use ripple_dsp::biquad::{Biquad, Coefs};
pub use ripple_dsp::gain::{db_to_gain, fast_db, fast_gain, gain_to_db};
pub use ripple_dsp::smooth::{coef_ms, glide_step};

// ---- The devices ----
//
// The EQ, Compressor, Delay and Reverb are devices in files of their own ([`crate::kinds::eq`],
// [`crate::kinds::comp`], [`crate::kinds::delay`], [`crate::kinds::reverb`]); here under their
// old names for the track's built-in chain and everything else that uses them.

pub use crate::kinds::comp::{gain_reduction, CompSettings, Compressor};
pub use crate::kinds::delay::{Delay, DelaySettings, DELAY_MAX};
pub use crate::kinds::eq::{Eq, EqSettings};
pub use crate::kinds::reverb::{Reverb, ReverbSettings};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_decibels_match_the_library() {
        let mut worst_db = 0.0f32;
        let mut x = 1e-6f32;
        while x < 8.0 {
            worst_db = worst_db.max((fast_db(x) - gain_to_db(x)).abs());
            x *= 1.0007;
        }
        let mut worst_gain = 0.0f32;
        let mut d = -120.0f32;
        while d < 24.0 {
            let a = db_to_gain(d);
            worst_gain = worst_gain.max(((fast_gain(d) - a) / a).abs());
            d += 0.013;
        }
        assert!(worst_db < 0.01, "{worst_db} dB");
        assert!(worst_gain < 1e-3, "{worst_gain}");
    }

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn shelves_and_bell_have_the_asked_gain() {
        let c = Coefs::peak(1000.0, 6.0, 1.0);
        assert!(close(gain_to_db(c.magnitude(1000.0)), 6.0, 0.05));
        assert!(close(gain_to_db(c.magnitude(20.0)), 0.0, 0.1));
        let lo = Coefs::low_shelf(200.0, -9.0);
        assert!(close(gain_to_db(lo.magnitude(20.0)), -9.0, 0.2));
        assert!(close(gain_to_db(lo.magnitude(10_000.0)), 0.0, 0.1));
        let hi = Coefs::high_shelf(5000.0, 4.0);
        assert!(close(gain_to_db(hi.magnitude(20_000.0)), 4.0, 0.2));
        assert!(close(gain_to_db(hi.magnitude(50.0)), 0.0, 0.1));
        let hp = Coefs::high_pass(100.0);
        assert!(close(gain_to_db(hp.magnitude(100.0)), -3.01, 0.05));
        assert!(gain_to_db(hp.magnitude(25.0)) < -23.0);
        assert_eq!(Coefs::peak(1000.0, 0.0, 1.0), Coefs::IDENTITY);
    }

    #[test]
    fn eq_filters_a_sine_by_its_curve() {
        let mut eq = Eq::default();
        let s = EqSettings {
            on: true,
            mid_db: -12.0,
            ..Default::default()
        };
        eq.set(&s);
        let n = 48_000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48_000.0).sin())
            .collect();
        let mut r = l.clone();
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            eq.process(a, b);
        }
        let peak = l[n / 2..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let want = Eq::coefs(&s)
            .iter()
            .map(|c| c.magnitude(1000.0))
            .product::<f32>();
        assert!(close(peak, want, 0.01), "{peak} vs {want}");
        assert!(close(gain_to_db(peak), -12.0, 0.3));
    }

    #[test]
    fn compressor_curve() {
        assert_eq!(gain_reduction(-30.0, -20.0, 4.0, 0.0), 0.0);
        assert!(close(gain_reduction(-10.0, -20.0, 4.0, 0.0), -7.5, 1e-5));
        // In the knee it is between the two lines, and it meets them at the edges.
        assert!(close(gain_reduction(-23.0, -20.0, 4.0, 6.0), 0.0, 1e-5));
        assert!(close(gain_reduction(-17.0, -20.0, 4.0, 6.0), -2.25, 1e-5));
        let mid = gain_reduction(-20.0, -20.0, 4.0, 6.0);
        assert!(mid < 0.0 && mid > -1.0);
    }

    #[test]
    fn compressor_settles_on_its_curve() {
        let mut c = Compressor::default();
        c.set(&CompSettings {
            on: true,
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 0.0,
            attack_ms: 1.0,
            release_ms: 50.0,
            makeup_db: 0.0,
        });
        // A steady 0 dBFS square: 20 dB over, so 15 dB down.
        let mut l = vec![1.0f32; 48_000];
        let mut r = vec![-1.0f32; 48_000];
        c.process(&mut l, &mut r);
        assert!(
            close(gain_to_db(l[47_999]), -15.0, 0.05),
            "{}",
            gain_to_db(l[47_999])
        );
        assert!(close(c.reduction, -15.0, 0.05));
        // Off: untouched.
        c.set(&CompSettings::default());
        let mut l = vec![1.0f32; 64];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        assert_eq!(l[63], 1.0);
    }

    #[test]
    fn glide_step_reaches_the_target_on_the_last_frame() {
        assert_eq!(glide_step(1.0, 3.0, 4), 0.5);
        assert_eq!(glide_step(1.0, 3.0, 0), 0.0);
        let mut x = -12.0f32;
        let d = glide_step(-12.0, 6.0, 64);
        for _ in 0..64 {
            x += d;
        }
        assert!(close(x, 6.0, 1e-4));
    }

    #[test]
    fn compressor_makeup_glides_across_a_block() {
        // Quiet input, so nothing is turned down: the output is the input times the makeup.
        let s = CompSettings {
            on: true,
            ..Default::default()
        };
        let mut c = Compressor::default();
        c.set(&s);
        let x = 0.01f32;
        let n = 128;
        let mut l = vec![x; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        assert!(close(l[n - 1], x, 1e-6));
        // +24 dB at once: the gain rises across the block, never by more than its share of
        // the change per frame, and arrives on the block's last frame.
        c.set(&CompSettings {
            makeup_db: 24.0,
            ..s
        });
        let mut l = vec![x; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        let total = x * db_to_gain(24.0) - x;
        let bound = total / n as f32 * 1.001;
        assert!(l[0] - x <= bound, "first step {}", l[0] - x);
        for w in l.windows(2) {
            let step = w[1] - w[0];
            assert!(step >= 0.0 && step <= bound, "step {step} > {bound}");
        }
        assert!(close(l[n - 1], x * db_to_gain(24.0), 1e-5), "{}", l[n - 1]);
        // Unchanged: it stays put (the plain loop).
        let mut l = vec![x; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        assert!(l.iter().all(|v| close(*v, x * db_to_gain(24.0), 1e-5)));
        // Switched on with makeup already set, the makeup rises from unity rather than jumping.
        let mut c = Compressor::default();
        c.set(&CompSettings {
            makeup_db: 24.0,
            ..s
        });
        let mut l = vec![x; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        assert!(l[0] < x * 1.2, "{}", l[0]);
        assert!(close(l[n - 1], x * db_to_gain(24.0), 1e-5));
    }

    #[test]
    fn compressor_threshold_glides_with_a_fast_attack() {
        // A loud steady tone and an instant attack: lowering the threshold 30 dB turns the
        // sound down gradually across the block, not in one step.
        let s = CompSettings {
            on: true,
            threshold_db: 0.0,
            ratio: 20.0,
            attack_ms: 0.01,
            knee_db: 0.0,
            ..Default::default()
        };
        let mut c = Compressor::default();
        c.set(&s);
        let n = 256;
        let mut l = vec![0.5f32; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        assert!(close(l[n - 1], 0.5, 1e-4));
        c.set(&CompSettings {
            threshold_db: -30.0,
            ..s
        });
        let mut l = vec![0.5f32; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        let biggest = l
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(biggest < 0.01, "biggest step {biggest}");
        assert!(l[n - 1] < 0.05, "turned down by the end: {}", l[n - 1]);
    }

    #[test]
    fn delay_echoes_on_the_beat_and_fades() {
        let mut d = Delay::new();
        d.set(&DelaySettings {
            beats: 0.5,
            feedback: 0.5,
            ping_pong: false,
            tone: 20_000.0,
        });
        let beat = 24_000.0; // 120 bpm
        let mut l = vec![0.0f32; 48_000];
        let mut r = vec![0.0f32; 48_000];
        l[0] = 1.0;
        r[0] = 1.0;
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            d.process(a, b, beat);
        }
        assert!(close(l[12_000], 1.0, 1e-4), "first echo {}", l[12_000]);
        assert!(close(l[24_000], 0.5, 1e-4));
        assert!(close(l[36_000], 0.25, 1e-4));
        assert_eq!(l[100], 0.0);
        assert!(d.tail(beat) > 36_000);
    }

    #[test]
    fn ping_pong_crosses_over() {
        let mut d = Delay::new();
        d.set(&DelaySettings {
            beats: 0.25,
            feedback: 0.5,
            ping_pong: true,
            tone: 20_000.0,
        });
        let mut l = vec![0.0f32; 24_000];
        let mut r = vec![0.0f32; 24_000];
        l[0] = 1.0;
        r[0] = 1.0;
        d.process(&mut l, &mut r, 24_000.0);
        assert!(close(l[6000], 1.0, 1e-4) && r[6000].abs() < 1e-6);
        assert!(close(r[12_000], 0.5, 1e-4) && l[12_000].abs() < 1e-6);
    }

    #[test]
    fn reverb_has_a_tail_that_fades() {
        let mut v = Reverb::new();
        v.set(&ReverbSettings {
            predelay_ms: 10.0,
            ..Default::default()
        });
        let n = 48_000 * 8;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0;
        r[0] = 1.0;
        for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
            v.process(a, b);
        }
        // Nothing before the pre-delay, something after, and almost nothing by the tail's end.
        assert!(l[..400].iter().all(|x| *x == 0.0));
        let early = l[480..48_000].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(early > 0.01, "{early}");
        let tail = v.tail() as usize;
        assert!(tail < n, "{tail}");
        let late = l[tail..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(late < early * 1e-3, "{late}");
        // Stereo: the sides differ.
        assert!(l[5000..6000] != r[5000..6000]);
    }
}
