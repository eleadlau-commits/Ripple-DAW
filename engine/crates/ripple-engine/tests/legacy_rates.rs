//! Effects rounds two to four (the legacy kinds, now one file each in `src/kinds/`) at other
//! sample rates than the standard 48 kHz: made through the registry with the rate in their
//! context, each sounds as it does at 48 kHz (its level, its times in seconds, its pitches in
//! Hz), stays finite and bounded, and rings on for the same time.

use ripple_engine::chain::{kind, Ctx, MakeCtx, Unit};
use ripple_engine::effects::Clock;
use ripple_engine::external::Io;
use ripple_engine::hybrid::{HybridMemory, HybridSettings, IrKey};
use ripple_engine::kinds::{self, echo, grain_delay, resonators, shifter, spectral_resonator};
use ripple_engine::routing::SIDECHAINS;
use ripple_engine::{bench, SAMPLE_RATE};

const RATES: [f32; 2] = [44_100.0, 96_000.0];
const STANDARD: f32 = SAMPLE_RATE as f32;

/// Every ported kind, on, with settings that make it do something.
fn rows() -> Vec<(&'static str, u16, Vec<f32>)> {
    let mut rows: Vec<(&'static str, u16, Vec<f32>)> = vec![
        (
            "echo",
            echo::CODE,
            echo::echo_floats(&echo::EchoSettings {
                on: true,
                sync: false,
                feedback: 0.6,
                reverb: 0.4,
                ..Default::default()
            })
            .to_vec(),
        ),
        (
            "drumBuss",
            kinds::drum_buss::CODE,
            kinds::drum_buss::drum_buss_floats(&kinds::drum_buss::DrumBussSettings {
                on: true,
                drive: 0.6,
                crunch: 0.5,
                transients: 0.5,
                boom: 0.6,
                damp: 8000.0,
                ..Default::default()
            })
            .to_vec(),
        ),
        (
            "roar",
            kinds::roar::CODE,
            kinds::roar::roar_floats(&kinds::roar::RoarSettings {
                on: true,
                routing: kinds::roar::Routing::Serial,
                fb_amount: 0.4,
                comp: 0.5,
                ..Default::default()
            })
            .to_vec(),
        ),
        (
            "shifter",
            shifter::CODE,
            shifter::shifter_floats(&shifter::ShifterSettings {
                on: true,
                ..Default::default()
            })
            .to_vec(),
        ),
        (
            "vocoder",
            kinds::vocoder::CODE,
            kinds::vocoder::vocoder_floats(
                &kinds::vocoder::VocoderSettings {
                    on: true,
                    carrier: kinds::vocoder::Carrier::Saw,
                    unvoiced: 0.3,
                    ..Default::default()
                },
                None,
            )
            .to_vec(),
        ),
        (
            "hybrid",
            kinds::hybrid::CODE,
            kinds::hybrid::hybrid_floats(&HybridSettings {
                on: true,
                decay: 1.5,
                blend: 0.0,
                mix: 0.5,
                ..Default::default()
            })
            .to_vec(),
        ),
    ];
    rows.extend(
        bench::fx3_rows()
            .into_iter()
            .filter(|r| r.1 != kinds::auto_pan::CODE),
    );
    rows.extend(
        bench::fx4_rows()
            .into_iter()
            .filter(|r| r.1 <= kinds::tuner::CODE),
    );
    rows.push(("tuner", kinds::tuner::CODE, vec![1.0, 2.0]));
    rows
}

/// A unit of kind `code` at sample rate `fs`, with these numbers (and a Hybrid Reverb's
/// response made at the rate).
fn unit(code: u16, v: &[f32], fs: f32) -> Box<dyn Unit> {
    let k = kind(code).unwrap();
    let mut u = (k.make)(&MakeCtx {
        max_block: 256,
        lookahead: false,
        sample_rate: fs,
    });
    u.set(v);
    if code == kinds::hybrid::CODE {
        let s = HybridSettings::from_floats(v).unwrap();
        assert!(u
            .give(Box::new(HybridMemory::new_at(&IrKey::of(&s), 0, fs)))
            .is_none());
    }
    u
}

/// 120 bpm at sample rate `fs`, stopped.
fn clock(fs: f32) -> Clock {
    Clock {
        playing: false,
        quarters: 0.0,
        frames_per_beat: fs as f64 * 0.5,
    }
}

/// `l` and `r` through `u` in blocks of 128.
fn run(u: &mut dyn Unit, fs: f32, l: &mut [f32], r: &mut [f32]) {
    let ctx = Ctx {
        clock: clock(fs),
        keys: [None; SIDECHAINS],
        lookahead: false,
        cpu: None,
        io: Io::NONE,
        sample_rate: fs,
    };
    for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
        u.process(bl, br, &ctx);
    }
}

