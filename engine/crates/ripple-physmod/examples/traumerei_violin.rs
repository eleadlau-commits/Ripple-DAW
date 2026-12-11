//! Traumerei's opening phrase on the violin, dry and with the room (built on the onset_strings
//! example). The notes come from the score; their levels and timing from the performance rules
//! in [`expression`]; the bow is distributed over the strokes ([`distribute`]): each stroke has
//! one bow's length to spend, so its speed follows from its length, and the sounding point and
//! weight move to keep the level, the way a player plans a slow phrase. Prints the performed
//! notes, each note's bow, and its onset numbers.
//! `cargo run --release -p ripple-physmod --example traumerei_violin [folder]`.

// Built on the onset example, which keeps helpers this piece does not use.
#![allow(dead_code, unused_imports)]

use ripple_physmod::body::Body;
use ripple_physmod::bowed::Bowed;
use ripple_physmod::bowing::{distribute, Articulation, BowNote, BowSpec, Bowing};
use ripple_physmod::expression::{perform, Phrasing, Style, Written};
use ripple_physmod::human::Player;
use ripple_physmod::section::{scaled_body, Kind};
use ripple_physmod::{wav, Violin, SAMPLE_RATE};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- the phrase

/// How a note begins.
#[derive(Debug, Clone, Copy, PartialEq)]
enum How {
    /// From silence: the bow lands (or starts on the string).
    Enter,
    /// A quick bow change.
    Detache,
    /// A smooth bow change.
    Legato,
    /// Pressure first, then the bow moves: an accent with a bite.
    Martele,
    /// Same bow, the finger changes.
    Slur,
}

/// One written note: pitch, length (s), level (0 to 1), how it begins, and whether the bow
/// lifts at its end (then a rest of [`REST`] s).
#[derive(Debug, Clone, Copy)]
struct N {
    hz: f32,
    len: f32,
    level: f32,
    how: How,
    lift: bool,
}

const fn n(hz: f32, len: f32, level: f32, how: How, lift: bool) -> N {
    N {
        hz,
        len,
        level,
        how,
        lift,
    }
}

/// The rest after a lifted note, s.
const REST: f32 = 0.6;

/// The opening phrase of Schumann's Traumerei (Kinderszenen No. 7, public domain), from the
/// score: MIDI pitch, beats, and the bowing (a fingering-free violin bowing of the piano
/// line's slurs). The pickup C, the long F, the rise to the held F, the sequence through
/// A-B flat-C-D, F-G, and the half close on A-C-G.
const SCORE: [(f32, f32, f32, How); 20] = [
    (60.0, 1.0, -0.2, How::Enter),
    (65.0, 2.5, 0.0, How::Legato),
    (64.0, 0.5, -0.1, How::Legato),
    (65.0, 0.5, 0.0, How::Slur),
    (69.0, 0.5, 0.1, How::Slur),
    (72.0, 0.5, 0.25, How::Slur),
    (77.0, 2.5, 0.45, How::Legato),
    (76.0, 0.5, 0.1, How::Legato),
    (74.0, 0.5, -0.05, How::Slur),
    (72.0, 0.5, -0.1, How::Legato),
    (77.0, 0.5, 0.2, How::Slur),
    (69.0, 0.5, -0.15, How::Legato),
    (70.0, 0.5, -0.05, How::Slur),
    (72.0, 0.5, 0.05, How::Slur),
    (74.0, 0.5, 0.25, How::Slur),
    (65.0, 0.5, 0.2, How::Legato),
    (67.0, 0.5, -0.15, How::Slur),
    (69.0, 0.5, 0.1, How::Legato),
    (72.0, 0.5, 0.0, How::Slur),
    (67.0, 2.0, -0.3, How::Legato),
];

/// The phrase as performed by the rules in [`expression`]: the four bars as one arch, the
/// two-bar halves as smaller ones, a cantabile style at 56 to the quarter.
fn traumerei() -> Vec<N> {
    let written: Vec<Written> = SCORE
        .iter()
        .map(|&(midi, beats, mark, _)| Written { midi, beats, mark })
        .collect();
    let played = perform(
        &written,
        &[
            Phrasing {
                starts: &[0],
                weight: 1.0,
            },
            Phrasing {
                starts: &[0, 9],
                weight: 0.5,
            },
        ],
        &Style::singing(56.0),
    );
    SCORE
        .iter()
        .zip(&played)
        .enumerate()
        .map(|(i, (&(midi, _, _, how), p))| {
            let hz = 440.0 * ((midi - 69.0) / 12.0).exp2();
            n(hz, p.len, p.level, how, i + 1 == SCORE.len())
        })
        .collect()
}

