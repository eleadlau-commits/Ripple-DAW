//! The human player: its curves stay within their bounds, the same seed always plays the same,
//! different seeds play differently, the vibrato's rate drifts but within ±5 %, the pitch settles
//! into each note, and none of it touches the allocator.

use ripple_physmod::bowed::Gesture;
use ripple_physmod::human::*;
use ripple_physmod::{flute, reed, Violin};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

struct Counting;

// Counting is per thread: the other tests here run alongside and allocate as they please.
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

const PHRASE: Phrase = Phrase {
    start: 0.0,
    len: 8.0,
    peak: 0.6,
};

/// Note `i` of a part of notes `len` s long.
fn note(i: u32, len: f32) -> Note {
    Note {
        index: i,
        start: i as f32 * len,
        len,
    }
}

fn bow() -> Gesture {
    Gesture {
        pitch_hz: 440.0,
        bow_speed: -0.2,
        bow_force: 0.5,
        bow_position: 0.12,
        vibrato_hz: 5.5,
        vibrato_cents: 20.0,
        ..Default::default()
    }
}

/// Each block's time over `seconds`, with its note (of `len` s each).
fn blocks(seconds: f32, len: f32) -> impl Iterator<Item = (f32, Note)> {
    (0..(seconds * 375.0) as u32).map(move |b| {
        let t = b as f32 / 375.0;
        (t, note((t / len) as u32, len))
    })
}

#[test]
fn curves_stay_within_their_bounds() {
    let lo = (1.0 + ACCENT.0) * (1.0 - LIFT / 2.0) * (1.0 - TAPER) * (1.0 - FORCE_WANDER);
    let hi = (1.0 + ACCENT.1) * (1.0 + LIFT / 2.0) * (1.0 + FORCE_WANDER);
    let cents = SETTLE_CENTS + INTONATION_CENTS;
    for seed in 0..20 {
        let p = Player::new(seed);
        for (t, n) in blocks(8.0, 0.4 + 0.1 * (seed % 5) as f32) {
            let g = p.bowed(bow(), n, &PHRASE, t);
            let force = g.bow_force / 0.5;
            assert!((lo..=hi).contains(&force), "force share {force} at {t}");
            assert!(g.bow_speed < 0.0, "the bow kept its direction");
            assert!((1200.0 * (g.pitch_hz / 440.0).log2()).abs() <= cents + 1e-3);
            assert!((0.0..=20.0 * (1.0 + DEPTH_DRIFT) + 1e-4).contains(&g.vibrato_cents));
            assert!((0.02..=0.3).contains(&g.bow_position));

            // Silence stays silent.
            let quiet = Gesture {
                bow_speed: 0.0,
                bow_force: 0.0,
                ..bow()
            };
            let q = p.bowed(quiet, n, &PHRASE, t);
            assert_eq!((q.bow_speed, q.bow_force), (0.0, 0.0));

            let b = p.reed(
                reed::Breath {
                    pressure: 0.95,
                    vibrato_depth: 0.05,
                    ..Default::default()
                },
                n,
                &PHRASE,
                t,
            );
            assert!((0.0..=1.0).contains(&b.pressure));
            assert!((0.0..=0.05 * (1.0 + DEPTH_DRIFT) + 1e-6).contains(&b.vibrato_depth));

            let f = p.flute(
                flute::Breath {
                    pressure: 1.9,
                    vibrato_depth: 0.08,
                    ..Default::default()
                },
                n,
                &PHRASE,
                t,
            );
            assert!((0.0..=2.0).contains(&f.pressure));
            assert!((f.jet_ratio / 0.5 - 1.0).abs() <= JET_WANDER + 1e-5);
        }
    }
}

#[test]
fn the_same_seed_plays_the_same() {
    let (a, b) = (Player::new(99), Player::new(99));
    for (t, n) in blocks(4.0, 0.5) {
        assert_eq!(a.bowed(bow(), n, &PHRASE, t), b.bowed(bow(), n, &PHRASE, t));
        let r = reed::Breath {
            pressure: 0.5,
            ..Default::default()
        };
        assert_eq!(a.reed(r, n, &PHRASE, t), b.reed(r, n, &PHRASE, t));
    }
}

