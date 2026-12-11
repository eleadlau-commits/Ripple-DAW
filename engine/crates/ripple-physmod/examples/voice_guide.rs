//! A violin line guided by a sung or hummed one: the recording → curves → render idea. The
//! voice's analysis (made outside the crate; see the project's physmod notes) arrives as two
//! CSV files: `notes.csv` (`midi,onset,end,db`: each note snapped to the score's pitch, with
//! the singer's own onset and end, s) and `env.csv` (`t,db`: the voice's loudness every 10 ms).
//! The violin keeps the singer's timing (rubato, held notes; breaths become bow lifts that
//! taper) and dynamics: the voice's loudness, smoothed and at full strength, scales the bow's
//! speed and weight together as one continuous curve, so nothing steps at a note's start;
//! the string's uneven answer across pitches is corrected by measuring and re-rendering, with
//! the corrections gliding too. The finger glides between notes (a fretless string), with
//! portamento on upward leaps, expressive intonation and a vibrato that carries across notes.
//! The bow is distributed over the strokes ([`distribute`]).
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
/// How far the bow follows the voice's dynamics: this share of its dB, about its mean.
const FOLLOW: f32 = 1.0;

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

/// Curves on a 5 ms grid, read with linear interpolation.
struct Curve {
    v: Vec<f32>,
}

const GRID: f32 = 0.005;

impl Curve {
    fn new(seconds: f32, f: impl Fn(f32) -> f32) -> Self {
        let n = (seconds / GRID) as usize + 2;
        Self {
            v: (0..n).map(|k| f(k as f32 * GRID)).collect(),
        }
    }

    fn at(&self, t: f32) -> f32 {
        let x = (t / GRID).max(0.0);
        let k = (x as usize).min(self.v.len() - 2);
        let u = (x - k as f32).min(1.0);
        self.v[k] + (self.v[k + 1] - self.v[k]) * u
    }

    /// The curve smoothed by a moving average `width` s wide.
    fn smoothed(&self, width: f32) -> Self {
        let h = ((0.5 * width / GRID) as usize).max(1);
        let n = self.v.len();
        Self {
            v: (0..n)
                .map(|k| {
                    let (a, b) = (k.saturating_sub(h), (k + h + 1).min(n));
                    self.v[a..b].iter().sum::<f32>() / (b - a) as f32
                })
                .collect(),
        }
    }
}

/// Smoothstep.
fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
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

/// The left hand: the pitch in cents (MIDI × 100) at `t`. A fretless string: within a phrase
/// the finger moves between notes rather than stepping, a few tens of milliseconds for a
/// step, longer for a leap, and an audible portamento (a shift, timed across the change) for
/// a leap of a fourth or more upwards. Each new bow settles a few cents in.
fn finger(part: &[BowNote], midis: &[f32], t: f32) -> f32 {
    let i = Bowing::note_at(part, t);
    let here = 100.0 * midis[i] + intonation(midis[i]);
    let local = t - part[i].start;
    let mut c = here;
    // Into this note from the last one (not across a lift).
    if i > 0 && !part[i - 1].lift {
        let prev = 100.0 * midis[i - 1] + intonation(midis[i - 1]);
        let (len, early) = glide(midis[i] - midis[i - 1]);
        let x = (local + early) / len;
        if x < 1.0 {
            c = prev + (here - prev) * ease(x);
        }
    }
    // Out of this note into the next: the glide starts a little before it.
    if let Some(m) = part.get(i + 1) {
        if !part[i].lift {
            let next = 100.0 * midis[i + 1] + intonation(midis[i + 1]);
            let (len, early) = glide(midis[i + 1] - midis[i]);
            let x = (t - (m.start - early)) / len;
            if x > 0.0 {
                c = here + (next - here) * ease(x);
            }
        }
    }
    // A new bow: the finger settles from a few cents under.
    if part[i].how != Articulation::Slur {
        c -= 6.0 * (-local.max(0.0) / 0.06).exp();
    }
    c
}

/// A finger's move over `semis`: how long it takes, s, and how much of it falls before the
/// next note's start.
fn glide(semis: f32) -> (f32, f32) {
    let d = semis.abs();
    if semis >= 5.0 {
        // An expressive shift: heard as portamento, mostly before the arrival.
        (0.13 + 0.01 * d, 0.09)
    } else {
        (
            (0.02 + 0.01 * d).min(0.08),
            0.4 * (0.02 + 0.01 * d).min(0.08),
        )
    }
}

