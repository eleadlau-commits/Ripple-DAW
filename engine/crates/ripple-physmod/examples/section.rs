//! Renders string-section takes to stereo WAV, and times a section:
//! `cargo run --release -p ripple-physmod --example section [folder]` (default `target/physmod`).

use ripple_physmod::bowed::Gesture;
use ripple_physmod::section::{Kind, Seating, Section};
use ripple_physmod::{wav, BLOCK, SAMPLE_RATE};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::time::Instant;

/// A bow stroke's speed: up over `attack` s, held, and away over the last 0.15 s of `len`.
fn stroke(t: f32, len: f32, speed: f32, attack: f32) -> f32 {
    let up = (t / attack).clamp(0.0, 1.0);
    let down = ((len - t) / 0.15).clamp(0.0, 1.0);
    speed * up * down
}

/// The same short phrase as the solo violin's: a rising D major line, one note per bow.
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

/// A slow legato line: two notes to a bow, 1.5 s each, full vibrato, the bow swelling a little
/// through each stroke.
fn legato(t: f32) -> Gesture {
    const NOTES: [f32; 8] = [
        440.0, 493.88, 523.25, 587.33, 659.25, 587.33, 523.25, 493.88,
    ];
    const NOTE: f32 = 1.5;
    let i = ((t / NOTE) as usize).min(NOTES.len() - 1);
    let bow = (t / (2.0 * NOTE)) as usize;
    let local = t - bow as f32 * 2.0 * NOTE;
    let len = if bow == 3 { 3.2 } else { 2.0 * NOTE + 0.1 };
    let dir = if bow.is_multiple_of(2) { 1.0 } else { -1.0 };
    let note_t = t - i as f32 * NOTE;
    Gesture {
        pitch_hz: NOTES[i],
        bow_speed: dir * stroke(local, len, 0.18, 0.12),
        bow_force: 0.35 + 0.15 * (std::f32::consts::PI * local / len).sin(),
        bow_position: 0.12,
        vibrato_hz: 5.5,
        vibrato_cents: 22.0 * ((note_t - 0.15) / 0.4).clamp(0.4, 1.0),
        ..Default::default()
    }
}

/// A long swell on one note, pianissimo to forte and back: more bow speed and force together.
fn swell(t: f32) -> Gesture {
    let s = (std::f32::consts::PI * t / 6.0).sin().max(0.0).powf(1.5);
    Gesture {
        pitch_hz: 587.33,
        bow_speed: (0.06 + 0.26 * s) * (t / 0.2).min(1.0),
        bow_force: 0.14 + 0.66 * s,
        bow_position: 0.15 - 0.06 * s,
        vibrato_hz: 5.2 + 0.8 * s,
        vibrato_cents: 8.0 + 18.0 * s,
        ..Default::default()
    }
}

/// One part of the pad: chord tones `notes`, 2 s each, a bow per chord, at `force`.
fn pad_part(t: f32, notes: [f32; 5], force: f32) -> Gesture {
    const CHORD: f32 = 2.0;
    let i = ((t / CHORD) as usize).min(notes.len() - 1);
    let local = t - i as f32 * CHORD;
    let last = i == notes.len() - 1;
    let len = if last { 3.0 } else { CHORD + 0.12 };
    let dir = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
    Gesture {
        pitch_hz: notes[i],
        bow_speed: dir * stroke(local, len, 0.18, 0.25),
        bow_force: force * (0.85 + 0.3 * (std::f32::consts::PI * local / len).sin()),
        bow_position: 0.13,
        vibrato_hz: 5.3,
        vibrato_cents: 15.0 * ((local - 0.3) / 0.5).clamp(0.0, 1.0),
        ..Default::default()
    }
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn save(dir: &Path, name: &str, mut l: Vec<f32>, mut r: Vec<f32>) -> std::io::Result<()> {
    // One scale for both sides, so the image stays where it is.
    let peak = l.iter().chain(&r).fold(0f32, |m, x| m.max(x.abs()));
    if peak > 0.0 {
        let g = 0.89 / peak;
        l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= g);
    }
    let path = dir.join(format!("{name}.wav"));
    wav::write_stereo(BufWriter::new(File::create(&path)?), &l, &r)?;
    println!("{}", path.display());
    Ok(())
}

fn time(players: usize) -> f64 {
    let mut s = Section::new(Kind::Violin, players, Seating::violins(), 1);
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let g = Gesture {
        bow_speed: 0.2,
        bow_force: 0.4,
        vibrato_cents: 15.0,
        ..Default::default()
    };
    for _ in 0..200 {
        s.process(&g, &mut l, &mut r);
    }
    let blocks = (5.0 * SAMPLE_RATE) as usize / BLOCK;
    let start = Instant::now();
    for _ in 0..blocks {
        s.process(&g, &mut l, &mut r);
        std::hint::black_box(l[0]);
    }
    start.elapsed().as_secs_f64() / blocks as f64 * 1e6
}

fn main() -> std::io::Result<()> {
    let dir: std::path::PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/physmod".into())
        .into();
    std::fs::create_dir_all(&dir)?;

    let (l, r) = Section::new(Kind::Violin, 1, Seating::centre(), 1).render(5.0, phrase);
    save(&dir, "section-01-solo-violin-phrase", l, r)?;
    let (l, r) = Section::new(Kind::Violin, 8, Seating::centre(), 1).render(5.0, phrase);
    save(&dir, "section-02-eight-violins-phrase", l, r)?;
    let (l, r) = Section::new(Kind::Violin, 16, Seating::violins(), 2).render(12.5, legato);
    save(&dir, "section-03-sixteen-violins-legato", l, r)?;
    let (l, r) = Section::new(Kind::Violin, 16, Seating::violins(), 3).render(6.5, swell);
    save(&dir, "section-04-sixteen-violins-swell", l, r)?;

    // The pad: C, A minor, F, G, C; violins on top, violas in the middle, cellos at the bottom,
    // each section balanced to the same loudness.
    let secs = 11.0;
    let parts: [(Kind, usize, Seating, [f32; 5]); 3] = [
        (
            Kind::Violin,
            12,
            Seating::violins(),
            [329.63, 329.63, 349.23, 293.66, 329.63],
        ),
        (
            Kind::Viola,
            8,
            Seating::violas(),
            [196.0, 220.0, 220.0, 246.94, 196.0],
        ),
        (
            Kind::Cello,
            8,
            Seating::cellos(),
            [130.81, 110.0, 87.31, 98.0, 130.81],
        ),
    ];
    let n = (secs * SAMPLE_RATE) as usize;
    let (mut pl, mut pr) = (vec![0.0f32; n], vec![0.0f32; n]);
    for (k, (kind, count, seating, notes)) in parts.into_iter().enumerate() {
        let force = kind.force();
        let (l, r) = Section::new(kind, count, seating, 10 + k as u64)
            .render(secs, |t| pad_part(t, notes, force));
        let level = rms(&l).hypot(rms(&r)).max(1e-9);
        for i in 0..n {
            pl[i] += l[i] / level;
            pr[i] += r[i] / level;
        }
    }
    save(&dir, "section-05-strings-pad", pl, pr)?;

    let budget = BLOCK as f64 / SAMPLE_RATE as f64 * 1e6;
    let one = time(1);
    let sixteen = time(16);
    println!(
        "1 player: {one:.1} µs per {BLOCK}-sample block; 16 players: {sixteen:.1} µs \
         ({:.1} µs per player, {:.0}% of the {budget:.0} µs budget)",
        sixteen / 16.0,
        100.0 * sixteen / budget
    );
    Ok(())
}