/// `seconds` of a test sound at rate `fs`: 24 sines spread evenly in octaves from 100 Hz to
/// 10 kHz (broadband, but the same band at every rate) and a click every quarter second.
fn sound(fs: f32, seconds: f32) -> Vec<f32> {
    let n = (seconds * fs) as usize;
    let quarter = (0.25 * fs) as usize;
    let tones: Vec<(f32, f32)> = (0..24)
        .map(|k| {
            let hz = 100.0 * 100f32.powf(k as f32 / 23.0);
            (std::f32::consts::TAU * hz / fs, k as f32 * 2.399)
        })
        .collect();
    (0..n)
        .map(|i| {
            let tone: f32 = tones
                .iter()
                .map(|&(w, p)| 0.05 * (w * i as f32 + p).sin())
                .sum();
            let k = i % quarter;
            let click = if (k as f32) < 0.004 * fs {
                0.5 * (-(k as f32) / (0.001 * fs)).exp()
            } else {
                0.0
            };
            tone + click
        })
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// The frequency of `x` at rate `fs`, from its upward zero crossings.
fn freq_of(x: &[f32], fs: f32) -> f32 {
    let ups = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f32 * fs / x.len() as f32
}

#[test]
fn every_ported_kind_sounds_at_other_rates_as_it_does_at_48k() {
    let rows = rows();
    assert_eq!(rows.len(), 19, "every kind of effects rounds two to four");
    for (name, code, v) in rows {
        let level = |fs: f32| {
            let mut u = unit(code, &v, fs);
            let mut l = sound(fs, 2.0);
            let mut r: Vec<f32> = l.iter().map(|x| -0.5 * x).collect();
            run(&mut *u, fs, &mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 20.0),
                "{name} at {fs}"
            );
            // The second second: past any start-up and latency.
            let half = l.len() / 2;
            (
                rms(&l[half..]),
                rms(&r[half..]),
                u.tail(fs as f64 * 0.5) as f32 / fs,
            )
        };
        let (l0, r0, tail0) = level(STANDARD);
        for fs in RATES {
            let (l1, r1, tail1) = level(fs);
            let db = |a: f32, b: f32| 20.0 * (a.max(1e-6) / b.max(1e-6)).log10();
            assert!(db(l1, l0).abs() < 2.0, "{name} at {fs}: left {l1} vs {l0}");
            assert!(db(r1, r0).abs() < 2.0, "{name} at {fs}: right {r1} vs {r0}");
            // It rings on for the same time (to a block or so).
            assert!(
                (tail1 - tail0).abs() <= 0.01 + 0.02 * tail0,
                "{name} at {fs}: tail {tail1} s vs {tail0} s"
            );
        }
    }
}

#[test]
fn echoes_and_grains_come_back_after_the_same_time() {
    for fs in [44_100.0, STANDARD, 96_000.0] {
        // Echo: 250 ms, no wow or flutter, one repeat.
        let v = echo::echo_floats(&echo::EchoSettings {
            on: true,
            sync: false,
            ms_l: 250.0,
            wow: 0.0,
            flutter: 0.0,
            hp: 20.0,
            lp: 20_000.0,
            res: 0.0,
            feedback: 0.0,
            mix: 1.0,
            ..Default::default()
        });
        let mut u = unit(echo::CODE, &v, fs);
        let n = (0.5 * fs) as usize;
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        l[0] = 0.5;
        r[0] = 0.5;
        run(&mut *u, fs, &mut l, &mut r);
        let at = l
            .iter()
            .enumerate()
            .fold(
                (0, 0.0f32),
                |b, (i, x)| if x.abs() > b.1 { (i, x.abs()) } else { b },
            )
            .0;
        assert!((at as f32 - 0.25 * fs).abs() <= 2.0, "echo at {fs}: {at}");
        // Grain Delay, unpitched: a click 50 ms later.
        let v = grain_delay::GrainDelaySettings {
            on: true,
            ms: 50.0,
            spray: 0.0,
            feedback: 0.0,
            mix: 1.0,
            freq: 40.0,
            ..Default::default()
        }
        .to_floats();
        let mut u = unit(grain_delay::CODE, &v, fs);
        let n = fs as usize;
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        let click = n / 2;
        l[click] = 1.0;
        r[click] = 1.0;
        run(&mut *u, fs, &mut l, &mut r);
        let at = l
            .iter()
            .enumerate()
            .fold(
                (0, 0.0f32),
                |b, (i, x)| if x.abs() > b.1 { (i, x.abs()) } else { b },
            )
            .0;
        let late = (at - click) as f32 / fs;
        assert!((late - 0.05).abs() < 0.001, "grain delay at {fs}: {late} s");
    }
}