/// Each note's start, s.
fn starts(part: &[N]) -> Vec<f32> {
    let mut t = 0.0;
    part.iter()
        .map(|n| {
            let s = t;
            t += n.len + if n.lift { REST } else { 0.0 };
            s
        })
        .collect()
}

/// The part's length with a tail for the last note to ring, s.
fn length(part: &[N]) -> f32 {
    starts(part).last().unwrap() + part.last().unwrap().len + 1.2
}

// ---------------------------------------------------------------- measuring onsets

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Noise-to-harmonic ratio, dB, of `x` (Hann-windowed): the energy away from the harmonics of
/// `f0` against the energy near them (within 3 % or two and a half bins, whichever is wider),
/// up to 8 kHz.
fn nhr(x: &[f32], f0: f32) -> f32 {
    let len = x.len();
    // Harmonics must be resolved: a Hann window's main lobe (two bins either side) inside a
    // third of the spacing.
    if 2.0 * SAMPLE_RATE / len as f32 > 0.3 * f0 {
        return f32::NAN;
    }
    let w: Vec<f32> = (0..len)
        .map(|i| {
            let h = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / len as f32).cos();
            h * x[i]
        })
        .collect();
    let bin = SAMPLE_RATE / len as f32;
    let (mut harm, mut noise) = (1e-20f64, 1e-20f64);
    let mut f = 0.5 * f0;
    while f < 8000.0 {
        // A DFT bin at f (any f: a single-frequency correlation).
        let (mut re, mut im) = (0f64, 0f64);
        let wstep = std::f64::consts::TAU * f as f64 / SAMPLE_RATE as f64;
        for (i, v) in w.iter().enumerate() {
            let ph = wstep * i as f64;
            re += *v as f64 * ph.cos();
            im += *v as f64 * ph.sin();
        }
        let e = re * re + im * im;
        let k = (f / f0).round().max(1.0);
        let near = (f - k * f0).abs() <= (0.03 * k * f0).max(2.5 * bin);
        if near {
            harm += e;
        } else {
            noise += e;
        }
        f += bin * 0.5;
    }
    (10.0 * (noise / harm).log10()) as f32
}

/// The pitch of a short frame `x` near `f0`, Hz (one period's lag, interpolated), or None if
/// it isn't periodic enough.
fn frame_pitch(x: &[f32], f0: f32) -> Option<f32> {
    let one = SAMPLE_RATE / f0;
    let (lo, hi) = ((one * 0.94) as usize, (one * 1.06) as usize + 1);
    if hi + 2 >= x.len() {
        return None;
    }
    let corr = |lag: usize| -> f32 {
        let (a, b) = (&x[..x.len() - lag], &x[lag..]);
        let num: f32 = a.iter().zip(b).map(|(p, q)| p * q).sum();
        let den = (a.iter().map(|v| v * v).sum::<f32>() * b.iter().map(|v| v * v).sum::<f32>())
            .sqrt()
            .max(1e-20);
        num / den
    };
    let (mut lag, mut best) = (lo, f32::MIN);
    for l in lo..=hi {
        let c = corr(l);
        if c > best {
            (lag, best) = (l, c);
        }
    }
    if best < 0.5 || lag == lo || lag == hi {
        return None;
    }
    let (a, b, c) = (corr(lag - 1), best, corr(lag + 1));
    let shift = 0.5 * (a - c) / (a - 2.0 * b + c);
    Some(SAMPLE_RATE / (lag as f32 + shift))
}

/// What one note's start measures.
#[derive(Debug, Clone, Copy, Default)]
struct Onset {
    /// Noise-to-harmonic ratio over the first 20, 50, 100 and 200 ms, dB.
    nhr: [f32; 4],
    /// Time to reach 90 % of the steady level, ms.
    t90: f32,
    /// The largest pitch deviation 10 to 100 ms in, cents.
    dev: f32,
    /// The mean pitch from 150 ms in to the note's end, cents from written.
    tune: f32,
    /// The note's level (RMS from 100 ms in to its end), dB.
    level: f32,
}

