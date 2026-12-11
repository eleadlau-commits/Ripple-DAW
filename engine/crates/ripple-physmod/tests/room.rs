//! The room behaves like one: each preset's impulse response decays in its reverb time (within
//! 20 percent), the highs die away faster than the lows, the two sides' tails are decorrelated,
//! it stays finite and bounded under 30 s of loud noise, and `add` and `finish` never touch the
//! allocator.

use ripple_physmod::room::{Room, RoomSpec};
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

fn presets() -> [(&'static str, RoomSpec); 3] {
    [
        ("hall", RoomSpec::hall()),
        ("chamber", RoomSpec::chamber()),
        ("studio", RoomSpec::studio()),
    ]
}

/// Reverb time from Schroeder's backward integration of `energy` (per sample): the slope between
/// −5 and −25 dB on the decay curve, extended to 60 dB (T20, ISO 3382).
fn rt60(energy: &[f32]) -> f32 {
    let mut edc = vec![0.0f64; energy.len()];
    let mut acc = 0.0f64;
    for i in (0..energy.len()).rev() {
        acc += energy[i] as f64;
        edc[i] = acc;
    }
    let total = edc[0];
    let db = |i: usize| 10.0 * (edc[i] / total).log10();
    let at = |level: f64| (0..edc.len()).find(|&i| db(i) <= level).unwrap();
    let (a, b) = (at(-5.0), at(-25.0));
    (b - a) as f32 / SAMPLE_RATE * 3.0
}

/// One-pole low-pass, twice (−12 dB per octave) at `hz`.
fn lowpass(x: &[f32], hz: f32) -> Vec<f32> {
    let k = 1.0 - (-2.0 * std::f32::consts::PI * hz / SAMPLE_RATE).exp();
    let (mut a, mut b) = (0.0, 0.0);
    x.iter()
        .map(|&s| {
            a += k * (s - a);
            b += k * (a - b);
            b
        })
        .collect()
}

fn highpass(x: &[f32], hz: f32) -> Vec<f32> {
    let lo = lowpass(x, hz);
    let once: Vec<f32> = x.iter().zip(&lo).map(|(a, b)| a - b).collect();
    let lo = lowpass(&once, hz);
    once.iter().zip(&lo).map(|(a, b)| a - b).collect()
}

fn energy(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| a * a + b * b).collect()
}

#[test]
fn reverb_time_matches_each_preset() {
    for (name, spec) in presets() {
        let (l, r) = Room::new(spec).impulse_response(spec.decay_s * 2.0 + 0.5, 0.0, 0.5);
        // Measured in the middle band, 250 Hz to 2 kHz, as concert halls' reverb times are quoted
        // (ISO 3382: the mean of the 500 Hz and 1 kHz octaves).
        let mid = |x: &[f32]| lowpass(&highpass(x, 250.0), 2000.0);
        let t = rt60(&energy(&mid(&l), &mid(&r)));
        let broad = rt60(&energy(&l, &r));
        println!(
            "{name}: RT60 {t:.2} s mid band, {broad:.2} s broadband (spec {:.2} s)",
            spec.decay_s
        );
        assert!(
            (t / spec.decay_s - 1.0).abs() < 0.2,
            "{name}: RT60 {t:.2} s, spec {:.2} s",
            spec.decay_s
        );
    }
}

#[test]
fn highs_decay_faster_than_lows() {
    for (name, spec) in presets() {
        let (l, r) = Room::new(spec).impulse_response(spec.decay_s * 2.0 + 0.5, 0.0, 0.5);
        let low = rt60(&energy(&lowpass(&l, 400.0), &lowpass(&r, 400.0)));
        let high = rt60(&energy(&highpass(&l, 8000.0), &highpass(&r, 8000.0)));
        println!("{name}: RT60 below 400 Hz {low:.2} s, above 8 kHz {high:.2} s");
        assert!(
            high < 0.85 * low,
            "{name}: low {low:.2} s, high {high:.2} s"
        );
    }
}

