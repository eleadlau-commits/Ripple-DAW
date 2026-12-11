//! Traumerei's opening phrase on oboe and flute, dry (built on the onset_winds example). The
//! notes come from the score; their levels and timing from the performance rules in
//! [`expression`] (phrase arches, high-loud, duration contrast, a final ritardando). The oboe
//! tongues softly where a violinist would change bow; the flute slurs the whole phrase, with
//! only a little air as the fingers move. The inhale before the phrase is kept quiet.
//! `cargo run --release -p ripple-physmod --example traumerei_winds [folder]` (default
//! `target/physmod`).

// Built on the onset example, which keeps helpers this piece does not use.
#![allow(dead_code, unused_imports)]

use ripple_physmod::breath::{Articulation, Line, Mouth, Written as Blown};
use ripple_physmod::expression::{perform, Phrasing, Style, Written};
use ripple_physmod::flute::{self, Flute};
use ripple_physmod::human::{Note, Phrase, Player};
use ripple_physmod::reed::Breath;
use ripple_physmod::{wav, Oboe, Sax, BLOCK, SAMPLE_RATE};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

/// The inhale before the phrase, a share of the instruments' own: just audible.
const INHALE: f32 = 0.25;

/// The flute's breath against the line's levels.
const FLUTE_BREATH: f32 = 1.5;

/// Silence before the first note, and after the last, s.
const LEAD: f32 = 0.6;
const TAIL: f32 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Art {
    /// Tongued "t", hard.
    T,
    /// Tongued "d", soft.
    D,
    /// Breath attack "h", no tongue.
    H,
    /// Slurred from the note before.
    S,
    Rest,
}

/// Traumerei's opening phrase (Schumann, Kinderszenen No. 7, public domain), from the score:
/// MIDI pitch and beats. Where a violinist changes bow ([`STROKES`]) an oboist tongues softly.
const SCORE: [(f32, f32, f32); 20] = [
    (60.0, 1.0, -0.2),
    (65.0, 2.5, 0.0),
    (64.0, 0.5, -0.1),
    (65.0, 0.5, 0.0),
    (69.0, 0.5, 0.1),
    (72.0, 0.5, 0.25),
    (77.0, 2.5, 0.45),
    (76.0, 0.5, 0.1),
    (74.0, 0.5, -0.05),
    (72.0, 0.5, -0.1),
    (77.0, 0.5, 0.2),
    (69.0, 0.5, -0.15),
    (70.0, 0.5, -0.05),
    (72.0, 0.5, 0.05),
    (74.0, 0.5, 0.25),
    (65.0, 0.5, 0.2),
    (67.0, 0.5, -0.15),
    (69.0, 0.5, 0.1),
    (72.0, 0.5, 0.0),
    (67.0, 2.0, -0.3),
];

/// The notes that start a new slur group (the violin's bow changes).
const STROKES: [usize; 10] = [0, 1, 2, 6, 7, 9, 11, 15, 17, 19];

/// The phrase performed by the rules in [`expression`] (one four-bar arch over two two-bar
/// ones, cantabile at 56), in semitones over A4 with its articulations: a breath attack to
/// start, then `tongue` at each slur group's start and slurs between (`Art::S` throughout for
/// a fully slurred line).
fn line(tongue: Art) -> Vec<(i32, f32, f32, Art)> {
    let written: Vec<Written> = SCORE
        .iter()
        .map(|&(midi, beats, mark)| Written { midi, beats, mark })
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
        .map(|(i, (&(midi, _, _), p))| {
            let art = if i == 0 {
                Art::H
            } else if STROKES.contains(&i) {
                tongue
            } else {
                Art::S
            };
            (midi as i32 - 69, p.len, p.level, art)
        })
        .collect()
}

