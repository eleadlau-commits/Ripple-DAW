//! The flute behaves like one: in tune from C4 to C7, louder and brighter the harder it is blown,
//! breathy but clearly pitched, overblows to the octave, the tongue stops and starts it, it never
//! blows up, and processing never touches the allocator.

use ripple_physmod::flute::{Breath, Flute};
use ripple_physmod::{BLOCK, SAMPLE_RATE};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

struct Counting;

thread_local! {
    // Per thread, so the other tests running alongside are not counted.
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

/// The pitch (Hz, interpolated between lags) and how periodic `x` is (1 = perfectly), searching
/// near `f0`. As in tests/behaviour.rs.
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

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// Power of each harmonic of `f0` in `x` (Hann-windowed DFT at the harmonic), up to 12 kHz.
fn harmonics(x: &[f32], f0: f32) -> Vec<f32> {
    let n = x.len();
    (1..)
        .map(|h| h as f32 * f0)
        .take_while(|&f| f < 12_000.0)
        .map(|f| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, v) in x.iter().enumerate() {
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                let ph = std::f64::consts::TAU * f as f64 * i as f64 / SAMPLE_RATE as f64;
                re += *v as f64 * w * ph.cos();
                im += *v as f64 * w * ph.sin();
            }
            (8.0 * (re * re + im * im) / (n * n) as f64) as f32
        })
        .collect()
}

/// A flautist's embouchure: the lips lengthen the jet as the breath grows, but not all the way,
/// so a loud note's jet is a little shorter for its period (0.43 of it at full breath, 0.55 at
/// a soft 0.3), which is part of what makes it brighter.
fn lips(pressure: f32) -> f32 {
    0.5 * (pressure.max(0.2) / 0.5).powf(0.3)
}

fn note(hz: f32, p: f32) -> Breath {
    Breath {
        pitch_hz: hz,
        pressure: p,
        jet_ratio: lips(p),
        ..Default::default()
    }
}

#[test]
fn plays_in_tune_from_c4_to_c7() {
    for hz in [
        261.63, 329.63, 440.0, 587.33, 880.0, 1174.66, 1760.0, 2093.0,
    ] {
        for p in [0.35, 0.6, 1.0] {
            let mut f = Flute::default();
            let out = f.render(1.0, |_| note(hz, p));
            let (got, periodic) = pitch(&out[24_000..], hz);
            let cents = 1200.0 * (got / hz).log2();
            assert!(
                cents.abs() < 8.0,
                "{hz} Hz at {p}: {got} Hz ({cents} cents)"
            );
            assert!(periodic > 0.9, "{hz} Hz at {p}: periodicity {periodic}");
        }
    }
}

#[test]
fn harder_breath_is_louder_and_brighter() {
    for hz in [261.63, 880.0, 1760.0] {
        let take = |p: f32| {
            // The tone alone: soft breath noise would fill the high harmonics' bins.
            let mut f = Flute::default();
            f.voice.spec.noise_jet = 0.0;
            // (A trace is left to start the note.)
            f.voice.spec.noise_bore = 0.002;
            let out = f.render(1.0, |_| note(hz, p));
            let s = &out[24_000..40_384];
            // The first ten harmonics: above them the breath noise counts as much as the tone.
            let h = harmonics(s, hz);
            let h = &h[..h.len().min(10)];
            // Weighted by magnitude, as a spectral centroid is.
            let mag: Vec<f32> = h.iter().map(|e| e.sqrt()).collect();
            let total: f32 = mag.iter().sum();
            let centroid: f32 = mag
                .iter()
                .enumerate()
                .map(|(i, m)| (i + 1) as f32 * m)
                .sum::<f32>()
                / total;
            (rms(s), centroid)
        };
        let (soft, soft_c) = take(0.3);
        let (loud, loud_c) = take(1.0);
        let db = 20.0 * (loud / soft).log10();
        assert!(db > 15.0, "{hz} Hz: only {db} dB from soft to loud");
        assert!(
            loud_c > 1.1 * soft_c,
            "{hz} Hz: centroid {soft_c} soft, {loud_c} loud (in harmonics)"
        );
    }
}

#[test]
fn breathy_but_pitched() {
    for hz in [261.63, 880.0] {
        let mut f = Flute::default();
        let out = f.render(1.0, |_| note(hz, 0.5));
        let s = &out[24_000..40_384];
        let harmonic: f32 = harmonics(s, hz).iter().sum();
        let total = rms(s).powi(2);
        let noise = 1.0 - harmonic / total;
        // Breath you can hear: at least 1 % of the power (−20 dB) is not in the harmonics, but
        // the note dominates.
        assert!(noise > 0.01 && noise < 0.3, "{hz} Hz: noise share {noise}");
        let (_, periodic) = pitch(&out[24_000..], hz);
        assert!(periodic > 0.9, "{hz} Hz: periodicity {periodic}");
    }
}