#[test]
fn left_and_right_tails_are_decorrelated() {
    for (name, spec) in presets() {
        let (l, r) = Room::new(spec).impulse_response(spec.decay_s + 0.2, 0.0, 0.5);
        // The tail: after the early reflections.
        let from = (0.1 * SAMPLE_RATE) as usize;
        let (l, r) = (&l[from..], &r[from..]);
        let lr: f64 = l.iter().zip(r).map(|(a, b)| (a * b) as f64).sum();
        let ll: f64 = l.iter().map(|a| (a * a) as f64).sum();
        let rr: f64 = r.iter().map(|a| (a * a) as f64).sum();
        let c = lr / (ll * rr).sqrt();
        println!("{name}: left/right tail correlation {c:.3}");
        assert!(c.abs() < 0.5, "{name}: correlation {c:.3}");
    }
}

#[test]
fn a_far_source_is_quieter_and_later() {
    let mut near = Room::new(RoomSpec::chamber());
    let mut far = Room::new(RoomSpec::chamber());
    let (nl, _) = near.impulse_response(0.1, 0.0, 0.0);
    let (fl, _) = far.impulse_response(0.1, 0.0, 1.0);
    let peak = |x: &[f32]| {
        x.iter().enumerate().fold(
            (0, 0f32),
            |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
        )
    };
    let (ni, nv) = peak(&nl);
    let (fi, fv) = peak(&fl);
    assert!(fi > ni && fv < nv * 0.8, "near {ni} {nv}, far {fi} {fv}");
}

#[test]
fn a_panned_source_leans_its_side() {
    let mut room = Room::new(RoomSpec::chamber());
    let (l, r) = room.impulse_response(0.05, -0.8, 0.0);
    let e = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
    assert!(e(&l) > 2.0 * e(&r));
}

/// A small deterministic noise source.
fn noise(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed as f32 / u32::MAX as f32 * 2.0 - 1.0
}

#[test]
fn stable_under_thirty_seconds_of_noise() {
    for (name, spec) in presets() {
        let mut room = Room::new(spec);
        let mut seed = 0x1234_5678;
        let blocks = (30.0 * SAMPLE_RATE) as usize / BLOCK;
        let mut peak = 0f32;
        let mut x = [0.0f32; BLOCK];
        let mut y = [0.0f32; BLOCK];
        for b in 0..blocks {
            let mut l = [0.0f32; BLOCK];
            let mut r = [0.0f32; BLOCK];
            for s in &mut x {
                *s = noise(&mut seed);
            }
            for s in &mut y {
                *s = 0.5 * noise(&mut seed);
            }
            let pan = ((b % 97) as f32 / 48.0) - 1.0;
            room.add(&x, pan, (b % 13) as f32 / 12.0, &mut l, &mut r);
            room.add(&y, -pan, 0.3, &mut l, &mut r);
            room.finish(&mut l, &mut r);
            for v in l.iter().chain(&r) {
                assert!(v.is_finite(), "{name}: not finite");
                peak = peak.max(v.abs());
            }
        }
        println!("{name}: peak {peak:.2} for noise peaking at 1.5");
        assert!(peak < 20.0, "{name}: peak {peak}");
    }
}

#[test]
fn add_and_finish_never_allocate() {
    let mut rooms = presets().map(|(_, s)| Room::new(s));
    let mut seed = 99;
    let mut x = [0.0f32; BLOCK];
    let mut l = [0.0f32; BLOCK];
    let mut r = [0.0f32; BLOCK];
    COUNTING.with(|c| c.set(true));
    for i in 0..3000 {
        for s in &mut x {
            *s = noise(&mut seed);
        }
        for room in &mut rooms {
            l.fill(0.0);
            r.fill(0.0);
            room.add(
                &x,
                (i % 21) as f32 / 10.0 - 1.0,
                (i % 5) as f32 / 4.0,
                &mut l,
                &mut r,
            );
            room.add(&x, 0.2, 0.9, &mut l, &mut r);
            room.finish(&mut l, &mut r);
        }
    }
    COUNTING.with(|c| c.set(false));
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
}
