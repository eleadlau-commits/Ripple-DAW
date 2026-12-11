//! The violin's second round, as takes to listen to: natural harmonics, artificial harmonics,
//! pizzicato, and a lyrical phrase through the measured body.
//! `cargo run --release -p ripple-physmod --example violin [folder]` (default `target/physmod`).

use ripple_physmod::bowed::{Gesture, Pluck, Touch};
use ripple_physmod::{wav, Violin, BLOCK, SAMPLE_RATE};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

/// A bow stroke's speed: up over `attack` s, held, and away over the last 0.15 s of `len`.
fn stroke(t: f32, len: f32, speed: f32, attack: f32) -> f32 {
    let up = (t / attack).min(1.0);
    let down = ((len - t) / 0.15).clamp(0.0, 1.0);
    speed * up * down
}

/// Which note of `count`, each `len` long, `t` falls in, and how far into it.
fn at_note(t: f32, len: f32, count: usize) -> (usize, f32) {
    let i = ((t / len) as usize).min(count - 1);
    (i, t - i as f32 * len)
}

const G3: f32 = 196.0;
const D4: f32 = 293.66;
const A4: f32 = 440.0;

/// A slow climb through natural harmonics, one bow each: open G, D and A strings touched at
/// 1/2, 1/3, 1/4 (and 1/5 on A), sounding G4 D5 G5 / D5 A5 D6 / A5 E6 A6 C#7.
fn natural_harmonics(t: f32) -> Gesture {
    const NOTES: [(f32, f32); 10] = [
        (G3, 0.5),
        (G3, 1.0 / 3.0),
        (G3, 0.25),
        (D4, 0.5),
        (D4, 1.0 / 3.0),
        (D4, 0.25),
        (A4, 0.5),
        (A4, 1.0 / 3.0),
        (A4, 0.25),
        (A4, 0.2),
    ];
    const LEN: f32 = 1.1;
    let (i, local) = at_note(t, LEN, NOTES.len());
    let (open, at) = NOTES[i];
    let len = if i == NOTES.len() - 1 { 2.0 } else { LEN };
    let dir = if i % 2 == 0 { 1.0 } else { -1.0 };
    Gesture {
        pitch_hz: open,
        bow_speed: dir * stroke(local, len, 0.22, 0.12),
        bow_force: 0.3,
        bow_position: 0.08,
        touch: Touch {
            position: at,
            pressure: 0.5,
        },
        ..Default::default()
    }
}

/// Artificial harmonics: a D major scale stopped from D4 with the fourth finger touching a
/// fourth above, sounding two octaves up (D6 to D7), with a little vibrato.
fn artificial_harmonics(t: f32) -> Gesture {
    const STOPS: [f32; 8] = [293.66, 329.63, 369.99, 392.0, 440.0, 493.88, 554.37, 587.33];
    const LEN: f32 = 0.6;
    let (i, local) = at_note(t, LEN, STOPS.len());
    let last = i == STOPS.len() - 1;
    let len = if last { 1.6 } else { LEN + 0.15 };
    let dir = if i % 2 == 0 { 1.0 } else { -1.0 };
    Gesture {
        pitch_hz: STOPS[i],
        bow_speed: dir * stroke(local, len, 0.2, 0.06),
        bow_force: 0.3,
        bow_position: 0.08,
        vibrato_hz: 6.0,
        vibrato_cents: 12.0 * ((local - 0.15) / 0.2).clamp(0.0, 1.0),
        touch: Touch {
            position: 0.75,
            pressure: 0.5,
        },
    }
}

