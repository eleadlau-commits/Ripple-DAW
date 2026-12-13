//! Modulator devices (codes 84 to 86, [`crate::kinds::lfo`], [`crate::kinds::env_follower`],
//! [`crate::kinds::shaper`]): an LFO, an Envelope Follower and
//! a Shaper. Each passes its sound on untouched and works out one value, 0..1, each block; its
//! mappings carry that value to parameters exactly as a rack's macro carries its own (a
//! modulator's [`crate::chain::RackLayout`] maps, macro 0 being its value; see
//! [`crate::chain::FreeChain::drive_over`]). So whatever a macro can reach (any device's numbers,
//! a plug-in's parameters, and whatever else the macro map learns to address), a modulator can
//! move too. The value set in one block moves its targets from the next.
//!
//! The arithmetic is textbook: LFO waves and their tempo sync are the Auto Filter's
//! ([`crate::effects::Shape`], [`crate::effects::synced_phase`]); the follower is a peak
//! detector with separate rise and fall times (one-pole smoothing, U. Zölzer, ed., *DAFX:
//! Digital Audio Effects*, 2nd ed., Wiley 2011, ch. 4 "Nonlinear processing: dynamics"); the
//! Shaper is a looped piecewise-linear curve through its breakpoints.

use crate::chain::Ctx;
use crate::effects::synced_phase;

// The three are devices in files of their own ([`crate::kinds::lfo`],
// [`crate::kinds::env_follower`], [`crate::kinds::shaper`]); here under their old names, with
// what they share.
pub use crate::kinds::env_follower::{
    follower_value, FollowerSettings, FollowerUnit, FOLLOWER, FOLLOWER_N,
};
pub use crate::kinds::lfo::{lfo_value, lfo_wave, LfoSettings, LfoUnit, LFO, LFO_N, LFO_WAVES};
pub use crate::kinds::shaper::{
    shape_at, ShaperSettings, ShaperUnit, SHAPER, SHAPER_N, SHAPER_POINTS,
};

/// Whether a kind is a modulator (its unit's value drives its mappings).
pub fn is_modulator(code: u16) -> bool {
    crate::chain::kind(code).is_some_and(|k| k.modulator)
}

/// A free-running or tempo-synced phase, moved on by a block of `n` frames at the context's
/// sample rate: where it is after.
pub(crate) fn advance(phase: f64, sync: bool, hz: f32, beats: f32, n: usize, ctx: &Ctx) -> f64 {
    if sync && ctx.clock.playing {
        // On the beat however playback got there: the position at the block's end.
        let quarters = ctx.clock.quarters + n as f64 / ctx.clock.frames_per_beat.max(1.0);
        synced_phase(quarters, beats)
    } else {
        let step = if sync {
            1.0 / (beats.max(1.0 / 64.0) as f64 * ctx.clock.frames_per_beat.max(1.0))
        } else {
            hz.max(0.0) as f64 / ctx.sample_rate as f64
        };
        (phase + step * n as f64).rem_euclid(1.0)
    }
}

/// How much of the way a one-pole follower moves towards its target over `n` frames for a
/// time constant of `ms`, at the standard rate.
pub fn smoothing(ms: f32, n: usize) -> f32 {
    smoothing_at(ms, n, crate::SAMPLE_RATE as f32)
}