#[test]
fn pitches_stay_in_hz_at_other_rates() {
    for fs in [44_100.0, STANDARD, 96_000.0] {
        let n = fs as usize;
        let sine = |hz: f32| -> Vec<f32> {
            (0..n)
                .map(|i| 0.3 * (std::f32::consts::TAU * hz * i as f32 / fs).sin())
                .collect()
        };
        // Shifter: an octave up.
        let v = shifter::shifter_floats(&shifter::ShifterSettings {
            on: true,
            semis: 12.0,
            mix: 1.0,
            ..Default::default()
        });
        let mut u = unit(shifter::CODE, &v, fs);
        let (mut l, mut r) = (sine(220.0), sine(220.0));
        run(&mut *u, fs, &mut l, &mut r);
        let f = freq_of(&l[n / 4..], fs);
        assert!((f / 440.0 - 1.0).abs() < 0.03, "shifter at {fs}: {f} Hz");
        // Resonators: one, at A3, rung by a click.
        let mut s = resonators::ResonatorsSettings {
            on: true,
            note: 57.0,
            mix: 1.0,
            decay: 0.8,
            ..Default::default()
        };
        s.on_r = [true, false, false, false, false];
        let mut u = unit(resonators::CODE, &s.to_floats(), fs);
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        l[0] = 1.0;
        r[0] = 1.0;
        run(&mut *u, fs, &mut l, &mut r);
        let (f, _) = kinds::tuner::pitch_of_at(&l[n / 10..n / 10 + 4096], fs).expect("a pitch");
        assert!((f / 220.0 - 1.0).abs() < 0.02, "resonators at {fs}: {f} Hz");
        // Spectral Resonator: rings at its pitch (A3, one partial).
        let v = spectral_resonator::SpectralResonatorSettings {
            on: true,
            pitch: 57.0,
            harmonics: 1.0,
            mix: 1.0,
            ..Default::default()
        }
        .to_floats();
        let mut u = unit(spectral_resonator::CODE, &v, fs);
        let noise = {
            let mut x = 0x1234_5678u32;
            (0..n)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    (x as f32 / u32::MAX as f32) - 0.5
                })
                .collect::<Vec<f32>>()
        };
        let (mut l, mut r) = (noise.clone(), noise);
        run(&mut *u, fs, &mut l, &mut r);
        let f = freq_of(&l[n / 2..], fs);
        assert!(
            (f / 220.0 - 1.0).abs() < 0.03,
            "spectral resonator at {fs}: {f} Hz"
        );
        // The Tuner's pitch finder, on frames at this rate.
        let x = sine(110.0);
        let (f, _) = kinds::tuner::pitch_of_at(&x[..4096], fs).expect("a pitch");
        assert!(
            (1200.0 * (f / 110.0).log2()).abs() < 5.0,
            "tuner at {fs}: {f} Hz"
        );
    }
}

#[test]
fn erosion_holds_the_sound_back_the_same_time() {
    let v = kinds::erosion::ErosionSettings {
        on: true,
        ..Default::default()
    }
    .to_floats();
    for fs in [44_100.0, STANDARD, 96_000.0] {
        let u = unit(kinds::erosion::CODE, &v, fs);
        let want = (4.0 * fs / STANDARD).round() as usize;
        assert_eq!(u.latency(), want, "{fs}");
    }
}

/// Counts the allocator calls a thread makes while it is watching (other tests' threads,
/// which run alongside, aren't counted).
struct Counting;

thread_local! {
    static WATCHING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn note_call() {
    // `try_with`: the allocator may be called while thread-locals are torn down.
    let _ = WATCHING.try_with(|w| {
        if w.get() {
            let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        }
    });
}

unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        note_call();
        unsafe { std::alloc::System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        note_call();
        unsafe { std::alloc::System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, n: usize) -> *mut u8 {
        note_call();
        unsafe { std::alloc::System.realloc(p, l, n) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn every_ported_kind_plays_at_other_rates_without_allocating() {
    for (name, code, v) in rows() {
        for fs in RATES {
            let mut u = unit(code, &v, fs);
            let mut l = sound(fs, 1.0);
            let mut r = l.clone();
            WATCHING.with(|w| w.set(true));
            CALLS.with(|c| c.set(0));
            run(&mut *u, fs, &mut l, &mut r);
            u.set(&v);
            WATCHING.with(|w| w.set(false));
            let calls = CALLS.with(|c| c.get());
            assert_eq!(calls, 0, "{name} at {fs}: {calls} allocator calls");
        }
    }
}