/// The flute articulation study: t, d and h twice each, then a slurred pair twice.
const STUDY: [(i32, f32, f32, Art); 20] = [
    (0, 0.6, 0.6, Art::T),
    (0, 0.4, 0.0, Art::Rest),
    (0, 0.6, 0.6, Art::T),
    (0, 0.4, 0.0, Art::Rest),
    (0, 0.6, 0.6, Art::D),
    (0, 0.4, 0.0, Art::Rest),
    (0, 0.6, 0.6, Art::D),
    (0, 0.4, 0.0, Art::Rest),
    (0, 0.6, 0.6, Art::H),
    (0, 0.4, 0.0, Art::Rest),
    (0, 0.6, 0.6, Art::H),
    (0, 0.4, 0.0, Art::Rest),
    (0, 0.5, 0.6, Art::T),
    (2, 0.6, 0.62, Art::S),
    (0, 0.4, 0.0, Art::Rest),
    (2, 0.5, 0.6, Art::D),
    (4, 0.6, 0.62, Art::S),
    (0, 0.4, 0.0, Art::Rest),
    (0, 0.1, 0.0, Art::Rest),
    (0, 0.1, 0.0, Art::Rest),
];

/// A written note, placed: its pitch, start and length, s, level, articulation, and index.
#[derive(Debug, Clone, Copy)]
struct Placed {
    hz: f32,
    start: f32,
    len: f32,
    level: f32,
    art: Art,
    index: u32,
}

fn place(line: &[(i32, f32, f32, Art)], root: f32) -> Vec<Placed> {
    let mut t = LEAD;
    let mut out = Vec::new();
    for (i, &(semis, len, level, art)) in line.iter().enumerate() {
        out.push(Placed {
            hz: root * 2f32.powf(semis as f32 / 12.0),
            start: t,
            len,
            level,
            art,
            index: i as u32,
        });
        t += len;
    }
    out
}

fn total(notes: &[Placed]) -> f32 {
    notes.last().map_or(0.0, |n| n.start + n.len) + TAIL
}

/// The note sounding at `t` (index into `notes`), or `None` in the lead-in or a rest. The last
/// note holds on past its end.
fn at(notes: &[Placed], t: f32) -> Option<usize> {
    let i = notes.iter().rposition(|n| n.start <= t)?;
    (notes[i].art != Art::Rest).then_some(i)
}

/// The phrase a note is in: from the first note after a rest (or the start) to the next rest.
fn phrase_of(notes: &[Placed], i: usize) -> Phrase {
    let first = (0..=i)
        .rev()
        .find(|&j| j == 0 || notes[j - 1].art == Art::Rest);
    let first = first.unwrap_or(0);
    let last = (i..notes.len())
        .find(|&j| j + 1 == notes.len() || notes[j + 1].art == Art::Rest)
        .unwrap_or(i);
    let start = notes[first].start;
    Phrase {
        start,
        len: notes[last].start + notes[last].len - start,
        peak: 0.5,
    }
}

/// Does the breath end with note `i` (the next is a rest, or there is none)?
fn phrase_end(notes: &[Placed], i: usize) -> bool {
    i + 1 == notes.len() || notes[i + 1].art == Art::Rest
}

fn note_of(n: &Placed) -> Note {
    Note {
        index: n.index,
        start: n.start,
        len: n.len,
    }
}

// ---------------------------------------------------------------- before

