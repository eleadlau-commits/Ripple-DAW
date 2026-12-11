//! Renders a few bowed-string takes to WAV, to listen to the model:
//! `cargo run --release -p ripple-physmod --example render [folder]` (default `target/physmod`).

use ripple_physmod::bowed::Gesture;
use ripple_physmod::{wav, Violin};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

/// A bow stroke's speed: up over `attack` s, held, and away over the last 0.15 s of `len`.
fn stroke(t: f32, len: f32, speed: f32, attack: f32) -> f32 {
    let up = (t / attack).min(1.0);
    let down = ((len - t) / 0.15).clamp(0.0, 1.0);
    speed * up * down
}

fn a4(t: f32) -> Gesture {
    Gesture {
        pitch_hz: 440.0,
        bow_speed: stroke(t, 3.0, 0.2, 0.08),
        bow_force: 0.4,
        bow_position: 0.12,
        vibrato_hz: 5.5,
        vibrato_cents: 0.0,
        ..Default::default()
    }
}

/// A short phrase: a rising D major line, one note per bow, the vibrato coming in after each
/// note settles, the bow changing direction each note.
fn phrase(t: f32) -> Gesture {
    const NOTES: [f32; 6] = [587.33, 659.25, 739.99, 783.99, 880.0, 880.0];
    const LEN: f32 = 0.7;
    let i = ((t / LEN) as usize).min(NOTES.len() - 1);
    let local = t - i as f32 * LEN;
    let last = i == NOTES.len() - 1;
    let len = if last { 1.4 } else { LEN };
    let dir = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
    Gesture {
        pitch_hz: NOTES[i],
        bow_speed: dir * stroke(local, len + 0.15 * (!last) as u8 as f32, 0.25, 0.05),
        bow_force: 0.35 + 0.25 * (local / len).min(1.0),
        bow_position: 0.11,
        vibrato_hz: 5.8,
        vibrato_cents: 18.0 * ((local - 0.2) / 0.3).clamp(0.0, 1.0),
        ..Default::default()
    }
}

fn main() -> std::io::Result<()> {
    let dir: PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/physmod".into())
        .into();
    std::fs::create_dir_all(&dir)?;
    type Take = (&'static str, f32, fn(f32) -> Gesture);
    let takes: [Take; 6] = [
        ("01-a4-clean", 3.0, a4),
        ("02-force-sweep-clean-to-crunch", 5.0, |t| Gesture {
            bow_speed: stroke(t, 5.0, 0.2, 0.08),
            // 0.2 N to 6 N: the tone tightens, then grinds past the Schelleng limit (~1.1 N).
            bow_force: 0.2 * 30f32.powf(t / 5.0),
            ..a4(t)
        }),
        ("03-ponticello-to-tasto", 5.0, |t| Gesture {
            bow_speed: stroke(t, 5.0, 0.2, 0.08),
            bow_position: 0.03 + 0.17 * t / 5.0,
            ..a4(t)
        }),
        ("04-phrase-with-vibrato", 5.0, phrase),
        ("05-g3-vibrato", 3.0, |t| Gesture {
            pitch_hz: 196.0,
            bow_speed: stroke(t, 3.0, 0.25, 0.1),
            bow_force: 0.6,
            vibrato_cents: 20.0 * ((t - 0.4) / 0.5).clamp(0.0, 1.0),
            ..a4(t)
        }),
        ("06-too-little-force", 3.0, |t| Gesture {
            bow_force: 0.01,
            ..a4(t)
        }),
    ];
    for (name, seconds, at) in takes {
        let mut v = Violin::default();
        let mut out = v.render(seconds, at);
        wav::normalize(&mut out, 0.89);
        let path = dir.join(format!("{name}.wav"));
        wav::write(BufWriter::new(File::create(&path)?), &out)?;
        println!("{}", path.display());
    }
    Ok(())
}
