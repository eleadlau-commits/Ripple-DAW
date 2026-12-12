//! A violin line guided by a sung or hummed one: the recording → curves → render idea, played
//! by a modelled player. The voice's analysis (made outside the crate; see the project's
//! physmod notes) arrives as two CSV files: `notes.csv` (`midi,onset,end,db`: each note
//! snapped to the score's pitch, with the singer's own onset and end, s) and `env.csv`
//! (`t,db`: the voice's loudness every 10 ms).
//!
//! The player has three layers. The left hand chooses a fingering ([`fingering::choose`]:
//! string, position and finger for every note, a shortest path over shifts, crossings and
//! open strings). The phrasing is planned as least action ([`plan::plan`]): each string's
//! finger, the loudness and the vibrato are the smoothest curves that still meet the score
//! and the voice, with the style's weights (portamento only where the hand shifts on one
//! string). The bowing arm ([`Bowing`]) plays the strokes (bow changes, tapered releases, the
//! bow distributed over each stroke), its speed and weight scaled together by the planned
//! loudness. Four strings sound, each with its own weight and colour, into one body; the
//! string's uneven answer across pitches is corrected by measuring and re-rendering.
//! `cargo run --release -p ripple-physmod --example voice_guide -- <folder with the CSVs>
//! <out.wav> [bowing] [romantic|baroque]`, where `bowing` is a string of `E` (enter), `L`
//! (bow change) and `S` (slur), one per note (default: a new bow on every note).

use ripple_physmod::bowed::{Bowed, Gesture, StringSpec};
use ripple_physmod::bowing::{distribute, Articulation, BowNote, BowSpec, Bowing, STEP};
use ripple_physmod::fingering::{self, Costs, OPEN};
use ripple_physmod::human::Player;
use ripple_physmod::plan::{self, least_action, read, Style, DT};
use ripple_physmod::{wav, SAMPLE_RATE};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

/// Silence before the first note, s.
const LEAD: f32 = 0.3;
/// A gap in the voice at least this long, s, is a breath: the bow lifts.
const BREATH: f32 = 0.15;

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

/// A violin with a soloist's range, pianissimo to forte.
fn soloist() -> BowSpec {
    BowSpec {
        speed: (0.07, 0.32),
        force: (0.14, 0.75),
        position: (0.13, 0.08),
        vibrato_hz: 5.4,
        vibrato_cents: 16.0,
    }
}

/// The four strings, G to E: a wound G heavy and dark, a steel E light and bright (wave
/// impedances from the strings' tensions and masses per length, roughly).
fn strings() -> [StringSpec; 4] {
    let a = StringSpec::violin();
    [
        StringSpec {
            z: 0.30,
            bright: 0.66,
            loss: 0.975,
            ..a
        },
        StringSpec {
            z: 0.22,
            bright: 0.71,
            ..a
        },
        a,
        StringSpec {
            z: 0.11,
            bright: 0.84,
            loss: 0.965,
            ..a
        },
    ]
}

/// Expressive intonation, cents, for `midi` in F major: the leading tone (E) a little high
/// as it leans on F, the fourth (B flat) a little low as it leans down to A.
fn intonation(midi: f32) -> f32 {
    match (midi as i32).rem_euclid(12) {
        4 => 8.0,
        10 => -5.0,
        _ => 0.0,
    }
}

