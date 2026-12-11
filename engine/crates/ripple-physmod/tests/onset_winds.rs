//! Wind onsets behave like a player's: every note starts (tongued, soft, breathed or slurred),
//! settles in tune within 150 ms, starts with air before the tone, differs a little from the
//! last, a slur carries on rather than restarting, the inhale between phrases is there but
//! quiet, nothing blows up, and playing with the mouth never touches the allocator.

use ripple_physmod::breath::{Articulation, Line, Mouth, Written};
use ripple_physmod::flute::{self, Flute};
use ripple_physmod::reed::Breath;
use ripple_physmod::{Oboe, Sax, BLOCK, SAMPLE_RATE};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

struct Counting;

// Counted on the counting test's own thread only: the other tests allocate alongside it.
thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
static CALLS: AtomicU64 = AtomicU64::new(0);

fn count() {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        CALLS.fetch_add(1, Ordering::Relaxed);
    }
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

/// The pitch (Hz, interpolated between lags) and how periodic `x` is (1 = perfectly), searching
/// near `f0`, as `tests/behaviour.rs` measures it.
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

/// How periodic a short `x` is at `f0`: the normalised autocorrelation at one period.
fn periodicity(x: &[f32], f0: f32) -> f32 {
    let lag = (SAMPLE_RATE / f0).round() as usize;
    let (a, b) = (&x[..x.len() - lag], &x[lag..]);
    let ab: f32 = a.iter().zip(b).map(|(p, q)| p * q).sum();
    let aa: f32 = a.iter().map(|p| p * p).sum();
    let bb: f32 = b.iter().map(|q| q * q).sum();
    ab / (aa * bb).sqrt().max(1e-20)
}

/// The level of `x` at `hz` (a single-bin Fourier transform).
fn level_at(x: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0.0f32, 0.0f32);
    for (i, v) in x.iter().enumerate() {
        let ph = std::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE;
        re += v * ph.cos();
        im += v * ph.sin();
    }
    (re * re + im * im).sqrt()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn s(t: f32) -> usize {
    (t * SAMPLE_RATE) as usize
}

#[derive(Clone, Copy, Debug)]
enum Which {
    Oboe,
    Sax,
    Flute,
}

/// Each articulation twice, on notes of 0.5 s with a breath's rest between, then two slurred
/// pairs: `(hz, written)`.
fn study(hz: f32) -> (Vec<f32>, Vec<Written>) {
    use Articulation::*;
    let arts = [
        Hard, Hard, Soft, Soft, Breath, Breath, Hard, Slur, Soft, Slur,
    ];
    let (mut t, mut pitches, mut notes) = (0.5, Vec::new(), Vec::new());
    for (i, &art) in arts.iter().enumerate() {
        let slurred_into = arts.get(i + 1) == Some(&Slur);
        pitches.push(
            hz * if art == Slur {
                2f32.powf(2.0 / 12.0)
            } else {
                1.0
            },
        );
        notes.push(Written {
            start: t,
            len: 0.5,
            level: 0.6,
            art,
        });
        t += if slurred_into { 0.5 } else { 0.85 };
    }
    (pitches, notes)
}

fn render(w: Which, hz: f32, seed: u64) -> (Vec<f32>, Vec<f32>, Vec<Written>) {
    let (pitches, notes) = study(hz);
    let line = Line::new(&notes, seed);
    let secs = notes.last().map_or(0.0, |n| n.start + n.len) + 0.5;
    let reed = |t: f32| {
        let b = line.at(t);
        let hz = b.note.map_or(hz, |k| pitches[k]) * (b.cents / 1200.0).exp2();
        let breath = Breath {
            pitch_hz: hz,
            pressure: b.pressure,
            ..Default::default()
        };
        (breath, b.mouth)
    };
    let out = match w {
        Which::Oboe => Oboe::default().render_with(secs, reed),
        Which::Sax => Sax::default().render_with(secs, reed),
        Which::Flute => Flute::default().render_with(secs, |t| {
            let (b, m) = reed(t);
            let f = flute::Breath {
                pitch_hz: b.pitch_hz,
                pressure: b.pressure,
                jet_ratio: 0.5 * (0.6f32 / 0.5).powf(0.3),
                ..Default::default()
            };
            (f, m)
        }),
    };
    (out, pitches, notes)
}

