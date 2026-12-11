//! A string section behaves like one: every instrument plays in tune, a section is in tune but
//! not one voice copied (less periodic than a solo, different on each side), the same seed always
//! gives the same section, bow changes don't thump, it never blows up, and processing never
//! touches the allocator.

use ripple_physmod::bowed::Gesture;
use ripple_physmod::section::{Kind, Seating, Section};
use ripple_physmod::{BLOCK, SAMPLE_RATE};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

struct Counting;

// Counted on the test's own thread only: the other tests here allocate alongside it.
thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
static CALLS: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if COUNTING.with(Cell::get) {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        System.dealloc(p, l)
    }
}

#[global_allocator]
static A: Counting = Counting;

/// The pitch (Hz) and periodicity (1 = perfectly) of `x` near `f0`: a multi-period
/// autocorrelation, as in tests/behaviour.rs.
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

fn note(kind: Kind, pitch_hz: f32) -> Gesture {
    Gesture {
        pitch_hz,
        bow_speed: 0.2,
        bow_force: kind.force(),
        bow_position: 0.12,
        ..Default::default()
    }
}

fn mono(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| a + b).collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

#[test]
fn every_instrument_plays_in_tune() {
    let ranges: [(Kind, &[f32]); 3] = [
        (Kind::Violin, &[196.0, 440.0, 880.0, 1760.0]),
        (Kind::Viola, &[130.81, 261.63, 523.25, 880.0]),
        (Kind::Cello, &[65.41, 130.81, 261.63, 523.25]),
    ];
    for (kind, notes) in ranges {
        for &hz in notes {
            let mut s = Section::new(kind, 1, Seating::centre(), 1);
            let (l, r) = s.render(1.0, |_| note(kind, hz));
            let (f, periodic) = pitch(&mono(&l, &r)[24_000..], hz);
            let cents = 1200.0 * (f / hz).log2();
            assert!(
                cents.abs() < 10.0,
                "{kind:?} {hz} Hz plays {f} Hz ({cents} c)"
            );
            assert!(periodic > 0.85, "{kind:?} {hz} Hz: periodicity {periodic}");
        }
    }
}

#[test]
fn a_section_is_in_tune_but_not_one_voice() {
    let hz = 587.33;
    let solo =
        Section::new(Kind::Violin, 1, Seating::centre(), 4).render(2.0, |_| note(Kind::Violin, hz));
    let tutti =
        Section::new(Kind::Violin, 8, Seating::centre(), 4).render(2.0, |_| note(Kind::Violin, hz));
    let (fs, ps) = pitch(&mono(&solo.0, &solo.1)[48_000..], hz);
    let (ft, pt) = pitch(&mono(&tutti.0, &tutti.1)[48_000..], hz);
    let cents = 1200.0 * (ft / hz).log2();
    assert!(
        cents.abs() < 10.0,
        "section plays {ft} Hz ({cents} c), solo {fs}"
    );
    assert!(pt > 0.8, "section periodicity {pt}, solo {ps}");
    // Players a few cents apart drift in and out of phase: over half a second the sum stops
    // repeating itself, where one player still does.
    let long = |x: &[f32]| {
        let lag = ((0.5 * hz).round() * SAMPLE_RATE / hz).round() as usize;
        let e: f32 = x.iter().map(|v| v * v).sum();
        (lag - 3..=lag + 3)
            .map(|l| {
                x[..x.len() - l]
                    .iter()
                    .zip(&x[l..])
                    .map(|(a, b)| a * b)
                    .sum::<f32>()
                    / e
            })
            .fold(f32::MIN, f32::max)
    };
    let (ls, lt) = (
        long(&mono(&solo.0, &solo.1)[48_000..]),
        long(&mono(&tutti.0, &tutti.1)[48_000..]),
    );
    assert!(lt < ls - 0.1, "over 0.5 s: section {lt}, solo {ls}");
    // Seats spread the section across the stereo image.
    let (l, r) = (&tutti.0[48_000..], &tutti.1[48_000..]);
    let lr: f32 =
        l.iter().zip(r).map(|(a, b)| a * b).sum::<f32>() / (rms(l) * rms(r) * l.len() as f32);
    assert!(lr < 0.98, "left and right correlate {lr}");
}

#[test]
fn same_seed_same_section() {
    let g = |_| note(Kind::Violin, 440.0);
    let a = Section::new(Kind::Violin, 4, Seating::violins(), 7).render(0.5, g);
    let b = Section::new(Kind::Violin, 4, Seating::violins(), 7).render(0.5, g);
    let c = Section::new(Kind::Violin, 4, Seating::violins(), 8).render(0.5, g);
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn bow_changes_dont_thump() {
    // The string's slow offset flips with the bow; a section must not add it up.
    let mut s = Section::new(Kind::Violin, 16, Seating::centre(), 1);
    let (l, _) = s.render(3.0, |t| Gesture {
        bow_speed: if t < 1.5 { 0.2 } else { -0.2 },
        ..note(Kind::Violin, 440.0)
    });
    let level = rms(&l[48_000..72_000]);
    for w in l[48_000..].chunks(4800) {
        let mean = w.iter().sum::<f32>() / w.len() as f32;
        assert!(mean.abs() < 0.1 * level, "offset {mean} against {level}");
    }
}

#[test]
fn never_blows_up() {
    let mut seed = 11u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    for kind in [Kind::Violin, Kind::Viola, Kind::Cello] {
        let gestures: Vec<Gesture> = (0..30)
            .map(|_| Gesture {
                pitch_hz: 60.0 + 3000.0 * next(),
                bow_speed: 2.0 * next() - 1.0,
                bow_force: 20.0 * next(),
                bow_position: 0.02 + 0.48 * next(),
                vibrato_hz: 8.0 * next(),
                vibrato_cents: 60.0 * next(),
            })
            .collect();
        let mut s = Section::new(kind, 6, Seating::centre(), 3);
        let (l, r) = s.render(6.0, |t| gestures[((t * 5.0) as usize).min(29)]);
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 1e4));
    }
}

#[test]
fn process_never_allocates() {
    let mut s = Section::new(Kind::Cello, 8, Seating::cellos(), 5);
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    COUNTING.with(|c| c.set(true));
    for i in 0..1500 {
        let g = Gesture {
            pitch_hz: 70.0 + (i % 50) as f32 * 10.0,
            bow_speed: if i % 300 < 150 { 0.2 } else { -0.2 },
            bow_force: 0.1 + (i % 7) as f32,
            bow_position: 0.05 + (i % 10) as f32 * 0.02,
            vibrato_hz: 5.0,
            vibrato_cents: 20.0,
        };
        // Short blocks too.
        let n = if i % 5 == 0 { 37 } else { BLOCK };
        s.process(&g, &mut l[..n], &mut r[..n]);
    }
    COUNTING.with(|c| c.set(false));
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
}
