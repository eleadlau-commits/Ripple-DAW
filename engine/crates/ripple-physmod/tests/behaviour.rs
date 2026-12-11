//! The bowed string behaves like one: in tune, a clean periodic tone inside the Schelleng force
//! window, a raucous crunch above it, steady through bow changes, and never blows up.

use ripple_physmod::body::Body;
use ripple_physmod::bowed::{schelleng, Gesture, StringSpec};
use ripple_physmod::{Violin, SAMPLE_RATE};

/// The pitch (Hz, interpolated between lags) and how periodic `x` is (1 = perfectly), searching
/// near `f0`.
fn pitch(x: &[f32], f0: f32) -> (f32, f32) {
    // Several periods' lag, so a part-sample error spreads over them.
    let k = (400.0 * f0 / SAMPLE_RATE).round().max(1.0);
    let p = k * SAMPLE_RATE / f0;
    // Within a fifth of a period either side, so a neighbouring multiple can't win.
    let one = SAMPLE_RATE / f0;
    let (lo, hi) = ((p - 0.2 * one) as usize, (p + 0.2 * one) as usize + 1);
    let e: f32 = x.iter().map(|v| v * v).sum();
    let corr = |lag: usize| -> f32 {
        x[..x.len() - lag]
            .iter()
            .zip(&x[lag..])
            .map(|(a, b)| a * b)
            .sum::<f32>()
            / e
    };
    let (mut lag, mut best) = (lo, f32::MIN);
    for l in lo..=hi {
        let c = corr(l);
        if c > best {
            (lag, best) = (l, c);
        }
    }
    let (a, b, c) = (corr(lag - 1), best, corr(lag + 1));
    let shift = 0.5 * (a - c) / (a - 2.0 * b + c);
    // Periodicity from one period's lag.
    let near = one.round() as usize;
    let periodic = (near - 2..=near + 2).map(corr).fold(f32::MIN, f32::max);
    (k * SAMPLE_RATE / (lag as f32 + shift), periodic)
}

fn note(pitch_hz: f32, force: f32) -> Gesture {
    Gesture {
        pitch_hz,
        bow_speed: 0.2,
        bow_force: force,
        bow_position: 0.12,
        ..Default::default()
    }
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

#[test]
fn plays_in_tune_across_the_range() {
    for hz in [196.0, 440.0, 880.0, 1320.0, 1760.0, 2640.0] {
        let mut v = Violin::default();
        let out = v.render(1.0, |_| note(hz, 0.5));
        let (f, periodic) = pitch(&out[24_000..], hz);
        let cents = 1200.0 * (f / hz).log2();
        // Within what a player hears as in tune. A duller string runs sharper (up to about 17
        // cents at the top); correcting that is still to do.
        assert!(cents.abs() < 6.0, "{hz} Hz plays {f} Hz ({cents} cents)");
        assert!(periodic > 0.9, "{hz} Hz: periodicity {periodic}");
    }
}

#[test]
fn too_much_force_crunches() {
    let spec = StringSpec::violin();
    let (_, max) = schelleng(spec.z, &spec.rosin, 0.2, 0.12, 10.0);
    // Listen to the string itself, at the bridge: the body would smooth what we measure.
    let bare = || Violin {
        body: Body::new(&[], 1.0),
        ..Violin::default()
    };
    let mut clean = bare();
    let mut crunch = bare();
    let a = clean.render(1.0, |_| note(440.0, 0.5 * max));
    let b = crunch.render(1.0, |_| note(440.0, 4.0 * max));
    let (_, pa) = pitch(&a[24_000..], 440.0);
    let (_, pb) = pitch(&b[24_000..], 440.0);
    assert!(pa > 0.95, "clean tone periodicity {pa}");
    assert!(pb < 0.8, "crunch periodicity {pb}");
}

#[test]
fn bow_change_keeps_the_note_going() {
    let mut v = Violin::default();
    let out = v.render(2.0, |t| Gesture {
        bow_speed: if t < 1.0 { 0.2 } else { -0.2 },
        ..note(440.0, 0.5)
    });
    let before = rms(&out[36_000..48_000]);
    let after = rms(&out[84_000..96_000]);
    assert!(
        after > 0.5 * before && after < 2.0 * before,
        "{before} then {after}"
    );
}

#[test]
fn vibrato_moves_the_pitch() {
    let mut v = Violin::default();
    let out = v.render(1.0, |_| Gesture {
        vibrato_hz: 2.0,
        vibrato_cents: 30.0,
        ..note(440.0, 0.5)
    });
    // Around 0.5 s the vibrato is at its middle; a quarter of a 2 Hz cycle later, at its top.
    let (mid, _) = pitch(&out[22_500..25_500], 440.0);
    let (top, _) = pitch(&out[28_500..31_500], 440.0);
    assert!(1200.0 * (top / mid).log2() > 10.0, "{top} vs {mid}");
}

#[test]
fn never_blows_up() {
    let mut v = Violin::default();
    let mut seed = 7u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    let gestures: Vec<Gesture> = (0..40)
        .map(|_| Gesture {
            pitch_hz: 190.0 + 3000.0 * next(),
            bow_speed: 2.0 * next() - 1.0,
            bow_force: 20.0 * next(),
            bow_position: 0.02 + 0.48 * next(),
            vibrato_hz: 8.0 * next(),
            vibrato_cents: 60.0 * next(),
        })
        .collect();
    let out = v.render(8.0, |t| gestures[((t * 5.0) as usize).min(39)]);
    assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1e4));
}