/// Every note in every articulation speaks, at a level within 6 dB of the others, and is in
/// tune (10 cents) from 150 ms on; tongued and breathed starts are less periodic in their first
/// 20 ms than once settled (air before the tone).
fn speaks_in_tune(w: Which, pitches: &[f32]) {
    for &hz in pitches {
        for seed in [1, 2] {
            let (out, f, notes) = render(w, hz, seed);
            let mut levels = Vec::new();
            for (k, n) in notes.iter().enumerate() {
                let steady = &out[s(n.start + 0.15)..s(n.start + n.len - 0.06)];
                levels.push(db(rms(steady)));
                // On its fundamental: the second harmonic not far over the first, in 25 ms
                // windows (as when a reed jumps the octave).
                let (mut h1, mut h2) = (0.0, 0.0);
                for w in steady.as_chunks::<1200>().0 {
                    h1 += level_at(w, f[k]);
                    h2 += level_at(w, 2.0 * f[k]);
                }
                let (got, periodic) = pitch(steady, f[k]);
                let cents = 1200.0 * (got / f[k]).log2();
                let what = format!("{w:?} {hz} Hz seed {seed} note {k} ({:?})", n.art);
                assert!(cents.abs() < 10.0, "{what}: {cents} cents");
                assert!(periodic > 0.8, "{what}: periodicity {periodic}");
                let octave = db(h2 / h1);
                assert!(
                    octave < 6.0,
                    "{what}: 2nd harmonic {octave} dB over the 1st"
                );
                if n.art != Articulation::Slur {
                    let first = &out[s(n.start)..s(n.start + 0.02)];
                    let later = &out[s(n.start + 0.2)..s(n.start + 0.22)];
                    let (a, b) = (periodicity(first, got), periodicity(later, got));
                    assert!(a < b, "{what}: first 20 ms periodicity {a} vs {b} settled");
                }
            }
            let top = levels.iter().cloned().fold(f32::MIN, f32::max);
            for (k, l) in levels.iter().enumerate() {
                assert!(
                    *l > top - 6.0,
                    "{w:?} {hz} Hz seed {seed}: note {k} at {l} dB, loudest {top}"
                );
            }
        }
    }
}

#[test]
fn oboe_speaks_in_tune_every_way() {
    speaks_in_tune(Which::Oboe, &[247.0, 440.0, 880.0, 1250.0]);
}

#[test]
fn sax_speaks_in_tune_every_way() {
    speaks_in_tune(Which::Sax, &[150.0, 262.0, 440.0, 660.0]);
}

#[test]
fn flute_speaks_in_tune_every_way() {
    speaks_in_tune(Which::Flute, &[300.0, 587.0, 880.0, 1500.0]);
}

/// The level of each note's first 40 ms against its settled level, dB.
fn attack_shapes(w: Which, hz: f32, seed: u64) -> Vec<f32> {
    let (out, _, notes) = render(w, hz, seed);
    notes
        .iter()
        .map(|n| {
            let first = rms(&out[s(n.start)..s(n.start + 0.04)]);
            db(first / rms(&out[s(n.start + 0.15)..s(n.start + 0.4)]))
        })
        .collect()
}

#[test]
fn no_two_attacks_alike() {
    for w in [Which::Oboe, Which::Sax, Which::Flute] {
        let a = attack_shapes(w, 440.0, 5);
        // The same articulation twice (notes 0 and 1, 2 and 3, 4 and 5) never starts the same.
        for k in [0, 2, 4] {
            assert!((a[k] - a[k + 1]).abs() > 0.05, "{w:?} notes {k}: {a:?}");
        }
        // Breath attacks grow more slowly than hard ones.
        assert!(a[4].min(a[5]) < a[0].max(a[1]), "{w:?}: {a:?}");
        // And a different player (seed) plays them differently again.
        assert_ne!(a, attack_shapes(w, 440.0, 6));
    }
}

#[test]
fn a_slur_carries_on() {
    for w in [Which::Oboe, Which::Sax, Which::Flute] {
        let (out, _, notes) = render(w, 440.0, 3);
        for k in [7, 9] {
            let at = notes[k].start;
            let held = rms(&out[s(at - 0.1)..s(at - 0.02)]);
            // 4 ms frames through the change never drop 10 dB (a restart drops to silence).
            let low = (0..20)
                .map(|i| rms(&out[s(at - 0.02 + i as f32 * 0.004)..s(at + i as f32 * 0.004)]))
                .fold(f32::MAX, f32::min);
            assert!(
                db(low / held) > -10.0,
                "{w:?} slur {k}: {} dB",
                db(low / held)
            );
        }
    }
}

