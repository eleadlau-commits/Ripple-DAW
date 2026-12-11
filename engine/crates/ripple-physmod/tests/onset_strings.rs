//! The bowing arm's note starts, bow changes and releases on the violin: in tune once settled,
//! every start a little different (and the same again from the same seed), bow changes that dip
//! and recover, lifts that ring on, up-bows as loud as down-bows, nothing blowing up under
//! random parts, and no allocation while playing.

use ripple_physmod::body::Body;
use ripple_physmod::bowed::Bowed;
use ripple_physmod::bowing::{distribute, Articulation, BowNote, BowSpec, Bowing};
use ripple_physmod::human::Player;
use ripple_physmod::section::Rng;
use ripple_physmod::{Violin, SAMPLE_RATE};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static CALLS: Cell<u64> = const { Cell::new(0) };
}

fn count() {
    // `try_with`: the allocator can run while thread-locals are being torn down.
    let _ = COUNTING.try_with(|c| {
        if c.get() {
            let _ = CALLS.try_with(|n| n.set(n.get() + 1));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count();
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count();
        System.dealloc(p, l)
    }
}

#[global_allocator]
static A: Counting = Counting;

const SR: f32 = SAMPLE_RATE;

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

/// Pitch near `f0` (Hz) from a multi-period autocorrelation, as tests/behaviour.rs measures it.
fn pitch(x: &[f32], f0: f32) -> f32 {
    let k = (200.0 * f0 / SR).round().max(1.0);
    let p = k * SR / f0;
    let one = SR / f0;
    let (lo, hi) = ((p - 0.2 * one) as usize, (p + 0.2 * one) as usize + 1);
    let corr = |lag: usize| -> f32 {
        x[..x.len() - lag]
            .iter()
            .zip(&x[lag..])
            .map(|(a, b)| a * b)
            .sum::<f32>()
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
    k * SR / (lag as f32 + shift)
}

/// How noisy `x` is against a copy of itself one period of `f0` later: 0 dB is no periodicity
/// at all, far below it a clean periodic tone.
fn roughness(x: &[f32], f0: f32) -> f32 {
    let p = (SR / f0).round() as usize;
    let d: f32 = x[p..].iter().zip(x).map(|(a, b)| (a - b) * (a - b)).sum();
    let e: f32 = x.iter().map(|v| v * v).sum::<f32>() * 2.0;
    10.0 * (d / e.max(1e-20)).log10()
}

fn note(pitch_hz: f32, start: f32, len: f32, how: Articulation, lift: bool) -> BowNote {
    BowNote {
        pitch_hz,
        start,
        len,
        level: 0.6,
        how,
        lift,
        plan: None,
    }
}

/// A violin's arm without vibrato, so pitch can be read straight off.
fn arm(seed: u64) -> Bowing {
    Bowing::new(
        BowSpec {
            vibrato_cents: 0.0,
            ..BowSpec::violin()
        },
        seed,
    )
}

/// Plays `notes` with `arm` on a fresh violin, without a player's wander.
fn play(arm: &Bowing, notes: &[BowNote], seconds: f32) -> Vec<f32> {
    let still = Player {
        amount: 0.0,
        ..Player::new(1)
    };
    let v = Violin::default();
    let (mut s, mut b) = (v.string, v.body);
    arm.render(notes, &still, &mut s, &mut b, seconds)
}

/// `count` notes at `hz`, each `len` s, all beginning `how` after a first that enters, ending
/// with a lift.
fn run(hz: &[f32], len: f32, how: Articulation) -> Vec<BowNote> {
    let n = hz.len();
    (0..n)
        .map(|i| {
            let h = if i == 0 { Articulation::Enter } else { how };
            note(hz[i], i as f32 * len, len, h, i == n - 1)
        })
        .collect()
}

fn span(x: &[f32], a: f32, b: f32) -> &[f32] {
    &x[(a * SR) as usize..(b * SR) as usize]
}

#[test]
fn every_note_settles_in_tune() {
    // A scale up and down, détaché, legato and slurred, all within 10 cents from 150 ms in.
    let hz = [
        440.0, 493.88, 554.37, 587.33, 659.25, 739.99, 880.0, 739.99, 587.33, 440.0,
    ];
    for how in [
        Articulation::Detache,
        Articulation::Legato,
        Articulation::Slur,
        Articulation::Martele,
    ] {
        let notes = run(&hz, 0.5, how);
        let x = play(&arm(7), &notes, 5.5);
        for n in &notes {
            // Clear of the bow change (or a martelé's stop) at the end.
            let end = if how == Articulation::Martele {
                0.2
            } else {
                0.06
            };
            let f = pitch(span(&x, n.start + 0.15, n.start + n.len - end), n.pitch_hz);
            let c = 1200.0 * (f / n.pitch_hz).log2();
            assert!(c.abs() < 10.0, "{how:?} {} Hz: {c} cents", n.pitch_hz);
        }
    }
}

#[test]
fn starts_differ_note_to_note_and_repeat_from_the_seed() {
    // Eight détaché A4s: the first 50 ms of each must not all measure alike.
    let notes = run(&[440.0; 8], 0.4, Articulation::Detache);
    let a = play(&arm(3), &notes, 3.6);
    let b = play(&arm(3), &notes, 3.6);
    assert_eq!(a, b, "the same seed must play the same");
    let starts: Vec<f32> = notes[1..]
        .iter()
        .map(|n| roughness(span(&a, n.start, n.start + 0.05), 440.0))
        .collect();
    let mean = starts.iter().sum::<f32>() / starts.len() as f32;
    let sd =
        (starts.iter().map(|r| (r - mean) * (r - mean)).sum::<f32>() / starts.len() as f32).sqrt();
    assert!(sd > 0.5, "starts all alike: {starts:?}");
    let other = play(&arm(4), &notes, 3.6);
    assert_ne!(a, other);
}

#[test]
fn a_bow_change_dips_and_recovers() {
    let notes = run(&[440.0; 4], 0.5, Articulation::Detache);
    let x = play(&arm(5), &notes, 2.2);
    for n in &notes[1..] {
        let steady = rms(span(&x, n.start + 0.25, n.start + 0.4));
        let turn = rms(span(&x, n.start - 0.004, n.start + 0.008));
        assert!(db(turn) < db(steady) - 1.0, "no dip at {}", n.start);
        let back = rms(span(&x, n.start + 0.12, n.start + 0.17));
        assert!(back > 0.7 * steady, "slow to recover at {}", n.start);
    }
}

#[test]
fn a_lift_rings_on_and_dies_away() {
    let notes = [note(587.33, 0.0, 0.8, Articulation::Enter, true)];
    let x = play(&arm(6), &notes, 2.0);
    let held = rms(span(&x, 0.5, 0.7));
    let after = rms(span(&x, 0.82, 0.86));
    let late = rms(span(&x, 1.8, 2.0));
    // Not cut: within 20 dB 20 ms after the bow leaves; gone a second later.
    assert!(db(after) > db(held) - 20.0, "{} vs {}", db(after), db(held));
    assert!(db(late) < db(held) - 40.0, "{} vs {}", db(late), db(held));
}

#[test]
fn martele_stops_between_notes() {
    let notes = run(&[440.0, 493.88, 554.37, 587.33], 0.4, Articulation::Martele);
    let x = play(&arm(8), &notes, 1.8);
    for w in notes.windows(2) {
        let held = rms(span(&x, w[0].start + 0.15, w[0].start + 0.25));
        let gap = rms(span(&x, w[1].start - 0.015, w[1].start - 0.003));
        assert!(
            db(gap) < db(held) - 10.0,
            "no stop before {}: {} vs {} dB",
            w[1].start,
            db(gap),
            db(held)
        );
    }
}

#[test]
fn up_bows_are_as_loud_as_down_bows() {
    let notes = run(&[440.0; 10], 0.5, Articulation::Detache);
    let x = play(&arm(9), &notes, 5.2);
    let (mut down, mut up) = (0.0, 0.0);
    for (i, n) in notes.iter().enumerate().skip(1) {
        let l = db(rms(span(&x, n.start + 0.1, n.start + n.len - 0.05)));
        if Bowing::direction(&notes, i) > 0.0 {
            down += l / 4.0;
        } else {
            up += l / 5.0;
        }
    }
    assert!((down - up).abs() < 1.5, "down {down} dB, up {up} dB");
}

#[test]
fn random_parts_stay_finite_and_bounded() {
    let mut r = Rng::new(42);
    for seed in 0..6 {
        let mut notes = Vec::new();
        let mut t = 0.0;
        for i in 0..24 {
            let how = match (r.unit() * 5.0) as u32 {
                0 => Articulation::Enter,
                1 => Articulation::Legato,
                2 => Articulation::Detache,
                3 => Articulation::Martele,
                _ => Articulation::Slur,
            };
            let len = 0.03 + 0.5 * r.unit();
            notes.push(BowNote {
                pitch_hz: 196.0 * 2f32.powf(3.0 * r.unit()),
                start: t,
                len,
                level: 1.2 * r.unit(),
                how: if i == 0 { Articulation::Enter } else { how },
                lift: r.unit() < 0.2,
                plan: None,
            });
            t += len + if notes[i].lift { 0.2 * r.unit() } else { 0.0 };
        }
        let arm = Bowing::new(BowSpec::violin(), seed);
        if seed % 2 == 1 {
            distribute(&arm, &mut notes);
        }
        let v = Violin::default();
        let (mut s, mut b) = (v.string, v.body);
        let x = arm.render(&notes, &Player::new(seed), &mut s, &mut b, t + 0.5);
        for (i, v) in x.iter().enumerate() {
            assert!(v.is_finite() && v.abs() < 20.0, "seed {seed}: {v} at {i}");
        }
    }
}

#[test]
fn playing_never_allocates() {
    let notes = run(
        &[440.0, 554.37, 659.25, 587.33, 493.88, 440.0],
        0.3,
        Articulation::Detache,
    );
    let mut slurred = notes.clone();
    slurred[2].how = Articulation::Slur;
    slurred[4].how = Articulation::Martele;
    let arm = Bowing::new(BowSpec::cello(), 2);
    // Half the part with its bow planned, half from the levels.
    let mut planned = slurred.clone();
    distribute(&arm, &mut planned);
    slurred[3..].copy_from_slice(&planned[3..]);
    let who = Player::new(2);
    let mut s = Bowed::new(ripple_physmod::section::Kind::Cello.string(), 62.0);
    let mut b = Body::violin();
    let mut out = [0.0f32; ripple_physmod::BLOCK];
    COUNTING.with(|c| c.set(true));
    for i in 0..800 {
        let t = (i * ripple_physmod::BLOCK) as f32 / SR;
        arm.process(&slurred, &who, t, &mut s, &mut b, &mut out);
    }
    COUNTING.with(|c| c.set(false));
    assert_eq!(CALLS.with(|n| n.get()), 0);
}