/// Plays `part` with the bow's speed and weight scaled together by `gain` (dB), the finger
/// on `pitch` (cents) and the vibrato's depth on `vib` (cents): continuous curves across the
/// notes, so nothing steps at a note's start.
fn render(arm: &Bowing, part: &[BowNote], gain: &Curve, pitch: &Curve, vib: &Curve) -> Vec<f32> {
    let player = Player::new(11);
    let v = Violin::default();
    let (mut string, mut body): (Bowed, _) = (v.string, v.body);
    let last = part.last().unwrap();
    let seconds = last.start + last.len + 1.5;
    let mut x = vec![0.0f32; (seconds * SAMPLE_RATE) as usize];
    for (j, block) in x.chunks_mut(STEP).enumerate() {
        let t = (j * STEP) as f32 / SAMPLE_RATE;
        let mut g = arm.play(part, &player, t);
        let k = 10f32.powf(gain.at(t) / 20.0);
        g.bow_speed *= k;
        g.bow_force *= k;
        g.pitch_hz = 440.0 * ((pitch.at(t) / 100.0 - 69.0) / 12.0).exp2();
        g.vibrato_cents = vib.at(t);
        // The vibrato's rate breathes slowly, never resetting at a note.
        g.vibrato_hz = 5.4 + 0.25 * (0.7 * t).sin();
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

    // The dynamics: the voice's loudness while it sings (held through its breaths), smoothed
    // over 150 ms, at full strength about its mean.
    let sung: Vec<(f32, f32)> = env.iter().filter(|e| e.1 > -45.0).copied().collect();
    let mean = sung.iter().map(|e| e.1).sum::<f32>() / sung.len() as f32;
    let voice = Curve::new(seconds, |t| {
        (FOLLOW * (db_at(&sung, t + t0) - mean)).clamp(-14.0, 7.0)
    })
    .smoothed(0.15);
    // The string and body don't answer every pitch alike (a low C on the G string speaks
    // louder than a high F): render, measure each note against the voice, and correct with a
    // smooth curve (the corrections glide across the note changes), three times.
    let measure = |x: &[f32], n: &BowNote| {
        let a = ((n.start + 0.06) * SAMPLE_RATE) as usize;
        let b = ((n.start + n.len.min(0.45)) * SAMPLE_RATE) as usize;
        let s = &x[a..b.max(a + 1)];
        10.0 * (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32 + 1e-12).log10()
    };
    let want: Vec<f32> = part
        .iter()
        .map(|n| {
            let m = Curve::new(n.len.min(0.45) - 0.06, |u| voice.at(n.start + 0.06 + u));
            m.v.iter().sum::<f32>() / m.v.len() as f32
        })
        .collect();
    let pitch = Curve::new(seconds, |t| finger(&part, &midis, t));
    // Vibrato: deeper on the long notes, lighter through quick ones, carried across.
    let vib = Curve::new(seconds, |t| {
        let n = part[Bowing::note_at(&part, t)];
        if n.len > 0.6 {
            18.0
        } else {
            9.0
        }
    })
    .smoothed(0.3);
    let mut fix = vec![0f32; part.len()];
    let gain_of = |fix: &[f32]| {
        Curve::new(seconds, |t| voice.at(t) + fix[Bowing::note_at(&part, t)]).smoothed(0.12)
    };
    let mut x = render(&arm, &part, &gain_of(&fix), &pitch, &vib);
    for round in 0..3 {
        let got: Vec<f32> = part.iter().map(|n| measure(&x, n)).collect();
        let mg = got.iter().sum::<f32>() / got.len() as f32;
        let mw = want.iter().sum::<f32>() / want.len() as f32;
        let mut worst = 0f32;
        for i in 0..part.len() {
            let miss = (want[i] - mw) - (got[i] - mg);
            worst = worst.max(miss.abs());
            fix[i] = (fix[i] + 0.8 * miss).clamp(-9.0, 9.0);
        }
        println!("  levels round {round}: worst miss {worst:.1} dB");
        x = render(&arm, &part, &gain_of(&fix), &pitch, &vib);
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