/// Measures the note at `start` (s) lasting `len` s, written at `hz`; its tuning is read up to
/// `cut` s before its end (clear of a bow change or a martelé's stop).
fn onset(x: &[f32], start: f32, len: f32, hz: f32, cut: f32) -> Onset {
    let s = (start * SAMPLE_RATE) as usize;
    let e = ((start + len) * SAMPLE_RATE) as usize;
    let ms = |m: f32| (m * 0.001 * SAMPLE_RATE) as usize;
    let mut o = Onset::default();
    for (k, m) in [20.0, 50.0, 100.0, 200.0].iter().enumerate() {
        o.nhr[k] = nhr(&x[s..(s + ms(*m)).min(x.len())], hz);
    }
    // Steady level: the RMS from 150 ms (or a third of the note) to 50 ms before the end.
    let a = s + ms(150.0).min((e - s) / 3);
    let steady = rms(&x[a..e.saturating_sub(ms(50.0)).max(a + ms(20.0))]);
    o.level = 20.0 * rms(&x[(s + ms(100.0)).min(e - 1)..e]).max(1e-9).log10();
    // 90 %: 5 ms windows (two periods at 440 Hz; four at low pitches) every ms, from the
    // trough in the first 50 ms (a bow change's dip, where the last note lets go), the first
    // at or above 0.9 of steady.
    let win = ms(5.0).max((2.0 * SAMPLE_RATE / hz) as usize);
    let env = |p: usize| rms(&x[p..p + win]);
    let trough = (0..50)
        .map(|j| s + j * ms(1.0))
        .min_by(|&a, &b| env(a).total_cmp(&env(b)))
        .unwrap();
    o.t90 = (0..)
        .map(|j| trough + j * ms(1.0))
        .take_while(|&p| p + win < e)
        .find(|&p| env(p) >= 0.9 * steady)
        .map_or(len * 1000.0, |p| (p - s) as f32 * 1000.0 / SAMPLE_RATE);
    // Pitch: 20 ms frames every 5 ms.
    let frame = ms(20.0).max((4.0 * SAMPLE_RATE / hz) as usize);
    let cents = |p: usize| frame_pitch(&x[p..p + frame], hz).map(|f| 1200.0 * (f / hz).log2());
    o.dev = (0..)
        .map(|j| s + ms(10.0) + j * ms(5.0))
        .take_while(|&p| p + frame <= s + ms(100.0) + frame / 2 && p + frame < e)
        .filter_map(cents)
        .fold(0f32, |m, c| if c.abs() > m.abs() { c } else { m });
    let late: Vec<f32> = (0..)
        .map(|j| s + ms(150.0) + j * ms(5.0))
        // Clear of the note's end, where the bow turns or stops.
        .take_while(|&p| p + frame + ms(1000.0 * cut) < e)
        .filter_map(cents)
        .collect();
    o.tune = if late.is_empty() {
        f32::NAN
    } else {
        late.iter().sum::<f32>() / late.len() as f32
    };
    o
}

fn mean_sd(v: &[f32]) -> (f32, f32) {
    let v: Vec<f32> = v.iter().cloned().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return (f32::NAN, f32::NAN);
    }
    let m = v.iter().sum::<f32>() / v.len() as f32;
    let var = v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len().max(1) as f32;
    (m, var.sqrt())
}

