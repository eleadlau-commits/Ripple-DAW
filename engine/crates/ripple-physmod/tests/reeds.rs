//! The reed family behaves like one: in tune across each instrument's range and dynamics, on its
//! fundamental (no jumping the octave), breath that maps to a real dynamic range with the tone
//! brightening, tongued notes as loud as held ones, growl that beats the sound at the hum's rate,
//! never blowing up, and processing that never touches the allocator.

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
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

/// Brightness: the RMS frequency of the spectrum, from the slope's RMS against the signal's.
fn brightness(x: &[f32]) -> f32 {
    let slope: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
    rms(&slope) / rms(x) * SAMPLE_RATE / std::f32::consts::TAU
}

fn blow(pitch_hz: f32, pressure: f32) -> Breath {
    Breath {
        pitch_hz,
        pressure,
        ..Default::default()
    }
}

#[derive(Clone, Copy)]
enum Which {
    Oboe,
    Sax,
}

fn render(w: Which, seconds: f32, at: impl Fn(f32) -> Breath) -> Vec<f32> {
    match w {
        Which::Oboe => Oboe::default().render(seconds, at),
        Which::Sax => Sax::default().render(seconds, at),
    }
}

/// Every few semitones of the range, soft and loud: within 10 cents, periodic, and on the
/// fundamental (its second harmonic not far above its first, as when a reed jumps the octave).
fn in_tune(w: Which, lowest: f32, semitones: usize) {
    for step in (0..=semitones).step_by(5) {
        let hz = lowest * 2f32.powf(step as f32 / 12.0);
        for pressure in [0.3, 1.0] {
            let out = render(w, 0.6, |_| blow(hz, pressure));
            let tail = &out[14_400..];
            let (f, periodic) = pitch(tail, hz);
            let cents = 1200.0 * (f / hz).log2();
            assert!(
                cents.abs() < 10.0,
                "{hz} Hz at {pressure} plays {f} Hz ({cents} cents)"
            );
            assert!(
                periodic > 0.95,
                "{hz} Hz at {pressure}: periodicity {periodic}"
            );
            let octave = db(level_at(tail, 2.0 * f) / level_at(tail, f));
            assert!(
                octave < 6.0,
                "{hz} Hz at {pressure}: 2nd harmonic {octave} dB over 1st"
            );
        }
    }
}

#[test]
fn oboe_plays_in_tune_across_its_range() {
    // B flat 3 to F6.
    in_tune(Which::Oboe, 233.08, 31);
}

#[test]
fn sax_plays_in_tune_across_its_range() {
    // Concert D flat 3 to A5.
    in_tune(Which::Sax, 138.59, 32);
}

/// From pianissimo (breath 0.1) to fortissimo (1) at least 15 dB louder and brighter.
fn breath_is_dynamics(w: Which, hz: f32) {
    let soft = render(w, 0.6, |_| blow(hz, 0.1));
    let loud = render(w, 0.6, |_| blow(hz, 1.0));
    let (s, l) = (&soft[14_400..], &loud[14_400..]);
    let range = db(rms(l) / rms(s));
    assert!(range > 15.0, "{hz} Hz: only {range} dB from pp to ff");
    assert!(range < 30.0, "{hz} Hz: {range} dB from pp to ff");
    let (bs, bl) = (brightness(s), brightness(l));
    assert!(
        bl > 1.15 * bs,
        "{hz} Hz: brightness {bs} Hz soft, {bl} Hz loud"
    );
    // And the soft note still plays its note.
    let (_, periodic) = pitch(s, hz);
    assert!(periodic > 0.9, "{hz} Hz pp: periodicity {periodic}");
}

#[test]
fn breath_maps_to_a_real_dynamic_range() {
    breath_is_dynamics(Which::Oboe, 440.0);
    breath_is_dynamics(Which::Oboe, 293.66);
    breath_is_dynamics(Which::Sax, 207.65);
    breath_is_dynamics(Which::Sax, 523.25);
}

