//! Sample-voice cost per voice-frame: cargo run --release --example samplerbench
use ripple_engine::sampler::*;
use ripple_engine::Sample;
use std::sync::Arc;
use std::time::Instant;

fn sample(n: usize) -> Arc<Sample> {
    let mut x: u32 = 0x2545_f491;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32) * 0.2 - 0.1
    };
    let l: Vec<f32> = (0..n).map(|_| noise()).collect();
    let r: Vec<f32> = (0..n).map(|_| noise()).collect();
    Arc::new(Sample::new(l, r))
}

fn run(name: &str, filter: FilterKind, notes: &[u8], sustain: f32) -> f64 {
    let mut best = f64::MAX;
    let s = sample(48_000 * 20);
    for _ in 0..7 {
        let mut sm = Sampler::default();
        let defaults = SamplerSettings::default();
        let st = SamplerSettings {
            filter,
            filter_env: 2.0,
            amp: ripple_engine::synth::Adsr {
                sustain,
                decay_ms: 5000.0,
                ..defaults.amp
            },
            ..defaults
        };
        sm.set(&st);
        sm.set_sample(Some(s.clone()));
        for &n in notes {
            sm.note_on(n, 0.8);
        }
        let (mut l, mut r) = (vec![0.0f32; 128], vec![0.0f32; 128]);
        // warm into the steady stage
        for _ in 0..50 {
            sm.process(&mut l, &mut r);
        }
        let blocks = 2000;
        let t = Instant::now();
        for _ in 0..blocks {
            l.fill(0.0);
            r.fill(0.0);
            sm.process(&mut l, &mut r);
        }
        let ns = t.elapsed().as_nanos() as f64 / (blocks * 128 * notes.len()) as f64;
        std::hint::black_box(&l);
        best = best.min(ns);
    }
    println!("{name:50} {best:6.2} ns per voice-frame");
    best
}

fn drums(name: &str, tune: impl Fn(usize) -> f32) -> f64 {
    let mut best = f64::MAX;
    let s = sample(48_000 * 20);
    for _ in 0..7 {
        let mut d = DrumRack::default();
        for p in 0..PADS {
            d.set_pad(
                p,
                &PadSettings {
                    tune: tune(p),
                    ..Default::default()
                },
            );
            let _ = d.set_sample(p, Some(s.clone()));
            d.note_on(FIRST_PAD + p as u8, 0.8);
        }
        let (mut l, mut r) = (vec![0.0f32; 128], vec![0.0f32; 128]);
        for _ in 0..50 {
            d.process(&mut l, &mut r);
        }
        let blocks = 2000;
        let t = Instant::now();
        for _ in 0..blocks {
            l.fill(0.0);
            r.fill(0.0);
            d.process(&mut l, &mut r);
        }
        let ns = t.elapsed().as_nanos() as f64 / (blocks * 128 * PADS) as f64;
        std::hint::black_box(&l);
        best = best.min(ns);
    }
    println!("{name:50} {best:6.2} ns per voice-frame");
    best
}

fn main() {
    drums("drum rack, 16 pads untuned (rate 1)", |_| 0.0);
    drums("drum rack, 16 pads tuned (bench: half-semitones)", |p| {
        (p as f32 - 8.0) * 0.5
    });
    let tuned: Vec<u8> = (0..16).map(|i| 50 + i as u8).collect();
    run("16 voices, pitched, sustain", FilterKind::Off, &tuned, 1.0);
    run(
        "16 voices, pitched, decaying env",
        FilterKind::Off,
        &tuned,
        0.5,
    );
    run(
        "16 voices, pitched, low-pass + filter env",
        FilterKind::LowPass,
        &tuned,
        1.0,
    );
}