/// Measures every note of `part` in `x` and prints a table and the means and spreads.
fn report(name: &str, part: &[N], x: &[f32]) -> Vec<Onset> {
    let st = starts(part);
    println!("{name}");
    println!(" #  how      Hz   nhr20 nhr50 nhr100 nhr200   t90  dev100  tune   level");
    let mut all = Vec::new();
    for (i, n) in part.iter().enumerate() {
        // Before a martelé the bow stops (and the stopped bow's string segments ring).
        let cut = match part.get(i + 1) {
            Some(m) if m.how == How::Martele => 0.14,
            _ => 0.05,
        };
        let o = onset(x, st[i], n.len, n.hz, cut);
        println!(
            "{i:2} {:8} {:4.0} {:6.1} {:5.1} {:6.1} {:6.1} {:5.0} {:7.1} {:5.1} {:7.1}",
            format!("{:?}", n.how),
            n.hz,
            o.nhr[0],
            o.nhr[1],
            o.nhr[2],
            o.nhr[3],
            o.t90,
            o.dev,
            o.tune,
            o.level
        );
        if n.lift {
            // The ring after the bow leaves: 20 ms windows 30 and 200 ms after, against the
            // note's level.
            let e = ((st[i] + n.len) * SAMPLE_RATE) as usize;
            let w = |ms: usize| {
                let a = e + ms * 48;
                20.0 * rms(&x[a..(a + 960).min(x.len())]).max(1e-9).log10() - o.level
            };
            println!(
                "   release: {:.1} dB at 30 ms, {:.1} dB at 200 ms, {:.1} dB at 500 ms",
                w(30),
                w(200),
                w(500)
            );
        }
        all.push(o);
    }
    let col = |f: &dyn Fn(&Onset) -> f32| mean_sd(&all.iter().map(f).collect::<Vec<_>>());
    let p = |label: &str, (m, s): (f32, f32)| print!("{label} {m:.1}±{s:.1}  ");
    p("nhr20", col(&|o| o.nhr[0]));
    p("nhr50", col(&|o| o.nhr[1]));
    p("nhr100", col(&|o| o.nhr[2]));
    p("nhr200", col(&|o| o.nhr[3]));
    p("t90", col(&|o| o.t90));
    p("|dev|", col(&|o| o.dev.abs()));
    p("|tune|", col(&|o| o.tune.abs()));
    println!();
    all
}

/// Writes `x` normalized to `dir/name`.
fn save(dir: &Path, name: &str, mut x: Vec<f32>) -> std::io::Result<()> {
    wav::normalize(&mut x, 0.89);
    let path = dir.join(name);
    wav::write(BufWriter::new(File::create(&path)?), &x)?;
    println!("wrote {}", path.display());
    Ok(())
}

/// Up and down bows compared: the same A4, re-bowed eight times (the first lands, odd notes are
/// up-bows), at two levels.
const UPDOWN: [N; 16] = {
    let mut p = [n(440.0, 0.5, 0.6, How::Detache, false); 16];
    p[0].how = How::Enter;
    let mut i = 8;
    while i < 16 {
        p[i].level = 0.3;
        p[i].hz = 659.25;
        i += 1;
    }
    p[7].lift = true;
    p[8].how = How::Enter;
    p
};

/// Down-bow minus up-bow level, dB, from [`report`]'s numbers of [`UPDOWN`] (first notes left
/// out: they land).
fn updown(o: &[Onset]) -> f32 {
    let (mut d, mut u) = (Vec::new(), Vec::new());
    for (i, x) in o.iter().enumerate() {
        if i % 8 == 0 {
            continue;
        }
        if i % 2 == 0 {
            d.push(x.level)
        } else {
            u.push(x.level)
        }
    }
    mean_sd(&d).0 - mean_sd(&u).0
}

// ---------------------------------------------------------------- after: the bowing arm

/// The part as [`BowNote`]s for the bowing arm.
fn bow_notes(part: &[N]) -> Vec<BowNote> {
    let st = starts(part);
    part.iter()
        .zip(&st)
        .map(|(n, &start)| BowNote {
            pitch_hz: n.hz,
            start,
            len: n.len,
            level: n.level,
            how: match n.how {
                How::Enter => Articulation::Enter,
                How::Detache => Articulation::Detache,
                How::Legato => Articulation::Legato,
                How::Martele => Articulation::Martele,
                How::Slur => Articulation::Slur,
            },
            lift: n.lift,
            plan: None,
        })
        .collect()
}

/// Renders `part` dry through a [`Bowing`] arm and a [`Player`] on `string` into `body`.
fn render_after(part: &[N], spec: BowSpec, mut string: Bowed, mut body: Body) -> Vec<f32> {
    let mut notes = bow_notes(part);
    let arm = Bowing::new(spec, 11);
    // The bow distributed over the strokes: bow speed from each stroke's length, the sounding
    // point and weight following to keep the level.
    distribute(&arm, &mut notes);
    if notes.len() == SCORE.len() {
        for &(i, lean) in &LEANS {
            if let Some(p) = notes[i].plan.as_mut() {
                p.slope = lean;
            }
        }
    }
    for (i, n) in notes.iter().enumerate() {
        if let Some(p) = n.plan {
            println!(
                "  bow {i:2}: {:.3} m/s at {:.3} of the string, {:.2} N, lean {:+.2}",
                p.speed, p.position, p.force, p.slope
            );
        }
    }
    arm.render(
        &notes,
        &Player::new(11),
        &mut string,
        &mut body,
        length(part),
    )
}

