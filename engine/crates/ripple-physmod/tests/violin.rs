//! The violin, round two: natural and artificial harmonics, pizzicato, a dull string that stays
//! in tune, and processing that still never allocates with all of them in play.

use ripple_physmod::bowed::{Gesture, Pluck, StringSpec, Touch};
use ripple_physmod::{Violin, BLOCK, SAMPLE_RATE};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

/// The pitch (Hz) and periodicity of `x` near `f0`, by multi-period autocorrelation (as in
/// tests/behaviour.rs).
fn pitch(x: &[f32], f0: f32) -> (f32, f32) {
    let k = (400.0 * f0 / SAMPLE_RATE).round().max(1.0);
    let p = k * SAMPLE_RATE / f0;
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
    let near = one.round() as usize;
    let periodic = (near - 2..=near + 2).map(corr).fold(f32::MIN, f32::max);
    (k * SAMPLE_RATE / (lag as f32 + shift), periodic)
}

fn cents(f: f32, to: f32) -> f32 {
    1200.0 * (f / to).log2()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// The level of `x` at `hz` (a Hann-windowed single-bin DFT).
fn level(x: &[f32], hz: f32) -> f32 {
    let n = x.len() as f32;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
        let ph = std::f64::consts::TAU * hz as f64 * i as f64 / SAMPLE_RATE as f64;
        re += (v * w) as f64 * ph.cos();
        im += (v * w) as f64 * ph.sin();
    }
    ((re * re + im * im).sqrt() / n as f64) as f32
}

/// The share of the power in the first `count` partials of `f0` that is in partials `n`, `2n`,
/// …: 1 when only the harmonic sounds.
fn purity(x: &[f32], f0: f32, n: usize, count: usize) -> f32 {
    let (mut on, mut all) = (0.0, 0.0);
    for k in 1..=count {
        let l = level(x, f0 * k as f32).powi(2);
        all += l;
        if k % n == 0 {
            on += l;
        }
    }
    on / all
}

fn bowed(pitch_hz: f32) -> Gesture {
    Gesture {
        pitch_hz,
        bow_speed: 0.2,
        bow_force: 0.5,
        bow_position: 0.12,
        ..Default::default()
    }
}

fn harmonic(pitch_hz: f32, at: f32) -> Gesture {
    Gesture {
        touch: Touch {
            position: at,
            pressure: 0.5,
        },
        bow_force: 0.3,
        bow_position: 0.08,
        ..bowed(pitch_hz)
    }
}

/// Plucks `hz` on a fresh violin and lets it ring for `seconds`.
fn pizz(hz: f32, seconds: f32, pluck: Pluck) -> Vec<f32> {
    let mut v = Violin::default();
    let g = Gesture {
        pitch_hz: hz,
        ..Default::default()
    };
    v.string.jump(&g);
    v.string.pluck(&pluck);
    v.render(seconds, |_| g)
}

#[test]
fn a_dull_string_stays_in_tune() {
    // Before the bridge's loss was linear-phase, bright 0.3 ran 17 cents sharp at 2640 Hz.
    for bright in [0.3, 0.5, 0.75] {
        for hz in [196.0, 440.0, 880.0, 1760.0, 2640.0] {
            let mut v = Violin::default();
            v.string.spec = StringSpec {
                bright,
                ..StringSpec::violin()
            };
            let out = v.render(1.0, |_| bowed(hz));
            let (f, periodic) = pitch(&out[24_000..], hz);
            let c = cents(f, hz);
            assert!(c.abs() < 8.0, "bright {bright}, {hz} Hz: {c} cents");
            assert!(
                periodic > 0.9,
                "bright {bright}, {hz} Hz: periodicity {periodic}"
            );
        }
    }
}

#[test]
fn natural_and_artificial_harmonics_sound_the_right_partial() {
    // (stopped pitch, where the finger touches, which partial sounds)
    let cases = [
        (440.0, 0.5, 2),
        (440.0, 1.0 / 3.0, 3),
        (440.0, 2.0 / 3.0, 3),
        (440.0, 0.25, 4),
        (440.0, 0.2, 5),
        (196.0, 0.25, 4),
        // Artificial: D4 stopped, touched a fourth higher, sounds D6.
        (293.66, 0.75, 4),
    ];
    for (open, at, n) in cases {
        let mut v = Violin::default();
        let out = v.render(1.0, |_| harmonic(open, at));
        let x = &out[24_000..];
        let want = open * n as f32;
        let (f, periodic) = pitch(x, want);
        let pure = purity(x, open, n, 4 * n);
        assert!(
            cents(f, want).abs() < 3.0,
            "{open} at {at}: {f} Hz, want {want}"
        );
        assert!(periodic > 0.8, "{open} at {at}: periodicity {periodic}");
        assert!(pure > 0.95, "{open} at {at}: purity {pure}");
        assert!(rms(x) > 0.02, "{open} at {at}: too quiet");
    }
}