/// A lyrical phrase low on the G and D strings, where the body's signature modes (A0, B1−,
/// B1+ between 275 and 540 Hz) colour every note, with a slow, wide vibrato that sweeps the
/// harmonics across them.
fn lyrical(t: f32) -> Gesture {
    const NOTES: [(f32, f32); 6] = [
        (G3, 0.9),
        (246.94, 0.6),
        (293.66, 0.6),
        (392.0, 1.2),
        (369.99, 0.6),
        (329.63, 2.0),
    ];
    let (mut start, mut i) = (0.0, 0);
    while i + 1 < NOTES.len() && t >= start + NOTES[i].1 {
        start += NOTES[i].1;
        i += 1;
    }
    let (hz, len) = NOTES[i];
    let local = t - start;
    let last = i == NOTES.len() - 1;
    let dir = if i % 2 == 0 { 1.0 } else { -1.0 };
    let swell = (local / len).min(1.0);
    Gesture {
        pitch_hz: hz,
        bow_speed: dir * stroke(local, len + 0.15 * (!last) as u8 as f32, 0.22, 0.06),
        bow_force: 0.45 + 0.3 * (std::f32::consts::PI * swell).sin(),
        bow_position: 0.13,
        vibrato_hz: 5.2,
        vibrato_cents: 22.0 * ((local - 0.15) / 0.35).clamp(0.0, 1.0),
        ..Default::default()
    }
}

/// A pizzicato phrase: (start s, pitch Hz, strength m/s, finger width).
const PIZZ: [(f32, f32, f32, f32); 13] = [
    (0.0, G3, 0.35, 0.08),
    (0.3, 246.94, 0.35, 0.06),
    (0.6, 293.66, 0.4, 0.06),
    (0.9, 392.0, 0.45, 0.06),
    (1.2, 493.88, 0.5, 0.05),
    (1.5, 587.33, 0.55, 0.05),
    (1.8, 783.99, 0.65, 0.04),
    (2.4, 739.99, 0.4, 0.06),
    (2.7, 659.25, 0.4, 0.06),
    (3.0, 587.33, 0.4, 0.06),
    (3.3, 493.88, 0.35, 0.07),
    (3.6, 440.0, 0.35, 0.08),
    (4.2, G3, 0.7, 0.1),
];

fn pizzicato(seconds: f32) -> Vec<f32> {
    let mut v = Violin::default();
    let n = (seconds * SAMPLE_RATE) as usize;
    let mut out = vec![0.0; n];
    let mut next = 0;
    let mut g = Gesture::default();
    for (b, block) in out.chunks_mut(BLOCK).enumerate() {
        let t = (b * BLOCK) as f32 / SAMPLE_RATE;
        while next < PIZZ.len() && PIZZ[next].0 <= t {
            let (_, hz, strength, width) = PIZZ[next];
            if strength > 0.0 {
                g = Gesture {
                    pitch_hz: hz,
                    ..Default::default()
                };
                v.string.jump(&g);
                v.string.pluck(&Pluck {
                    position: 0.27,
                    strength,
                    width,
                });
            }
            next += 1;
        }
        v.process(&g, block);
    }
    out
}

fn write(dir: &Path, name: &str, mut out: Vec<f32>) -> std::io::Result<()> {
    wav::normalize(&mut out, 0.89);
    let path = dir.join(format!("{name}.wav"));
    wav::write(BufWriter::new(File::create(&path)?), &out)?;
    println!("{}", path.display());
    Ok(())
}

fn main() -> std::io::Result<()> {
    let dir: PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/physmod".into())
        .into();
    std::fs::create_dir_all(&dir)?;
    type Take = (&'static str, f32, fn(f32) -> Gesture);
    let takes: [Take; 3] = [
        ("violin-07-natural-harmonics", 12.0, natural_harmonics),
        ("violin-08-artificial-harmonics", 6.0, artificial_harmonics),
        ("violin-10-phrase-with-vibrato-new-body", 6.5, lyrical),
    ];
    for (name, seconds, at) in takes {
        write(&dir, name, Violin::default().render(seconds, at))?;
    }
    write(&dir, "violin-09-pizzicato-phrase", pizzicato(5.5))?;
    Ok(())
}