#[test]
fn blowing_harder_with_a_short_jet_overblows_to_the_octave() {
    for hz in [440.0, 880.0] {
        let mut f = Flute::default();
        // Hold the fundamental, blow hard, then ease off again.
        let out = f.render(4.5, |t| Breath {
            pitch_hz: hz,
            pressure: if (1.5..3.0).contains(&t) { 1.3 } else { 0.45 },
            jet_ratio: 0.34,
            ..Default::default()
        });
        let (low, _) = pitch(&out[36_000..72_000], hz);
        let (_, octave) = pitch(&out[36_000..72_000], 2.0 * hz);
        assert!((1200.0 * (low / hz).log2()).abs() < 10.0, "{hz}: {low}");
        assert!(
            octave < 0.5,
            "{hz}: fundamental, yet periodic at the octave {octave}"
        );

        let (high, octave) = pitch(&out[108_000..144_000], 2.0 * hz);
        assert!(octave > 0.9, "{hz}: did not overblow ({octave})");
        let cents = 1200.0 * (high / (2.0 * hz)).log2();
        assert!(cents.abs() < 10.0, "{hz}: octave at {high} ({cents} cents)");

        let (back, _) = pitch(&out[180_000..216_000], hz);
        let (_, octave) = pitch(&out[180_000..216_000], 2.0 * hz);
        assert!(octave < 0.5, "{hz}: stayed up ({octave})");
        assert!(
            (1200.0 * (back / hz).log2()).abs() < 10.0,
            "{hz}: back at {back}"
        );
    }
}

#[test]
fn the_tongue_stops_and_starts_the_note() {
    let mut f = Flute::default();
    let out = f.render(2.0, |t| Breath {
        tongue: if (1.0..1.2).contains(&t) { 1.0 } else { 0.0 },
        ..note(880.0, 0.6)
    });
    let playing = rms(&out[36_000..48_000]);
    let stopped = rms(&out[52_800..57_600]);
    let again = rms(&out[86_400..96_000]);
    assert!(stopped < 0.05 * playing, "{stopped} vs {playing}");
    assert!(again > 0.7 * playing, "{again} vs {playing}");
    // The release has a chiff: breath noise ahead of the tone (zero crossings well above the
    // note's own).
    let attack = &out[57_600..58_800];
    let crossings = attack
        .windows(2)
        .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
        .count() as f32
        / attack.len() as f32
        * SAMPLE_RATE
        / 2.0;
    assert!(crossings > 2.0 * 880.0, "chiff crossing rate {crossings}");
}

#[test]
fn vibrato_swells_the_breath() {
    let mut f = Flute::default();
    let out = f.render(2.0, |_| Breath {
        vibrato_hz: 5.0,
        vibrato_depth: 0.1,
        ..note(880.0, 0.6)
    });
    let levels: Vec<f32> = out[48_000..96_000].chunks(2_400).map(rms).collect();
    let (lo, hi) = levels
        .iter()
        .fold((f32::MAX, 0f32), |(a, b), &x| (a.min(x), b.max(x)));
    assert!(20.0 * (hi / lo).log10() > 1.5, "{lo} to {hi}");
}

#[test]
fn never_blows_up() {
    let mut f = Flute::default();
    let mut seed = 11u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    let breaths: Vec<Breath> = (0..60)
        .map(|_| Breath {
            pitch_hz: 100.0 + 4000.0 * next(),
            pressure: 3.0 * next() - 0.5,
            jet_ratio: 1.2 * next(),
            vibrato_hz: 10.0 * next(),
            vibrato_depth: 0.5 * next(),
            tongue: if next() < 0.3 { next() } else { 0.0 },
        })
        .collect();
    let out = f.render(12.0, |t| breaths[((t * 5.0) as usize).min(59)]);
    assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1e3));
}

#[test]
fn process_never_allocates() {
    let mut f = Flute::default();
    let mut out = [0.0f32; BLOCK];
    COUNTING.with(|c| c.set(true));
    for i in 0..3000 {
        let b = Breath {
            pitch_hz: 262.0 + (i % 37) as f32 * 50.0,
            pressure: 0.2 + (i % 11) as f32 * 0.1,
            jet_ratio: 0.3 + (i % 5) as f32 * 0.1,
            vibrato_hz: 5.0,
            vibrato_depth: 0.1,
            tongue: if i % 100 < 5 { 1.0 } else { 0.0 },
        };
        f.process(&b, &mut out);
    }
    COUNTING.with(|c| c.set(false));
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
}