#[test]
fn inhale_between_phrases_is_quiet_but_there() {
    for w in [Which::Oboe, Which::Sax, Which::Flute] {
        // Two phrases with a rest long enough to breathe.
        let notes = [
            Written {
                start: 0.6,
                len: 0.6,
                level: 0.6,
                art: Articulation::Hard,
            },
            Written {
                start: 2.2,
                len: 0.6,
                level: 0.6,
                art: Articulation::Hard,
            },
        ];
        let line = Line::new(&notes, 9);
        let at = |t: f32| {
            let b = line.at(t);
            (
                Breath {
                    pitch_hz: 440.0,
                    pressure: b.pressure,
                    ..Default::default()
                },
                b.mouth,
            )
        };
        let out = match w {
            Which::Oboe => Oboe::default().render_with(3.0, at),
            Which::Sax => Sax::default().render_with(3.0, at),
            Which::Flute => Flute::default().render_with(3.0, |t| {
                let (b, m) = at(t);
                (
                    flute::Breath {
                        pitch_hz: 880.0,
                        pressure: b.pressure,
                        ..Default::default()
                    },
                    m,
                )
            }),
        };
        let note = rms(&out[s(0.8)..s(1.1)]);
        // Where the line breathes in.
        let (a, b) = (0..)
            .map(|k| 1.2 + k as f32 * 0.005)
            .take_while(|&t| t < 2.2)
            .filter(|&t| line.at(t).mouth.inhale > 0.3)
            .fold((f32::MAX, 0f32), |(a, b), t| (a.min(t), b.max(t)));
        assert!(b > a, "{w:?}: no inhale");
        let inhale = db(rms(&out[s(a)..s(b)]) / note);
        assert!(
            (-50.0..-20.0).contains(&inhale),
            "{w:?}: inhale at {inhale} dB"
        );
    }
}

/// A small deterministic generator for the fuzz.
fn lcg(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    (*state >> 40) as f32 / (1u64 << 24) as f32
}

/// Random breaths and mouths each block: bounded, finite. Returns the mouths and breaths used.
fn fuzz(seed: u64, blocks: usize) -> Vec<(Breath, Mouth)> {
    let mut st = seed;
    (0..blocks)
        .map(|_| {
            let b = Breath {
                pitch_hz: 130.0 + 1500.0 * lcg(&mut st),
                pressure: 1.3 * lcg(&mut st),
                vibrato_hz: 7.0 * lcg(&mut st),
                vibrato_depth: 0.2 * lcg(&mut st),
                growl_hz: 30.0 + 50.0 * lcg(&mut st),
                growl: lcg(&mut st),
            };
            let m = Mouth {
                tongue: if lcg(&mut st) < 0.3 { 1.0 } else { 0.0 },
                hardness: lcg(&mut st),
                inhale: lcg(&mut st),
            };
            (b, m)
        })
        .collect()
}

fn as_flute(b: &Breath) -> flute::Breath {
    flute::Breath {
        pitch_hz: b.pitch_hz.max(250.0),
        pressure: 2.0 * b.pressure,
        jet_ratio: 0.3 + 0.3 * b.growl,
        vibrato_hz: b.vibrato_hz,
        vibrato_depth: b.vibrato_depth,
        tongue: 0.0,
    }
}

#[test]
fn never_blows_up_under_fuzzed_mouths() {
    let moves = fuzz(77, 3000);
    let (mut o, mut x, mut f) = (Oboe::default(), Sax::default(), Flute::default());
    let mut out = [0.0f32; BLOCK];
    for (b, m) in &moves {
        o.play(b, m, &mut out);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 20.0), "oboe");
        x.play(b, m, &mut out);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 20.0), "sax");
        f.play(&as_flute(b), m, &mut out);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 20.0), "flute");
    }
}

#[test]
fn playing_with_the_mouth_never_allocates() {
    let moves = fuzz(5, 2000);
    let (mut o, mut x, mut f) = (Oboe::default(), Sax::default(), Flute::default());
    let mut out = [0.0f32; BLOCK];
    COUNTING.with(|c| c.set(true));
    CALLS.store(0, Ordering::Relaxed);
    for (b, m) in &moves {
        o.play(b, m, &mut out);
        x.play(b, m, &mut out);
        f.play(&as_flute(b), m, &mut out);
    }
    COUNTING.with(|c| c.set(false));
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
}