/// The showcase's breath envelope: tongued notes rise over `attack`, slurred ones carry on; it
/// releases over `release` at the end only if the next note is tongued (or there is none).
fn blow(local: f32, len: f32, tongued: bool, release_here: bool, attack: f32, release: f32) -> f32 {
    let up = if tongued {
        (local / attack).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let down = if release_here {
        ((len - local) / release).clamp(0.0, 1.0)
    } else {
        1.0
    };
    up * down
}

/// The showcase's written fade on a phrase's last note.
fn fade(local: f32, len: f32) -> f32 {
    1.0 - 0.5 * ((local - 0.4) / (len - 0.4).max(0.1)).clamp(0.0, 1.0)
}

/// Before: how the round-three showcase wrote a reed part.
fn reed_before(notes: &[Placed], p: &Player, rate: f32, depth: f32, t: f32) -> Breath {
    let Some(i) = at(notes, t) else {
        return Breath::default();
    };
    let n = notes[i];
    let local = t - n.start;
    let tongued = n.art != Art::S;
    let end = phrase_end(notes, i);
    let release_here = end || notes[i + 1].art != Art::S;
    let attack = 0.03 * p.attack_scale(note_of(&n));
    let f = if end { fade(local, n.len) } else { 1.0 };
    let b = Breath {
        pitch_hz: n.hz,
        pressure: n.level * f * blow(local, n.len, tongued, release_here, attack, 0.06),
        vibrato_hz: rate,
        vibrato_depth: depth,
        ..Default::default()
    };
    p.reed(b, note_of(&n), &phrase_of(notes, i), t)
}

/// The flautist's lips, as the showcase writes them.
fn lips(pressure: f32) -> f32 {
    0.5 * (pressure.max(0.2) / 0.5).powf(0.3)
}

/// Before: how the round-three showcase wrote a flute part.
fn flute_before(notes: &[Placed], p: &Player, t: f32) -> flute::Breath {
    let Some(i) = at(notes, t) else {
        return flute::Breath {
            tongue: 1.0,
            ..Default::default()
        };
    };
    let n = notes[i];
    let local = t - n.start;
    let tongued = n.art != Art::S;
    let end = phrase_end(notes, i);
    let release_here = end || notes[i + 1].art != Art::S;
    let attack = 0.04 * p.attack_scale(note_of(&n));
    let f = if end { fade(local, n.len) } else { 1.0 };
    let b = flute::Breath {
        pitch_hz: n.hz,
        pressure: n.level * f * blow(local, n.len, tongued, release_here, attack, 0.08),
        jet_ratio: lips(n.level * f),
        vibrato_hz: 5.3,
        vibrato_depth: 0.08,
        tongue: if tongued && local < 0.035 { 1.0 } else { 0.0 },
    };
    p.flute(b, note_of(&n), &phrase_of(notes, i), t)
}

// ---------------------------------------------------------------- after

/// The sounding notes (rests left out) as a [`Line`] writes them, and which placed note each is.
fn written(notes: &[Placed]) -> (Vec<Blown>, Vec<Placed>) {
    let sounding: Vec<Placed> = notes
        .iter()
        .filter(|n| n.art != Art::Rest)
        .copied()
        .collect();
    let w = sounding
        .iter()
        .map(|n| Blown {
            start: n.start,
            len: n.len,
            level: n.level,
            art: match n.art {
                Art::T => Articulation::Hard,
                Art::D => Articulation::Soft,
                Art::H => Articulation::Breath,
                _ => Articulation::Slur,
            },
        })
        .collect();
    (w, sounding)
}

/// After: the line breathed through a [`Line`], then the same [`Player`].
fn reed_after(
    notes: &[Placed],
    (line, sounding): (&Line, &[Placed]),
    p: &Player,
    (rate, depth): (f32, f32),
    t: f32,
) -> (Breath, Mouth) {
    let mut b = line.at(t);
    b.mouth.inhale *= INHALE;
    let Some(k) = b.note else {
        return (Breath::default(), b.mouth);
    };
    let n = sounding[k];
    let breath = Breath {
        pitch_hz: n.hz * (b.cents / 1200.0).exp2(),
        pressure: b.pressure,
        vibrato_hz: rate,
        vibrato_depth: depth,
        ..Default::default()
    };
    let i = n.index as usize;
    (
        p.reed(breath, note_of(&n), &phrase_of(notes, i), t),
        b.mouth,
    )
}

/// After: the flute line breathed through a [`Line`], then the same [`Player`].
fn flute_after(
    notes: &[Placed],
    (line, sounding): (&Line, &[Placed]),
    p: &Player,
    t: f32,
) -> (flute::Breath, Mouth) {
    let mut b = line.at(t);
    b.mouth.inhale *= INHALE;
    let Some(k) = b.note else {
        return (flute::Breath::default(), b.mouth);
    };
    let n = sounding[k];
    // A flautist blows a cantabile line fuller than the rules' levels: below about half
    // pressure the flute is mostly breath.
    let g = FLUTE_BREATH;
    let breath = flute::Breath {
        pitch_hz: n.hz * (b.cents / 1200.0).exp2(),
        pressure: b.pressure * g,
        jet_ratio: lips(n.level * g),
        vibrato_hz: 5.3,
        vibrato_depth: 0.08,
        tongue: 0.0,
    };
    let i = n.index as usize;
    (
        p.flute(breath, note_of(&n), &phrase_of(notes, i), t),
        b.mouth,
    )
}

// ---------------------------------------------------------------- measuring

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Solves `a x = b` (n by n, row-major) by Gaussian elimination with partial pivoting.
fn solve(a: &mut [f64], b: &mut [f64], n: usize) {
    for c in 0..n {
        let p = (c..n)
            .max_by(|&i, &j| a[i * n + c].abs().total_cmp(&a[j * n + c].abs()))
            .unwrap();
        if p != c {
            for k in 0..n {
                a.swap(c * n + k, p * n + k);
            }
            b.swap(c, p);
        }
        let d = a[c * n + c];
        if d.abs() < 1e-18 {
            continue;
        }
        for r in c + 1..n {
            let f = a[r * n + c] / d;
            for k in c..n {
                a[r * n + k] -= f * a[c * n + k];
            }
            b[r] -= f * b[c];
        }
    }
    for c in (0..n).rev() {
        let mut s = b[c];
        for k in c + 1..n {
            s -= a[c * n + k] * b[k];
        }
        let d = a[c * n + c];
        b[c] = if d.abs() < 1e-18 { 0.0 } else { s / d };
    }
}

/// The share of `x`'s energy in harmonics of `f0` (a least-squares fit of a sine and cosine at
/// each harmonic below 10 kHz, plus a constant).
fn harmonic_share(x: &[f32], f0: f32) -> f32 {
    let k = ((10_000.0 / f0) as usize).clamp(1, 24);
    let n = 2 * k + 1;
    let mut a = vec![0f64; n * n];
    let mut b = vec![0f64; n];
    let mut row = vec![0f64; n];
    for (i, &v) in x.iter().enumerate() {
        let ph = std::f64::consts::TAU * f0 as f64 * i as f64 / SAMPLE_RATE as f64;
        row[0] = 1.0;
        for h in 1..=k {
            let (s, c) = (h as f64 * ph).sin_cos();
            row[2 * h - 1] = s;
            row[2 * h] = c;
        }
        for r in 0..n {
            b[r] += row[r] * v as f64;
            for c in 0..n {
                a[r * n + c] += row[r] * row[c];
            }
        }
    }
    let rhs = b.clone();
    solve(&mut a, &mut b, n);
    let fit: f64 = b.iter().zip(&rhs).map(|(c, r)| c * r).sum();
    let e: f64 = x.iter().map(|&v| (v as f64).powi(2)).sum();
    (fit / e.max(1e-30)).clamp(0.0, 1.0) as f32
}

/// Noise-to-harmonic ratio, dB, of `x` near `f0` (the best fit within ±50 cents, so a scoop
/// counts as pitch, not noise).
fn nhr(x: &[f32], f0: f32) -> f32 {
    let best = (-10..=10)
        .map(|c| harmonic_share(x, f0 * (c as f32 * 5.0 / 1200.0).exp2()))
        .fold(0f32, f32::max);
    10.0 * ((1.0 - best).max(1e-6) / best.max(1e-6)).log10()
}

/// The pitch of `x` near `f0` (within about ±2 semitones): normalised autocorrelation, the best
/// lag interpolated.
fn pitch(x: &[f32], f0: f32) -> f32 {
    let one = SAMPLE_RATE / f0;
    let (lo, hi) = ((one / 1.13) as usize, (one * 1.13) as usize + 1);
    let corr = |lag: usize| -> f32 {
        let (a, b) = (&x[..x.len() - lag], &x[lag..]);
        let ab: f32 = a.iter().zip(b).map(|(p, q)| p * q).sum();
        let aa: f32 = a.iter().map(|p| p * p).sum();
        let bb: f32 = b.iter().map(|q| q * q).sum();
        ab / (aa * bb).sqrt().max(1e-20)
    };
    let (mut lag, mut best) = (lo, f32::MIN);
    for l in lo..=hi {
        let c = corr(l);
        if c > best {
            (lag, best) = (l, c);
        }
    }
    let (a, b, c) = (corr(lag - 1), best, corr(lag + 1));
    let den = a - 2.0 * b + c;
    let shift = if den.abs() > 1e-9 {
        (0.5 * (a - c) / den).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    SAMPLE_RATE / (lag as f32 + shift)
}

/// One note's onset, measured from its written start.
#[derive(Debug, Clone, Copy)]
struct Onset {
    /// Noise-to-harmonic ratio, dB, over the first 20, 50, 100 and 200 ms.
    nhr: [f32; 4],
    /// Time to 90 % of the note's steady level, ms.
    rise_ms: f32,
    /// Largest pitch deviation from the settled pitch over 15 to 100 ms, cents.
    dev: f32,
    /// The settled pitch (150 ms on) against the written one, cents.
    tune: f32,
    /// Noise-to-harmonic ratio, dB, once settled (150 ms on).
    steady: f32,
}

fn sec(t: f32) -> usize {
    (t * SAMPLE_RATE) as usize
}

fn measure(x: &[f32], n: &Placed) -> Onset {
    let s = sec(n.start);
    let early = [0.02, 0.05, 0.1, 0.2].map(|w| nhr(&x[s..s + sec(w)], n.hz));
    let steady_end = (n.start + n.len.min(0.36) - 0.06).max(n.start + 0.2);
    let steady = rms(&x[sec(n.start + 0.15)..sec(steady_end)]);
    let frame = sec(0.002);
    let rise_ms = (0..)
        .map(|k| s + k * frame)
        .take_while(|&i| i + 2 * frame < sec(steady_end))
        .find(|&i| rms(&x[i..i + 2 * frame]) >= 0.9 * steady)
        .map_or(f32::NAN, |i| (i - s + frame) as f32 / SAMPLE_RATE * 1e3);
    let settled = pitch(&x[sec(n.start + 0.15)..sec(steady_end)], n.hz);
    let win = sec(0.015);
    let mut dev = 0f32;
    let mut i = s + sec(0.015);
    while i + win <= s + sec(0.1) {
        let w = &x[i..i + win];
        if rms(w) > 0.15 * steady {
            let c = 1200.0 * (pitch(w, settled) / settled).log2();
            if c.abs() > dev.abs() {
                dev = c;
            }
        }
        i += sec(0.005);
    }
    if std::env::var("ONSET_ENV").is_ok_and(|v| v == n.index.to_string()) {
        let e: Vec<String> = (0..60)
            .map(|k| {
                let i = s + k * frame;
                format!("{:.0}", 20.0 * (rms(&x[i..i + frame]) / steady).log10())
            })
            .collect();
        println!("    env/2ms dB re steady: {}", e.join(" "));
    }
    Onset {
        nhr: early,
        rise_ms,
        dev,
        tune: 1200.0 * (settled / n.hz).log2(),
        steady: nhr(&x[sec(n.start + 0.15)..sec(steady_end)], settled),
    }
}

fn mean_sd(v: &[f32]) -> (f32, f32) {
    let n = v.len().max(1) as f32;
    let m = v.iter().sum::<f32>() / n;
    let var = v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / n;
    (m, var.sqrt())
}

/// Measures every note of `notes` in `x`, prints a line per note, and a summary for attacks
/// and for slurs.
fn onsets(label: &str, x: &[f32], notes: &[Placed]) {
    println!("{label}");
    println!("  note art    nhr20  nhr50 nhr100 nhr200  rise ms  dev100 c  tune c  steady");
    let mut rows: Vec<(Art, Onset)> = Vec::new();
    for n in notes.iter().filter(|n| n.art != Art::Rest) {
        let o = measure(x, n);
        println!(
            "  {:4} {:?}    {:6.1} {:6.1} {:6.1} {:6.1}  {:7.1}  {:8.1}  {:6.1}  {:6.1}",
            n.index,
            n.art,
            o.nhr[0],
            o.nhr[1],
            o.nhr[2],
            o.nhr[3],
            o.rise_ms,
            o.dev,
            o.tune,
            o.steady
        );
        rows.push((n.art, o));
    }
    for (name, slur) in [("attacks", false), ("slurs", true)] {
        let pick: Vec<Onset> = rows
            .iter()
            .filter(|r| (r.0 == Art::S) == slur)
            .map(|r| r.1)
            .collect();
        if pick.is_empty() {
            continue;
        }
        let col = |f: &dyn Fn(&Onset) -> f32| {
            let (m, s) = mean_sd(&pick.iter().map(f).collect::<Vec<_>>());
            format!("{m:6.1}±{s:<4.1}")
        };
        println!(
            "  {name:7} nhr20 {} nhr50 {} nhr100 {} nhr200 {} rise {} dev {} steady {} |tune| max {:.1}",
            col(&|o| o.nhr[0]),
            col(&|o| o.nhr[1]),
            col(&|o| o.nhr[2]),
            col(&|o| o.nhr[3]),
            col(&|o| o.rise_ms),
            col(&|o| o.dev.abs()),
            col(&|o| o.steady),
            pick.iter().map(|o| o.tune.abs()).fold(0f32, f32::max),
        );
    }
}

// ---------------------------------------------------------------- rendering

fn mono<G>(
    seconds: f32,
    mut process: impl FnMut(&G, &mut [f32]),
    at: impl Fn(f32) -> G,
) -> Vec<f32> {
    let n = (seconds * SAMPLE_RATE) as usize;
    let mut out = vec![0.0; n];
    for (i, block) in out.chunks_mut(BLOCK).enumerate() {
        process(&at((i * BLOCK) as f32 / SAMPLE_RATE), block);
    }
    out
}

/// Runs `render`, printing its CPU time as a share of the audio's length.
fn timed(label: &str, render: impl FnOnce() -> Vec<f32>) -> Vec<f32> {
    let t = std::time::Instant::now();
    let x = render();
    let cpu = t.elapsed().as_secs_f32() / (x.len() as f32 / SAMPLE_RATE);
    println!("{label}: {:.2} % of one core per voice", 100.0 * cpu);
    x
}

fn save(dir: &Path, name: &str, mut x: Vec<f32>) -> std::io::Result<()> {
    wav::normalize(&mut x, 0.89);
    let path = dir.join(name);
    wav::write(BufWriter::new(File::create(&path)?), &x)?;
    println!("wrote {}", path.display());
    Ok(())
}

fn main() -> std::io::Result<()> {
    let dir: PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/physmod".into())
        .into();
    std::fs::create_dir_all(&dir)?;
    let oboe_line = line(Art::D);
    let notes = place(&oboe_line, 440.0);
    let player = Player::new(23);
    let (w, sounding) = written(&notes);
    let line_o = Line::new(&w, 23);
    let mut o = Oboe::default();
    let x = o.render_with(total(&notes), |t| {
        reed_after(&notes, (&line_o, &sounding), &player, (5.2, 0.035), t)
    });
    onsets("traumerei oboe", &x, &notes);
    save(&dir, "traumerei-oboe-dry.wav", x)?;

    // The flute fully slurred, the fingers' air kept small: a singing line, no attack on
    // every note.
    let flute_line = line(Art::S);
    let notes = place(&flute_line, 880.0);
    let player = Player::new(41);
    let (w, sounding) = written(&notes);
    let line_f = Line::new(&w, 41);
    let mut f = Flute::default();
    f.voice.spec.finger_air = 0.1;
    let x = f.render_with(total(&notes), |t| {
        flute_after(&notes, (&line_f, &sounding), &player, t)
    });
    onsets("traumerei flute", &x, &notes);
    save(&dir, "traumerei-flute-dry.wav", x)?;
    Ok(())
}
