//! The room's impulse responses, and a violin phrase played in each room:
//! `cargo run --release -p ripple-physmod --example room [folder]` (default `target/physmod`).
//! Prints each preset's reverb time, its balance of direct, early and late sound, and its CPU
//! cost per block.

use ripple_physmod::bowed::Gesture;
use ripple_physmod::room::{Room, RoomSpec};
use ripple_physmod::{wav, Violin, BLOCK, SAMPLE_RATE};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::time::Instant;

/// Scales both sides together so the louder peaks at `peak`.
fn normalize_stereo(l: &mut [f32], r: &mut [f32], peak: f32) {
    let max = l.iter().chain(r.iter()).fold(0f32, |m, x| m.max(x.abs()));
    if max > 0.0 {
        for s in l.iter_mut().chain(r.iter_mut()) {
            *s *= peak / max;
        }
    }
}

fn save(dir: &std::path::Path, name: &str, l: &[f32], r: &[f32]) {
    let path = dir.join(name);
    wav::write_stereo(BufWriter::new(File::create(&path).unwrap()), l, r).unwrap();
    println!("  wrote {}", path.display());
}

/// T20 from Schroeder's backward integration, extended to 60 dB.
fn rt60(energy: &[f32]) -> f32 {
    let mut edc = vec![0.0f64; energy.len()];
    let mut acc = 0.0;
    for i in (0..energy.len()).rev() {
        acc += energy[i] as f64;
        edc[i] = acc;
    }
    let db = |i: usize| 10.0 * (edc[i] / edc[0]).log10();
    let at = |lv: f64| (0..edc.len()).find(|&i| db(i) <= lv).unwrap_or(edc.len());
    (at(-25.0) - at(-5.0)) as f32 / SAMPLE_RATE * 3.0
}

fn band(x: &[f32]) -> Vec<f32> {
    let k = |hz: f32| 1.0 - (-2.0 * std::f32::consts::PI * hz / SAMPLE_RATE).exp();
    let (kh, kl) = (k(250.0), k(2000.0));
    let (mut h1, mut h2, mut l1, mut l2) = (0.0, 0.0, 0.0, 0.0);
    x.iter()
        .map(|&s| {
            h1 += kh * (s - h1);
            let a = s - h1;
            h2 += kh * (a - h2);
            let b = a - h2;
            l1 += kl * (b - l1);
            l2 += kl * (l1 - l2);
            l2
        })
        .collect()
}

/// A slow, singing violin line with a fresh bow on each note.
fn phrase(t: f32) -> Gesture {
    const NOTES: [(f32, f32); 6] = [
        (392.0, 0.6),
        (440.0, 0.6),
        (493.88, 0.6),
        (587.33, 1.2),
        (523.25, 0.6),
        (493.88, 1.6),
    ];
    let mut start = 0.0;
    for (i, &(hz, len)) in NOTES.iter().enumerate() {
        if t < start + len {
            let local = t - start;
            let env = (local / 0.08).min(1.0) * ((len - 0.05 - local) / 0.1).clamp(0.0, 1.0);
            return Gesture {
                pitch_hz: hz,
                bow_speed: if i % 2 == 0 { 0.25 } else { -0.25 } * env,
                bow_force: 0.6 * env,
                bow_position: 0.11,
                vibrato_hz: 5.3,
                vibrato_cents: 14.0 * ((local - 0.25) / 0.3).clamp(0.0, 1.0),
                ..Default::default()
            };
        }
        start += len;
    }
    Gesture {
        pitch_hz: 493.88,
        ..Default::default()
    }
}

fn main() {
    let dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/physmod".into()),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let dry = Violin::default().render(7.5, phrase);
    for (name, spec) in [
        ("hall", RoomSpec::hall()),
        ("chamber", RoomSpec::chamber()),
        ("studio", RoomSpec::studio()),
    ] {
        println!("{name}:");
        let (mut l, mut r) = Room::new(spec).impulse_response(spec.decay_s * 1.5 + 0.3, 0.0, 0.3);
        let energy = |a: &[f32], b: &[f32]| -> Vec<f32> {
            a.iter().zip(b).map(|(x, y)| x * x + y * y).collect()
        };
        let mid = rt60(&energy(&band(&l), &band(&r)));
        let broad = rt60(&energy(&l, &r));
        // Balance: direct (first 2 ms after the first arrival), early (to 80 ms), late.
        let e = energy(&l, &r);
        let first = e.iter().position(|&v| v > 1e-6).unwrap_or(0);
        let sum = |a: usize, b: usize| e[a.min(e.len())..b.min(e.len())].iter().sum::<f32>();
        let ms = |m: f32| first + (m / 1000.0 * SAMPLE_RATE) as usize;
        let (d, er, late) = (
            sum(first, ms(2.0)),
            sum(ms(2.0), ms(80.0)),
            sum(ms(80.0), e.len()),
        );
        let db = |x: f32| 10.0 * (x / d).log10();
        println!(
            "  RT60 {mid:.2} s (250 Hz..2 kHz), {broad:.2} s broadband, spec {:.2} s",
            spec.decay_s
        );
        println!(
            "  energy vs direct: early {:+.1} dB, late {:+.1} dB",
            db(er),
            db(late)
        );
        normalize_stereo(&mut l, &mut r, 0.89);
        save(&dir, &format!("room-ir-{name}.wav"), &l, &r);

        // The violin in the room, a little left of centre, a third of the way back; timed.
        let mut room = Room::new(spec);
        let tail = (spec.decay_s * SAMPLE_RATE) as usize;
        let n = dry.len() + tail;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        let mut x = [0.0f32; BLOCK];
        let start = Instant::now();
        let mut blocks = 0;
        for (b, (lb, rb)) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)).enumerate() {
            let len = lb.len();
            x.fill(0.0);
            let from = (b * BLOCK).min(dry.len());
            let to = (from + len).min(dry.len());
            x[..to - from].copy_from_slice(&dry[from..to]);
            room.add(&x[..len], -0.25, 0.3, lb, rb);
            room.finish(lb, rb);
            blocks += 1;
        }
        let per_block = start.elapsed().as_secs_f64() / blocks as f64 * 1e6;
        let budget = BLOCK as f64 / SAMPLE_RATE as f64 * 1e6;
        println!(
            "  {per_block:.1} µs per {BLOCK}-sample block, one source ({:.1}% of a core)",
            per_block / budget * 100.0
        );
        // The shared part alone (no sources): what one room costs before its sources.
        let (mut bl, mut br) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        let start = Instant::now();
        for _ in 0..4000 {
            room.finish(&mut bl, &mut br);
        }
        let shared = start.elapsed().as_secs_f64() / 4000.0 * 1e6;
        println!(
            "  of which {shared:.1} µs is the room itself (finish), {:.1} µs the source (add)",
            per_block - shared
        );
        normalize_stereo(&mut l, &mut r, 0.89);
        save(&dir, &format!("room-violin-{name}.wav"), &l, &r);
    }
    let mut d = dry;
    wav::normalize(&mut d, 0.89);
    let path = dir.join("room-violin-dry.wav");
    wav::write(BufWriter::new(File::create(&path).unwrap()), &d).unwrap();
    println!("dry: wrote {}", path.display());
}
