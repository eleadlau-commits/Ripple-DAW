//! Alto saxophone takes to listen to:
//! `cargo run --release -p ripple-physmod --example sax [folder]` (default `target/physmod`).

use ripple_physmod::reed::Breath;
use ripple_physmod::{wav, Sax};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

/// Breath for a note of `len` s at `level`: a tongued rise and a release.
fn blow(t: f32, len: f32, level: f32) -> f32 {
    let up = (t / 0.025).min(1.0);
    let down = ((len - t) / 0.05).clamp(0.0, 1.0);
    level * up * down
}

/// Concert D flat 4 held, vibrato arriving late, as a player would.
fn sustained(t: f32) -> Breath {
    Breath {
        pitch_hz: 277.18,
        pressure: blow(t, 3.5, 0.7),
        vibrato_hz: 5.0,
        vibrato_depth: 0.05 * ((t - 1.2) / 0.8).clamp(0.0, 1.0),
        ..Default::default()
    }
}

/// A bluesy phrase in concert F; the long fourth note growled, the last one held soft
/// (subtone) and fading.
fn phrase(t: f32) -> Breath {
    // (Hz, length s, level, growl)
    const NOTES: [(f32, f32, f32, f32); 8] = [
        (349.23, 0.3, 0.7, 0.0),
        (415.30, 0.3, 0.75, 0.0),
        (440.00, 0.3, 0.8, 0.0),
        (523.25, 1.0, 0.95, 1.0),
        (466.16, 0.3, 0.75, 0.0),
        (415.30, 0.3, 0.7, 0.0),
        (349.23, 0.45, 0.6, 0.0),
        (261.63, 1.8, 0.3, 0.0),
    ];
    let mut start = 0.0;
    for (i, &(hz, len, level, growl)) in NOTES.iter().enumerate() {
        if t < start + len || i == NOTES.len() - 1 {
            let local = t - start;
            let last = i == NOTES.len() - 1;
            // The last note fades out from its middle.
            let fade = if last {
                1.0 - 0.8 * ((local - 0.6) / 1.2).clamp(0.0, 1.0)
            } else {
                1.0
            };
            return Breath {
                pitch_hz: hz,
                pressure: blow(local, len, level * fade),
                vibrato_hz: 5.2,
                vibrato_depth: if len > 0.9 {
                    0.05 * ((local - 0.35) / 0.4).clamp(0.0, 1.0)
                } else {
                    0.0
                },
                growl_hz: 42.0,
                growl,
            };
        }
        start += len;
    }
    Breath::default()
}

/// A swell on concert A flat 3: from a breathy subtone to full and back.
fn swell(t: f32) -> Breath {
    let shape = (std::f32::consts::PI * (t / 5.0).min(1.0)).sin().powi(2);
    Breath {
        pitch_hz: 207.65,
        pressure: blow(t, 5.0, 0.08 + 0.92 * shape),
        vibrato_hz: 5.0,
        vibrato_depth: 0.02 + 0.03 * shape,
        ..Default::default()
    }
}

/// A low growl, then the growl's hum sliding from 30 to 80 Hz, on concert D flat 3, the alto's
/// bottom note.
fn growl(t: f32) -> Breath {
    Breath {
        pitch_hz: 138.59,
        pressure: blow(t, 3.0, 0.85),
        growl_hz: 30.0 + 50.0 * (t / 3.0),
        growl: ((t - 0.5) / 0.3).clamp(0.0, 1.0),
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
    let takes: [Take; 4] = [
        ("sax-01-db4-sustained", 3.6, sustained),
        ("sax-02-phrase-growl", 5.0, phrase),
        ("sax-03-swell", 5.1, swell),
        ("sax-04-low-growl", 3.1, growl),
    ];
    for (name, seconds, at) in takes {
        let mut s = Sax::default();
        let mut out = s.render(seconds, at);
        wav::normalize(&mut out, 0.89);
        let path = dir.join(format!("{name}.wav"));
        wav::write(BufWriter::new(File::create(&path)?), &out)?;
        println!("{}", path.display());
    }
    Ok(())
}