#[test]
fn different_seeds_play_differently() {
    let (a, b) = (Player::new(1), Player::new(2));
    let mut diff = 0.0;
    for (t, n) in blocks(4.0, 0.5) {
        let (x, y) = (a.bowed(bow(), n, &PHRASE, t), b.bowed(bow(), n, &PHRASE, t));
        diff += (x.bow_force - y.bow_force).abs() + (x.pitch_hz - y.pitch_hz).abs();
    }
    assert!(diff > 1.0, "{diff}");
}

#[test]
fn vibrato_rate_drifts_within_five_per_cent() {
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for seed in 0..10 {
        let p = Player::new(seed);
        for (t, n) in blocks(20.0, 2.0) {
            let (rate, _) = p.vibrato(n, 5.5, 20.0, t);
            let share = rate / 5.5 - 1.0;
            assert!(share.abs() <= RATE_DRIFT + 1e-6, "{share}");
            (lo, hi) = (lo.min(share), hi.max(share));
        }
    }
    // It really does drift: over several players it uses most of its room.
    assert!(hi - lo > 0.05, "{lo} {hi}");
}

#[test]
fn vibrato_comes_in_late_and_grows() {
    let p = Player::new(5);
    let n = note(0, 3.0);
    let (_, start) = p.vibrato(n, 5.5, 20.0, 0.01);
    let (_, later) = p.vibrato(n, 5.5, 20.0, 1.5);
    assert!(start < 0.5, "{start}");
    assert!(later > 15.0, "{later}");
    // On short notes it's sometimes left out altogether.
    let straight = (0..40)
        .filter(|&i| {
            let n = note(i, 0.3);
            p.vibrato(n, 5.5, 20.0, n.start + 0.25).1 == 0.0
        })
        .count();
    assert!((5..35).contains(&straight), "{straight}");
}

#[test]
fn pitch_settles_into_each_note() {
    let mut early = 0.0;
    let mut late = 0.0;
    for seed in 0..10 {
        let p = Player::new(seed);
        // Intonation drift aside: the settling alone.
        let calm = |n: Note, t: f32| p.cents(n, t) - INTONATION_CENTS * p.wander(Channel::Pitch, t);
        for i in 0..20 {
            let n = note(i, 1.0);
            let first = calm(n, n.start).abs();
            let mid = calm(n, n.start + 0.05).abs();
            let after = calm(n, n.start + 0.15).abs();
            assert!(first <= SETTLE_CENTS + 1e-4);
            assert!(mid < first && after < mid, "{first} {mid} {after}");
            assert!(after < 0.06 * first + 1e-4, "{first} {after}");
            early += first;
            late += after;
        }
    }
    assert!(
        early / 200.0 > 2.0,
        "starts a few cents off: {}",
        early / 200.0
    );
    assert!(
        late / 200.0 < 0.2,
        "and has found it by 150 ms: {}",
        late / 200.0
    );
}

#[test]
fn a_humanised_violin_stays_finite_and_bounded() {
    let p = Player::new(17);
    let mut v = Violin::default();
    let out = v.render(4.0, |t| {
        let n = note((t / 0.5) as u32, 0.5);
        let dir = if n.index.is_multiple_of(2) { 1.0 } else { -1.0 };
        let g = Gesture {
            bow_speed: dir * 0.2,
            ..bow()
        };
        p.bowed(g, n, &PHRASE, t)
    });
    assert!(out.iter().all(|x| x.is_finite() && x.abs() < 10.0));
    assert!(out.iter().map(|x| x * x).sum::<f32>() > 1e-3);
}

#[test]
fn humanising_never_allocates() {
    let p = Player::new(3);
    let mut v = Violin::default();
    let mut out = [0.0f32; 128];
    let mut sum = 0.0;
    COUNTING.with(|c| c.set(true));
    for (t, n) in blocks(4.0, 0.4) {
        let g = p.bowed(bow(), n, &PHRASE, t);
        v.process(&g, &mut out);
        let r = p.reed(reed::Breath::default(), n, &PHRASE, t);
        let f = p.flute(flute::Breath::default(), n, &PHRASE, t);
        sum += r.pressure + f.pressure + p.attack_scale(n);
    }
    COUNTING.with(|c| c.set(false));
    assert!(sum.is_finite());
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
}
