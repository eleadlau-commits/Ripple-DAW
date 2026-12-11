//! A violin line guided by a sung or hummed one: the recording → curves → render idea. The
//! voice's analysis (made outside the crate; see the project's physmod notes) arrives as two
//! CSV files: `notes.csv` (`midi,onset,end,db`: each note snapped to the score's pitch, with
//! the singer's own onset and end, s) and `env.csv` (`t,db`: the voice's loudness every 10 ms).
//! The violin keeps the singer's timing (rubato, held notes, breaths become bow lifts) and
//! dynamics: each note's level comes from the voice's loudness as the note begins, and within
//! the note the bow's speed follows the voice's swells and fades (half as far, in dB), the
//! weight with it so the bow stays at the same spot in Schelleng's window. The bow is
//! distributed over the strokes ([`distribute`]); `bowing` in the file names the strokes.
//! `cargo run --release -p ripple-physmod --example voice_guide -- <folder with the CSVs>
//! <out.wav> [bowing]`, where `bowing` is a string of `E` (enter), `L` (bow change) and `S`
//! (slur), one per note (default: a new bow on every note).

use ripple_physmod::bowed::Bowed;
use ripple_physmod::bowing::{distribute, Articulation, BowNote, BowSpec, Bowing, STEP};
use ripple_physmod::human::Player;
use ripple_physmod::{wav, Violin, SAMPLE_RATE};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

/// Silence before the first note, s.
const LEAD: f32 = 0.3;
/// A gap in the voice at least this long, s, is a breath: the bow lifts.
const BREATH: f32 = 0.15;
/// How far the bow follows the voice's swells within a note: this share of the dB.
const FOLLOW: f32 = 0.5;
/// The voice's note levels, dB, mapped to the violin's 0 to 1.
const QUIET: f32 = -32.0;
const LOUD: f32 = -13.0;
const SOFTEST: f32 = 0.18;
/// How much of the voice's note-to-note dB the violin keeps.
const SPREAD: f32 = 0.7;
const LOUDEST: f32 = 0.75;

fn rows(path: &Path) -> Vec<Vec<f32>> {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split(',').map(|v| v.trim().parse().unwrap()).collect())
        .collect()
}

/// The voice's loudness at `t`, dB (linear between frames).
fn db_at(env: &[(f32, f32)], t: f32) -> f32 {
    let i = env.partition_point(|e| e.0 <= t);
    match (env.get(i.wrapping_sub(1)), env.get(i)) {
        (Some(a), Some(b)) => a.1 + (b.1 - a.1) * ((t - a.0) / (b.0 - a.0).max(1e-6)),
        (Some(a), None) => a.1,
        (None, Some(b)) => b.1,
        _ => -80.0,
    }
}

/// The mean dB over `a..b`.
fn mean_db(env: &[(f32, f32)], a: f32, b: f32) -> f32 {
    let v: Vec<f32> = env
        .iter()
        .filter(|e| e.0 >= a && e.0 < b)
        .map(|e| e.1)
        .collect();
    if v.is_empty() {
        db_at(env, 0.5 * (a + b))
    } else {
        v.iter().sum::<f32>() / v.len() as f32
    }
}

/// A violin with a soloist's range, pianissimo to forte, and a gentle vibrato.
fn soloist() -> BowSpec {
    BowSpec {
        speed: (0.07, 0.32),
        force: (0.14, 0.75),
        position: (0.13, 0.08),
        vibrato_hz: 5.4,
        vibrato_cents: 16.0,
    }
}