#[test]
fn swell_grows_steadily() {
    // Breath rising from 0.1 to 1 over two seconds: louder every quarter second.
    let out = render(Which::Oboe, 2.2, |t| {
        blow(440.0, 0.1 + 0.9 * (t / 2.0).min(1.0))
    });
    let levels: Vec<f32> = (1..8)
        .map(|i| rms(&out[i * 12_000..i * 12_000 + 4_800]))
        .collect();
    for w in levels.windows(2) {
        assert!(w[1] > w[0], "{levels:?}");
    }
}

#[test]
fn tongued_notes_are_as_loud_as_held_ones() {
    for w in [Which::Oboe, Which::Sax] {
        let held = render(w, 1.0, |_| blow(392.0, 0.6));
        // Tongued: 150 ms notes with 30 ms gaps.
        let tongued = render(w, 1.0, |t| {
            blow(392.0, if t % 0.18 < 0.15 { 0.6 } else { 0.0 })
        });
        let held_level = rms(&held[24_000..]);
        // The middle of a later tongued note (from 0.40 s to 0.48 s).
        let note_level = rms(&tongued[19_200..23_040]);
        let diff = db(note_level / held_level);
        assert!(diff.abs() < 2.0, "tongued notes {diff} dB from held");
    }
}

#[test]
fn growl_beats_the_sound_at_the_hum() {
    let hum = 45.0;
    let out = render(Which::Sax, 1.2, |_| Breath {
        growl_hz: hum,
        growl: 1.0,
        ..blow(220.0, 0.7)
    });
    let plain = render(Which::Sax, 1.2, |_| blow(220.0, 0.7));
    // The envelope, one period of the note wide, every 2 ms.
    let envelope = |x: &[f32]| -> Vec<f32> {
        let w = (SAMPLE_RATE / 220.0) as usize;
        x[24_000..]
            .windows(w)
            .step_by(96)
            .map(rms)
            .collect::<Vec<f32>>()
    };
    let depth = |e: &[f32]| {
        let mean = e.iter().sum::<f32>() / e.len() as f32;
        rms(&e.iter().map(|v| v - mean).collect::<Vec<f32>>()) / mean
    };
    let (g, p) = (envelope(&out), envelope(&plain));
    assert!(depth(&g) > 0.08, "growl depth {}", depth(&g));
    assert!(depth(&p) < 0.02, "plain depth {}", depth(&p));
    // The envelope's strongest beat is at the hum's rate.
    let rate = SAMPLE_RATE / 96.0;
    let level = |hz: f32| {
        let mean = g.iter().sum::<f32>() / g.len() as f32;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in g.iter().enumerate() {
            let ph = std::f32::consts::TAU * hz * i as f32 / rate;
            re += (v - mean) * ph.cos();
            im += (v - mean) * ph.sin();
        }
        (re * re + im * im).sqrt()
    };
    let at_hum = level(hum);
    for other in [20.0, 30.0, 65.0, 80.0] {
        assert!(
            at_hum > 2.0 * level(other),
            "beat at {other} Hz rivals the hum"
        );
    }
}

#[test]
fn never_blows_up() {
    let mut seed = 11u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    let breaths: Vec<Breath> = (0..30)
        .map(|_| Breath {
            pitch_hz: 120.0 + 2000.0 * next(),
            pressure: 1.3 * next() - 0.1,
            vibrato_hz: 10.0 * next(),
            vibrato_depth: 0.3 * next(),
            growl_hz: 100.0 * next(),
            growl: 1.2 * next(),
        })
        .collect();
    for w in [Which::Oboe, Which::Sax] {
        let out = render(w, 3.0, |t| breaths[((t * 10.0) as usize).min(29)]);
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 100.0));
    }
}

#[test]
fn process_never_allocates() {
    let mut oboe = Oboe::default();
    let mut sax = Sax::default();
    let mut out = [0.0f32; BLOCK];
    COUNTING.with(|c| c.set(true));
    for i in 0..1500 {
        let b = Breath {
            pitch_hz: 140.0 + (i % 40) as f32 * 30.0,
            pressure: (i % 13) as f32 / 12.0,
            vibrato_hz: 5.0,
            vibrato_depth: 0.05,
            growl_hz: 40.0,
            growl: if i % 200 < 100 { 1.0 } else { 0.0 },
        };
        oboe.process(&b, &mut out);
        sax.process(&b, &mut out);
    }
    COUNTING.with(|c| c.set(false));
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
}
