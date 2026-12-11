//! Flute takes to listen to:
//! `cargo run --release -p ripple-physmod --example flute [folder]` (default `target/physmod`).

use ripple_physmod::flute::{Breath, Flute};
use ripple_physmod::wav;
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

/// A flautist's embouchure: the lips lengthen the jet as the breath grows, but not all the way,
/// so a loud note's jet is a little shorter for its period (0.43 of it at full breath, 0.55 at
/// a soft 0.3), which is part of what makes it brighter.
fn lips(pressure: f32) -> f32 {
    0.5 * (pressure.max(0.2) / 0.5).powf(0.3)
}

/// Breath for a note of `len` s at `level`: a quick rise and a release.
fn blow(t: f32, len: f32, level: f32) -> f32 {
    let up = (t / 0.04).min(1.0);
    let down = ((len - t) / 0.08).clamp(0.0, 1.0);
    level * up * down
}

/// A5, held, with vibrato coming in after a second, as a flautist's does.
fn sustained(t: f32) -> Breath {
    let p = blow(t, 4.0, 0.6);
    Breath {
        pitch_hz: 880.0,
        pressure: p,
        jet_ratio: lips(0.6),
        vibrato_hz: 5.3,
        vibrato_depth: 0.09 * ((t - 1.0) / 0.8).clamp(0.0, 1.0),
        tongue: if t < 0.02 { 1.0 } else { 0.0 },
    }
}

/// A short phrase in G major: tongued notes, then a slurred run, the last note held.
/// (Hz, length s, tongued)
const PHRASE: [(f32, f32, bool); 10] = [
    (783.99, 0.25, true),
    (783.99, 0.25, true),
    (880.00, 0.25, true),
    (987.77, 0.25, true),
    (1174.66, 0.5, true),
    (1046.50, 0.18, false),
    (987.77, 0.18, false),
    (880.00, 0.18, false),
    (987.77, 0.18, false),
    (783.99, 1.6, true),
];

fn phrase(t: f32) -> Breath {
    let total: f32 = PHRASE.iter().map(|n| n.1).sum();
    let mut start = 0.0;
    for (i, &(hz, len, tongued)) in PHRASE.iter().enumerate() {
        if t < start + len || i == PHRASE.len() - 1 {
            let local = t - start;
            let long = len > 1.0;
            let p = 0.55 + 0.1 * ((i % 4) as f32 / 3.0);
            return Breath {
                pitch_hz: hz,
                pressure: blow(t, total, p),
                jet_ratio: lips(p),
                vibrato_hz: 5.4,
                vibrato_depth: if long {
                    0.08 * ((local - 0.4) / 0.5).clamp(0.0, 1.0)
                } else {
                    0.0
                },
                // The tongue stops the air for the first 35 ms of a tongued note.
                tongue: if tongued && local < 0.035 { 1.0 } else { 0.0 },
            };
        }
        start += len;
    }
    Breath::default()
}

/// D5: pianissimo to fortissimo and back.
fn swell(t: f32) -> Breath {
    let shape = (std::f32::consts::PI * (t / 5.0).min(1.0)).sin();
    let p = 0.25 + 0.75 * shape * shape;
    Breath {
        pitch_hz: 587.33,
        pressure: blow(t, 5.0, p),
        jet_ratio: lips(p),
        vibrato_hz: 5.0,
        vibrato_depth: 0.03 + 0.05 * shape,
        tongue: 0.0,
    }
}

/// A4 fingered with the lips forward (a short jet): blowing harder flips it up to A5, easing
/// off lets it fall back.
fn overblow(t: f32) -> Breath {
    let ramp = if t < 2.0 { t / 2.0 } else { (4.0 - t) / 2.0 };
    let p = 0.4 + 0.9 * ramp.clamp(0.0, 1.0);
    Breath {
        pitch_hz: 440.0,
        pressure: blow(t, 4.5, p),
        jet_ratio: 0.34,
        vibrato_hz: 5.0,
        vibrato_depth: 0.0,
        tongue: 0.0,
    }
}

/// Low C4, soft and breathy.
fn low(t: f32) -> Breath {
    Breath {
        pitch_hz: 261.63,
        pressure: blow(t, 3.0, 0.4),
        jet_ratio: lips(0.4),
        vibrato_hz: 4.8,
        vibrato_depth: 0.06 * ((t - 0.8) / 0.6).clamp(0.0, 1.0),
        tongue: 0.0,
    }
}

fn main() -> std::io::Result<()> {
    let dir: PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/physmod".into())
        .into();
    std::fs::create_dir_all(&dir)?;
    type Take = (&'static str, f32, fn(f32) -> Breath);
    let takes: [Take; 5] = [
        ("flute-01-a5-sustained-vibrato", 4.1, sustained),
        ("flute-02-phrase-tongued-and-slurred", 3.9, phrase),
        ("flute-03-d5-swell", 5.1, swell),
        ("flute-04-overblow-a4-to-a5", 4.6, overblow),
        ("flute-05-c4-soft-breathy", 3.1, low),
    ];
    for (name, seconds, at) in takes {
        let mut f = Flute::default();
        let mut out = f.render(seconds, at);
        wav::normalize(&mut out, 0.89);
        let path = dir.join(format!("{name}.wav"));
        wav::write(BufWriter::new(File::create(&path)?), &out)?;
        println!("{}", path.display());
    }
    Ok(())
}