fn violin_after(part: &[N]) -> Vec<f32> {
    let v = Violin::default();
    render_after(part, BowSpec::violin(), v.string, v.body)
}

/// The violin with the whole range a soloist uses, pianissimo to forte: a slower, lighter bow
/// further out for the soft end, a faster, heavier one nearer the bridge for the loud.
fn soloist() -> BowSpec {
    BowSpec {
        speed: (0.07, 0.32),
        force: (0.14, 0.75),
        position: (0.13, 0.08),
        ..BowSpec::violin()
    }
}

/// Where the bow leans through a long note, against the planner's guess from the next note:
/// the long F grows into the rise (the hairpin under bar 1), the high F carries and then
/// falls away, the last G fades.
const LEANS: [(usize, f32); 3] = [(1, 0.45), (6, -0.3), (19, -0.6)];

fn cello_after(part: &[N]) -> Vec<f32> {
    render_after(
        part,
        BowSpec::cello(),
        Bowed::new(Kind::Cello.string(), Kind::Cello.lowest_hz()),
        Body::modal(&scaled_body(Kind::Cello.body_scale()), 0.15),
    )
}

/// Four groups, each played four times on a rising line, with a lift and a rest between
/// groups: legato bow changes, détaché, martelé, and slurred pairs (re-bowed in pairs).
fn articulations() -> Vec<N> {
    let line = [
        440.0, 493.88, 554.37, 587.33, 659.25, 587.33, 554.37, 493.88,
    ];
    let mut p = Vec::new();
    for how in [How::Legato, How::Detache, How::Martele, How::Slur] {
        let len = match how {
            How::Legato => 0.5,
            How::Slur => 0.3,
            _ => 0.32,
        };
        for (j, &hz) in line.iter().enumerate() {
            let h = if j == 0 {
                How::Enter
            } else if how == How::Slur {
                if j % 2 == 1 {
                    How::Slur
                } else {
                    How::Detache
                }
            } else {
                how
            };
            let h = if how == How::Martele && j == 0 {
                How::Martele
            } else {
                h
            };
            p.push(n(hz, len, 0.6, h, j == line.len() - 1));
        }
    }
    p
}

fn with_room(x: &[f32]) -> (Vec<f32>, Vec<f32>) {
    use ripple_physmod::room::{Room, RoomSpec};
    let tail = (2.5 * SAMPLE_RATE) as usize;
    let mut room = Room::new(RoomSpec::chamber());
    let n = x.len() + tail;
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut src = x.to_vec();
    src.resize(n, 0.0);
    for ((s, bl), br) in src
        .chunks(128)
        .zip(l.chunks_mut(128))
        .zip(r.chunks_mut(128))
    {
        room.add(s, 0.0, 0.35, bl, br);
        room.finish(bl, br);
    }
    let peak = l
        .iter()
        .chain(&r)
        .fold(0f32, |m, v| m.max(v.abs()))
        .max(1e-9);
    for v in l.iter_mut().chain(r.iter_mut()) {
        *v *= 0.89 / peak;
    }
    (l, r)
}

fn main() -> std::io::Result<()> {
    let dir: PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/physmod".into())
        .into();
    std::fs::create_dir_all(&dir)?;
    let phrase = traumerei();
    for (i, n) in phrase.iter().enumerate() {
        println!(
            "  note {i:2}: {:7.2} Hz {:5.2} s level {:.2}",
            n.hz, n.len, n.level
        );
    }
    let x = {
        let v = Violin::default();
        render_after(&phrase, soloist(), v.string, v.body)
    };
    report("traumerei violin", &phrase, &x);
    let (l, r) = with_room(&x);
    let path = dir.join("traumerei-violin-room.wav");
    wav::write_stereo(BufWriter::new(File::create(&path)?), &l, &r)?;
    println!("wrote {}", path.display());
    save(&dir, "traumerei-violin-dry.wav", x)?;
    Ok(())
}