/// Renders the part: the arm's strokes on the fingered string, its speed and weight scaled
/// by `level` (dB), every string's finger on its planned pitch, the vibrato as planned.
fn render(
    arm: &Bowing,
    part: &[BowNote],
    hand: &[fingering::Fingering],
    planned: &plan::Plan,
    level: &[f32],
) -> Vec<f32> {
    let player = Player::new(11);
    let specs = strings();
    let mut strings: Vec<Bowed> = (0..4)
        .map(|s| Bowed::new(specs[s], 440.0 * ((OPEN[s] - 69.0) / 12.0).exp2() * 0.97))
        .collect();
    let mut body = ripple_physmod::body::Body::modal(&ripple_physmod::body::warm_violin(), 0.15);
    let last = part.last().unwrap();
    let seconds = last.start + last.len + 1.5;
    let mut x = vec![0.0f32; (seconds * SAMPLE_RATE) as usize];
    let mut each = [0.0f32; STEP];
    for (j, block) in x.chunks_mut(STEP).enumerate() {
        let t = (j * STEP) as f32 / SAMPLE_RATE;
        let i = Bowing::note_at(part, t);
        let on = hand[i].string;
        let mut g = arm.play(part, &player, t);
        let k = 10f32.powf(read(level, t) / 20.0);
        // Heavier strings need more weight for the same place in Schelleng's window.
        g.bow_speed *= k;
        g.bow_force *= k * specs[on].z / StringSpec::violin().z;
        g.vibrato_cents = read(&planned.vibrato, t);
        // The vibrato's rate breathes slowly, never resetting at a note.
        g.vibrato_hz = 5.4 + 0.25 * (0.7 * t).sin();
        block.fill(0.0);
        for (s, string) in strings.iter_mut().enumerate() {
            let hz = 440.0 * ((read(&planned.pitch[s], t) / 100.0 - 69.0) / 12.0).exp2();
            let gs = if s == on {
                Gesture { pitch_hz: hz, ..g }
            } else {
                // The bow is off this string; it rings at its finger's pitch.
                Gesture {
                    pitch_hz: hz,
                    bow_speed: 0.0,
                    bow_force: 0.0,
                    vibrato_cents: 0.0,
                    ..g
                }
            };
            let out = &mut each[..block.len()];
            string.process(&gs, out);
            for (b, v) in block.iter_mut().zip(out.iter()) {
                *b += v;
            }
        }
        body.process(block);
    }
    x
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = Path::new(args.get(1).expect("folder with notes.csv and env.csv"));
    let out = args.get(2).map_or("voice-guide.wav", |s| s.as_str());
    let bowing: Vec<char> = args.get(3).map_or(Vec::new(), |s| s.chars().collect());
    let baroque = args.get(4).is_some_and(|s| s == "baroque");
    let (style, costs) = if baroque {
        (Style::baroque(), Costs::baroque())
    } else {
        (Style::romantic(), Costs::romantic())
    };
    let notes = rows(&dir.join("notes.csv"));
    let env: Vec<(f32, f32)> = rows(&dir.join("env.csv"))
        .iter()
        .map(|r| (r[0], r[1]))
        .collect();
    let t0 = notes[0][1] - LEAD;

    // The notes as the bowing arm reads them, all at one level: the dynamics are a curve.
    let mut part: Vec<BowNote> = Vec::new();
    let mut midis = Vec::new();
    for (i, r) in notes.iter().enumerate() {
        let (midi, onset, end) = (r[0], r[1], r[2]);
        let next = notes.get(i + 1).map_or(f32::INFINITY, |n| n[1]);
        let lift = next - end >= BREATH || i + 1 == notes.len();
        let len = if lift { end - onset } else { next - onset };
        let after_lift = i > 0 && part[i - 1].lift;
        let how = match bowing.get(i) {
            _ if i == 0 || after_lift => Articulation::Enter,
            Some('S') => Articulation::Slur,
            _ => Articulation::Legato,
        };
        midis.push(midi);
        part.push(BowNote {
            pitch_hz: 440.0 * ((midi - 69.0) / 12.0).exp2(),
            start: onset - t0,
            len,
            level: 0.5,
            how,
            lift,
            plan: None,
        });
    }
    let arm = Bowing::new(soloist(), 11);
    distribute(&arm, &mut part);
    let last = part.last().unwrap();
    let seconds = last.start + last.len + 1.5;

    // The left hand.
    let hand = fingering::choose(
        &midis
            .iter()
            .enumerate()
            .map(|(i, &midi)| fingering::Note {
                midi,
                after_rest: i > 0 && part[i - 1].lift,
            })
            .collect::<Vec<_>>(),
        &costs,
    );
    println!(
        "fingering ({}):",
        if baroque { "baroque" } else { "romantic" }
    );
    for (i, f) in hand.iter().enumerate() {
        println!(
            "  {:2} {:>5.1} {}{}",
            i,
            midis[i],
            fingering::describe(f),
            if f.shift { "  shift" } else { "" }
        );
    }

    // The phrasing, as least action: the voice's loudness (held through its breaths) about
    // its mean is the dynamics' target.
    let sung: Vec<(f32, f32)> = env.iter().filter(|e| e.1 > -45.0).copied().collect();
    let mean = sung.iter().map(|e| e.1).sum::<f32>() / sung.len() as f32;
    let pnotes: Vec<plan::Note> = part
        .iter()
        .zip(&hand)
        .zip(&midis)
        .map(|((n, f), &m)| plan::Note {
            midi: m + intonation(m) / 100.0,
            start: n.start,
            len: n.len,
            lift: n.lift,
            string: f.string,
            shift: f.shift,
            open: f.finger == 0,
        })
        .collect();
    let planned = plan::plan(
        &pnotes,
        |t| (db_at(&sung, t + t0) - mean).clamp(-14.0, 7.0),
        &style,
        seconds,
    );

    // The string and body don't answer every pitch alike: render, measure each note against
    // the plan, and correct with a smooth curve (planned the same way), three times.
    let measure = |x: &[f32], n: &BowNote| {
        let a = ((n.start + 0.06) * SAMPLE_RATE) as usize;
        let b = ((n.start + n.len.min(0.45)) * SAMPLE_RATE) as usize;
        let s = &x[a..b.max(a + 1)];
        10.0 * (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32 + 1e-12).log10()
    };
    let want: Vec<f32> = part
        .iter()
        .map(|n| {
            let k = 0.06 / DT;
            let ks = ((n.start / DT) + k) as usize;
            let ke = (((n.start + n.len.min(0.45)) / DT) as usize).max(ks + 1);
            planned.level[ks..ke].iter().sum::<f32>() / (ke - ks) as f32
        })
        .collect();
    let mut fix = vec![0f32; part.len()];
    let level_of = |fix: &[f32]| {
        let target: Vec<f32> = (0..planned.level.len())
            .map(|k| fix[Bowing::note_at(&part, k as f32 * DT)])
            .collect();
        let smooth = least_action(&target, &vec![1.0; target.len()], 0.04, 0.0, 0.0);
        planned
            .level
            .iter()
            .zip(&smooth)
            .map(|(a, b)| a + b)
            .collect::<Vec<f32>>()
    };
    let mut x = render(&arm, &part, &hand, &planned, &level_of(&fix));
    for round in 0..3 {
        let got: Vec<f32> = part.iter().map(|n| measure(&x, n)).collect();
        let mg = got.iter().sum::<f32>() / got.len() as f32;
        let mw = want.iter().sum::<f32>() / want.len() as f32;
        let mut worst = 0f32;
        for i in 0..part.len() {
            let miss = (want[i] - mw) - (got[i] - mg);
            worst = worst.max(miss.abs());
            fix[i] = (fix[i] + 0.7 * miss).clamp(-9.0, 9.0);
        }
        println!("  levels round {round}: worst miss {worst:.1} dB");
        x = render(&arm, &part, &hand, &planned, &level_of(&fix));
    }
    for (i, n) in part.iter().enumerate() {
        println!(
            "  {:7.2} Hz at {:5.2} s for {:4.2} s {:?}{}  wanted {:6.1} dB  played {:6.1} dB",
            n.pitch_hz,
            n.start,
            n.len,
            n.how,
            if n.lift { " lift" } else { "" },
            want[i],
            measure(&x, n)
        );
    }
    wav::normalize(&mut x, 0.89);
    wav::write(BufWriter::new(File::create(out)?), &x)?;
    println!("wrote {out}");
    Ok(())
}
