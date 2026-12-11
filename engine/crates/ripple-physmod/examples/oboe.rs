//! Oboe takes to listen to:
//! `cargo run --release -p ripple-physmod --example oboe [folder]` (default `target/physmod`).

use ripple_physmod::reed::Breath;
use ripple_physmod::{wav, Oboe};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

/// Breath for a note of `len` s at `level`: a quick rise and a release.
fn blow(t: f32, len: f32, level: f32) -> f32 {
    let up = (t / 0.03).min(1.0);
    let down = ((len - t) / 0.06).clamp(0.0, 1.0);
    level * up * down
}

fn sustained(t: f32) -> Breath {
    Breath {
        pitch_hz: 440.0,
        pressure: blow(t, 3.5, 0.6),
        vibrato_hz: 5.2,
        vibrato_depth: 0.035 * ((t - 0.6) / 0.6).clamp(0.0, 1.0),
        ..Default::default()
    }
}

/// A short tongued phrase in A minor; the last note held with vibrato.
fn phrase(t: f32) -> Breath {
    const NOTES: [(f32, f32); 8] = [
        (440.0, 0.4),
        (493.88, 0.4),
        (523.25, 0.4),
        (587.33, 0.8),
        (659.25, 0.4),
        (587.33, 0.4),
        (523.25, 0.4),
        (493.88, 1.6),
    ];
    let mut start = 0.0;
    for (i, &(hz, len)) in NOTES.iter().enumerate() {
        if t < start + len || i == NOTES.len() - 1 {
            let local = t - start;
            let long = len > 1.0;
            return Breath {
                pitch_hz: hz,
                pressure: blow(local, len, 0.5 + 0.1 * (i % 3) as f32),
                vibrato_hz: 5.4,
                vibrato_depth: if long {
                    0.04 * ((local - 0.4) / 0.4).clamp(0.0, 1.0)
                } else {
                    0.0
                },
                ..Default::default()
            };
        }
        start += len;
    }
    Breath::default()
}

/// A swell on A4: pianissimo to fortissimo and back.
fn swell(t: f32) -> Breath {
    let shape = (std::f32::consts::PI * (t / 4.5).min(1.0)).sin().powi(2);
    Breath {
        pitch_hz: 440.0,
        pressure: blow(t, 4.5, 0.06 + 0.94 * shape),
        vibrato_hz: 5.0,
        vibrato_depth: 0.02 + 0.02 * shape,
        ..Default::default()
    }
}

fn main() -> std::io::Result<()> {
    let dir: PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/physmod".into())
        .into();
    std::fs::create_dir_all(&dir)?;
    type Take = (&'static str, f32, fn(f32) -> Breath);
    let takes: [Take; 3] = [
        ("oboe-01-a4-sustained", 3.6, sustained),
        ("oboe-02-phrase", 5.0, phrase),
        ("oboe-03-swell", 4.6, swell),
    ];
    for (name, seconds, at) in takes {
        let mut o = Oboe::default();
        let mut out = o.render(seconds, at);
        wav::normalize(&mut out, 0.89);
        let path = dir.join(format!("{name}.wav"));
        wav::write(BufWriter::new(File::create(&path)?), &out)?;
        println!("{}", path.display());
    }
    Ok(())
}