/// [`smoothing`] at sample rate `fs`.
pub fn smoothing_at(ms: f32, n: usize, fs: f32) -> f32 {
    if ms <= 0.0 {
        1.0
    } else {
        1.0 - (-(n as f32) / (ms * 0.001 * fs)).exp()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::Unit;
    use crate::effects::Clock;

    fn ctx(playing: bool, quarters: f64) -> Ctx<'static> {
        Ctx {
            clock: Clock {
                playing,
                quarters,
                frames_per_beat: 24_000.0,
            },
            keys: [None; crate::chain::SIDECHAINS],
            lookahead: false,
            cpu: None,
            io: crate::external::Io::NONE,
            sample_rate: crate::SAMPLE_RATE as f32,
        }
    }

    fn run(u: &mut dyn Unit, blocks: usize, level: f32) -> Vec<f32> {
        let c = ctx(false, 0.0);
        (0..blocks)
            .map(|_| {
                let mut l = [level; 128];
                let mut r = [level; 128];
                u.process(&mut l, &mut r, &c);
                assert_eq!(l, [level; 128], "the sound passes untouched");
                u.modulation().unwrap()
            })
            .collect()
    }

    #[test]
    fn an_lfo_swings_at_its_rate() {
        let mut u = LfoUnit::default();
        u.set(&LfoSettings::default().to_floats());
        assert_eq!(u.modulation(), None, "off, it moves nothing");
        u.set(
            &LfoSettings {
                on: true,
                hz: 2.0,
                ..Default::default()
            }
            .to_floats(),
        );
        // One second: 375 blocks of 128, two cycles.
        let v = run(&mut u, 375, 0.0);
        let (lo, hi) = v
            .iter()
            .fold((1.0f32, 0.0f32), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!(lo < 0.02 && hi > 0.98, "{lo} {hi}");
        // Crossings of the middle going up: two a second.
        let ups = v.windows(2).filter(|w| w[0] < 0.5 && w[1] >= 0.5).count();
        assert!((1..=3).contains(&ups), "{ups}");
        // Half the amount: half the swing.
        let mut u = LfoUnit::default();
        u.set(
            &LfoSettings {
                on: true,
                hz: 2.0,
                amount: 0.5,
                ..Default::default()
            }
            .to_floats(),
        );
        let v = run(&mut u, 375, 0.0);
        assert!(v.iter().all(|x| (0.24..=0.76).contains(x)));
    }

    #[test]
    fn a_synced_lfo_lands_on_the_beat() {
        let mut u = LfoUnit::default();
        u.set(
            &LfoSettings {
                on: true,
                wave: 2, // saw up
                sync: true,
                beats: 4.0,
                ..Default::default()
            }
            .to_floats(),
        );
        let mut l = [0.0; 128];
        let mut r = [0.0; 128];
        // Two beats into a four-beat cycle: halfway up the saw.
        u.process(&mut l, &mut r, &ctx(true, 2.0 - 128.0 / 24_000.0));
        assert!((u.modulation().unwrap() - 0.5).abs() < 0.01);
        u.process(&mut l, &mut r, &ctx(true, 3.0 - 128.0 / 24_000.0));
        assert!((u.modulation().unwrap() - 0.75).abs() < 0.01);
    }

    #[test]
    fn random_waves_stay_in_range() {
        for wave in [5, 6] {
            let mut u = LfoUnit::default();
            u.set(
                &LfoSettings {
                    on: true,
                    wave,
                    hz: 20.0,
                    jitter: 1.0,
                    ..Default::default()
                }
                .to_floats(),
            );
            let v = run(&mut u, 400, 0.0);
            assert!(v.iter().all(|x| (0.0..=1.0).contains(x)));
            assert!(v.iter().any(|x| (x - v[0]).abs() > 0.05), "it moves");
        }
    }

    #[test]
    fn the_follower_rises_and_falls() {
        let mut u = FollowerUnit::default();
        let s = FollowerSettings {
            on: true,
            rise_ms: 5.0,
            fall_ms: 100.0,
            ..Default::default()
        };
        u.set(&s.to_floats());
        let up = run(&mut u, 40, 0.5);
        assert!((up.last().unwrap() - 0.5).abs() < 0.01);
        // 100 ms after silence: well down, not yet gone.
        let down = run(&mut u, 38, 0.0);
        let v = *down.last().unwrap();
        assert!(v > 0.05 && v < 0.3, "{v}");
        let mut u = FollowerUnit::default();
        u.set(
            &FollowerSettings {
                invert: true,
                gain_db: 6.02,
                ..s
            }
            .to_floats(),
        );
        let v = run(&mut u, 100, 0.5);
        assert!(v.last().unwrap().abs() < 0.01, "inverted, full scale");
    }

    #[test]
    fn the_shaper_follows_its_points() {
        let pts = [(0.0, 0.0), (0.25, 1.0), (1.0, 0.5)];
        assert_eq!(shape_at(&pts, 0.0), 0.0);
        assert!((shape_at(&pts, 0.125) - 0.5).abs() < 1e-6);
        assert!((shape_at(&pts, 0.625) - 0.75).abs() < 1e-6);
        assert_eq!(shape_at(&pts, 1.0), 0.5);
        let s = ShaperSettings {
            on: true,
            ..Default::default()
        };
        assert_eq!(ShaperSettings::from_floats(&s.to_floats()), Some(s));
        let mut u = ShaperUnit::default();
        u.set(&s.to_floats());
        let mut l = [0.0; 128];
        let mut r = [0.0; 128];
        // Synced over 4 beats: at beat 2 the ramp is at its top.
        u.process(&mut l, &mut r, &ctx(true, 2.0 - 128.0 / 24_000.0));
        assert!((u.modulation().unwrap() - 1.0).abs() < 0.01);
    }

    #[test]
    fn unsorted_points_are_put_in_order() {
        let mut v = ShaperSettings::default().to_floats();
        v[6] = 3.0;
        v[8..14].copy_from_slice(&[0.8, 0.2, 0.3, 0.9, 1.0, 0.1]);
        let s = ShaperSettings::from_floats(&v).unwrap();
        assert!(s.points[..3].windows(2).all(|w| w[0].0 <= w[1].0));
    }
}