/// Plays `part` with the voice's swells on the bow: speed and weight together.
fn render(arm: &Bowing, part: &[BowNote], env: &[(f32, f32)], levels: &[f32], t0: f32) -> Vec<f32> {
    let player = Player::new(11);
    let v = Violin::default();
    let (mut string, mut body): (Bowed, _) = (v.string, v.body);
    let last = part.last().unwrap();
    let seconds = last.start + last.len + 1.5;
    let mut x = vec![0.0f32; (seconds * SAMPLE_RATE) as usize];
    for (j, block) in x.chunks_mut(STEP).enumerate() {
        let t = (j * STEP) as f32 / SAMPLE_RATE;
        let mut g = arm.play(part, &player, t);
        let i = Bowing::note_at(part, t);
        let n = part[i];
        let local = t - n.start;
        if local > 0.0 && local < n.len {
            // Inside the note (clear of the voice's own consonants and joins at its ends).
            let edge = (local.min(n.len - local) / 0.08).clamp(0.0, 1.0);
            let swell = FOLLOW * (db_at(env, t + t0) - levels[i]) * edge;
            let gain = 10f32.powf(swell / 20.0).clamp(0.55, 1.6);
            g.bow_speed *= gain;
            g.bow_force *= gain;
        }
        string.process(&g, block);
        body.process(block);
    }
    x
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = Path::new(args.get(1).expect("folder with notes.csv and env.csv"));
    let out = args.get(2).map_or("voice-guide.wav", |s| s.as_str());
    let bowing: Vec<char> = args.get(3).map_or(Vec::new(), |s| s.chars().collect());
    let notes = rows(&dir.join("notes.csv"));
    let env: Vec<(f32, f32)> = rows(&dir.join("env.csv"))
        .iter()
        .map(|r| (r[0], r[1]))
        .collect();
    let t0 = notes[0][1] - LEAD;

    // The notes as the bowing arm reads them, levels from the voice as each note begins.
    let mut part: Vec<BowNote> = Vec::new();
    let mut levels = Vec::new();
    for (i, r) in notes.iter().enumerate() {
        let (midi, onset, end) = (r[0], r[1], r[2]);
        let next = notes.get(i + 1).map_or(f32::INFINITY, |n| n[1]);
        let lift = next - end >= BREATH || i + 1 == notes.len();
        let len = if lift { end - onset } else { next - onset };
        let begin = onset + 0.04;
        let db = mean_db(&env, begin, begin + (0.4 * len).max(0.12));
        // Intimate: the voice's range kept, pianissimo to a little past mezzo-forte.
        let x = ((db - QUIET) / (LOUD - QUIET)).clamp(0.0, 1.0);
        let level = SOFTEST + (LOUDEST - SOFTEST) * x;
        let after_lift = i > 0 && part[i - 1].lift;
        let how = match bowing.get(i) {
            _ if i == 0 || after_lift => Articulation::Enter,
            Some('S') => Articulation::Slur,
            _ => Articulation::Legato,
        };
        levels.push(db);
        part.push(BowNote {
            pitch_hz: 440.0 * ((midi - 69.0) / 12.0).exp2(),
            start: onset - t0,
            len,
            level,
            how,
            lift,
            plan: None,
        });
    }
    let arm = Bowing::new(soloist(), 11);
    distribute(&arm, &mut part);
    for (n, db) in part.iter().zip(&levels) {
        println!(
            "  {:7.2} Hz at {:5.2} s for {:4.2} s  voice {:6.1} dB  level {:.2}  {:?}{}",
            n.pitch_hz,
            n.start,
            n.len,
            db,
            n.level,
            n.how,
            if n.lift { " lift" } else { "" }
        );
    }

    // The string and body don't answer every pitch alike (a low C on the G string speaks
    // louder than a high F), so the levels are tuned by ear's proxy: render, measure each
    // note's start against the voice's (relative to their means), correct, twice.
    let measure = |x: &[f32], n: &BowNote| {
        let a = ((n.start + 0.06) * SAMPLE_RATE) as usize;
        let b = ((n.start + n.len.min(0.45)) * SAMPLE_RATE) as usize;
        let s = &x[a..b.max(a + 1)];
        10.0 * (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32 + 1e-12).log10()
    };
    let mut x = render(&arm, &part, &env, &levels, t0);
    for round in 0..3 {
        let got: Vec<f32> = part.iter().map(|n| measure(&x, n)).collect();
        let mg = got.iter().sum::<f32>() / got.len() as f32;
        let mv = levels.iter().sum::<f32>() / levels.len() as f32;
        let mut worst = 0f32;
        for (i, n) in part.iter_mut().enumerate() {
            let want = SPREAD * (levels[i] - mv);
            let miss = want - (got[i] - mg);
            worst = worst.max(miss.abs());
            n.level = (n.level + 0.025 * miss).clamp(SOFTEST * 0.6, 1.0);
        }
        println!("  levels round {round}: worst miss {worst:.1} dB");
        distribute(&arm, &mut part);
        x = render(&arm, &part, &env, &levels, t0);
    }
    for (n, db) in part.iter().zip(&levels) {
        println!(
            "  {:7.2} Hz  voice {db:6.1} dB  level {:.2}  played {:6.1} dB",
            n.pitch_hz,
            n.level,
            measure(&x, n)
        );
    }
    wav::normalize(&mut x, 0.89);
    wav::write(BufWriter::new(File::create(out)?), &x)?;
    println!("wrote {out}");
    Ok(())
}