#[test]
fn without_a_touch_the_fundamental_sounds() {
    let mut v = Violin::default();
    let out = v.render(1.0, |_| Gesture {
        touch: Touch {
            position: 0.5,
            pressure: 0.0,
        },
        ..bowed(440.0)
    });
    assert!(purity(&out[24_000..], 440.0, 2, 8) < 0.7);
}

#[test]
fn pressing_right_down_stops_the_string_there() {
    // A full stop halfway along leaves half the string: an octave up, all partials.
    let mut v = Violin::default();
    let out = v.render(1.0, |_| Gesture {
        touch: Touch {
            position: 0.5,
            pressure: 1.0,
        },
        ..bowed(440.0)
    });
    let (f, periodic) = pitch(&out[24_000..], 880.0);
    assert!(cents(f, 880.0).abs() < 5.0, "{f}");
    assert!(periodic > 0.9);
}

#[test]
fn pizzicato_rings_in_tune_and_dies_away() {
    for hz in [196.0, 440.0, 880.0, 1760.0] {
        let out = pizz(hz, 2.0, Pluck::default());
        let (f, periodic) = pitch(&out[1_200..7_200], hz);
        assert!(cents(f, hz).abs() < 5.0, "{hz}: {f}");
        // A decaying note with the body's own ring on top: less periodic than a bowed one.
        assert!(periodic > 0.8, "{hz}: periodicity {periodic}");
        let start = rms(&out[..4_800]);
        let late = rms(&out[86_400..96_000]);
        // Short: at least 40 dB down by 1.8 s even on the open G (a real one rings 1 to 2 s).
        assert!(late < start * 0.01, "{hz}: {start} then {late}");
        assert!(start > 0.01, "{hz}: silent");
    }
    // Higher notes die faster, as on a real violin.
    let t60 = |x: &[f32]| {
        let first = rms(&x[..2_400]);
        x.chunks(2_400)
            .position(|c| rms(c) < first * 1e-3)
            .unwrap_or(999)
    };
    assert!(t60(&pizz(880.0, 2.0, Pluck::default())) < t60(&pizz(196.0, 2.0, Pluck::default())));
}

#[test]
fn a_wider_finger_plucks_darker() {
    let centroid = |x: &[f32]| {
        let (mut num, mut den) = (0.0, 0.0);
        for k in 1..=20 {
            let l = level(x, 440.0 * k as f32);
            num += k as f32 * l;
            den += l;
        }
        num / den
    };
    let tip = pizz(
        440.0,
        0.2,
        Pluck {
            width: 0.02,
            ..Pluck::default()
        },
    );
    let pad = pizz(
        440.0,
        0.2,
        Pluck {
            width: 0.2,
            ..Pluck::default()
        },
    );
    assert!(centroid(&pad[..4_800]) < centroid(&tip[..4_800]));
}

#[test]
fn never_blows_up_with_touches_and_plucks() {
    let mut v = Violin::default();
    let mut seed = 11u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    let mut out = [0.0; BLOCK];
    let mut g = Gesture::default();
    for i in 0..3000 {
        if i % 40 == 0 {
            g = Gesture {
                pitch_hz: 190.0 + 3000.0 * next(),
                bow_speed: 2.0 * next() - 1.0,
                bow_force: if next() < 0.3 { 0.0 } else { 20.0 * next() },
                bow_position: 0.02 + 0.48 * next(),
                vibrato_hz: 8.0 * next(),
                vibrato_cents: 60.0 * next(),
                touch: Touch {
                    position: next(),
                    pressure: if next() < 0.5 { 0.0 } else { next() },
                },
            };
            if next() < 0.3 {
                v.string.pluck(&Pluck {
                    position: next(),
                    strength: 3.0 * next(),
                    width: next(),
                });
            }
        }
        v.process(&g, &mut out);
        assert!(
            out.iter().all(|x| x.is_finite() && x.abs() < 1e4),
            "block {i}"
        );
    }
}

struct Counting;

// Counted on the measuring thread only: the other tests here run alongside it and allocate.
thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
static CALLS: AtomicU64 = AtomicU64::new(0);

fn counting() -> bool {
    COUNTING.try_with(Cell::get).unwrap_or(false)
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if counting() {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if counting() {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        System.dealloc(p, l)
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn harmonics_and_pizzicato_never_allocate() {
    let mut v = Violin::default();
    let mut out = [0.0f32; BLOCK];
    COUNTING.with(|c| c.set(true));
    for i in 0..2000 {
        let g = Gesture {
            pitch_hz: 200.0 + (i % 50) as f32 * 20.0,
            bow_speed: if i % 300 < 150 { 0.2 } else { -0.2 },
            bow_force: if i % 500 < 250 { 0.4 } else { 0.0 },
            touch: Touch {
                position: 0.2 + (i % 4) as f32 * 0.1,
                pressure: (i % 3) as f32 * 0.5,
            },
            ..Default::default()
        };
        if i % 97 == 0 {
            v.string.pluck(&Pluck::default());
        }
        // A new brightness redesigns the loss filter in place.
        v.string.spec.bright = if i % 200 < 100 { 0.75 } else { 0.3 };
        v.process(&g, &mut out);
    }
    COUNTING.with(|c| c.set(false));
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
}
