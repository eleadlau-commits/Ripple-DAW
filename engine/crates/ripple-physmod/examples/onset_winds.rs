//! Note starts, releases and breaths on the winds, before and after. The same two-phrase line on
//! the oboe, the alto sax and the flute: a soft breath entry from silence, tongued notes, a
//! slurred pair, an accent, a phrase-end release, a breath, and a second short phrase. "Before"
//! writes it as the round-three showcase did (straight ramps, every attack alike, a [`Player`] on
//! top); "after" writes it through [`breath::Line`] (pressure built behind the tongue, the tongue
//! released into the reed or jet, breath releases, an inhale) into the models' `play`. Dry and
//! mono: no room. Prints onset measurements for each note (see [`onsets`]); `ONSET_ENV=<note>`
//! also prints that note's first 120 ms of level.
//! `cargo run --release -p ripple-physmod --example onset_winds [folder] [--before]` (default
//! `target/physmod`). `--before` adds the before takes, written the old way and played through
//! whatever models are built (the published before takes came from the round-three code).

use ripple_physmod::breath::{Articulation, Line, Mouth, Written};
use ripple_physmod::flute::{self, Flute};
use ripple_physmod::human::{Note, Phrase, Player};
use ripple_physmod::reed::Breath;
use ripple_physmod::{wav, Oboe, Sax, BLOCK, SAMPLE_RATE};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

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

/// The line: (semitones over the instrument's root, length s, level 0 to 1, articulation).
const LINE: [(i32, f32, f32, Art); 13] = [
    (7, 0.75, 0.38, Art::H),
    (12, 0.35, 0.50, Art::T),
    (14, 0.35, 0.55, Art::D),
    (15, 0.35, 0.58, Art::T),
    (14, 0.50, 0.60, Art::S),
    (12, 0.30, 0.85, Art::T),
    (11, 0.30, 0.60, Art::D),
    (12, 1.00, 0.50, Art::T),
    (0, 0.65, 0.0, Art::Rest),
    (7, 0.35, 0.52, Art::T),
    (8, 0.40, 0.56, Art::S),
    (7, 0.30, 0.50, Art::D),
    (5, 1.10, 0.45, Art::T),
];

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
fn written(notes: &[Placed]) -> (Vec<Written>, Vec<Placed>) {
    let sounding: Vec<Placed> = notes
        .iter()
        .filter(|n| n.art != Art::Rest)
        .copied()
        .collect();
    let w = sounding
        .iter()
        .map(|n| Written {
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
    let b = line.at(t);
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
    let b = line.at(t);
    let Some(k) = b.note else {
        return (flute::Breath::default(), b.mouth);
    };
    let n = sounding[k];
    let breath = flute::Breath {
        pitch_hz: n.hz * (b.cents / 1200.0).exp2(),
        pressure: b.pressure,
        jet_ratio: lips(n.level),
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

/// Roots: the oboe's line around A5, the sax's around E4 (concert), the flute's around A5 to D6.
const OBOE_ROOT: f32 = 440.0;
const SAX_ROOT: f32 = 220.0;
const FLUTE_ROOT: f32 = 587.33;

fn main() -> std::io::Result<()> {
    let dir: PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/physmod".into())
        .into();
    std::fs::create_dir_all(&dir)?;
    let before = std::env::args().any(|a| a == "--before");

    let notes = place(&LINE, OBOE_ROOT);
    let player = Player::new(23);
    if before {
        let mut o = Oboe::default();
        let x = mono(
            total(&notes),
            |b, out| o.process(b, out),
            |t| reed_before(&notes, &player, 5.4, 0.04, t),
        );
        onsets("oboe before", &x, &notes);
        save(&dir, "onset-oboe-before.wav", x)?;
    }
    let (w, sounding) = written(&notes);
    let line = Line::new(&w, 23);
    let mut o = Oboe::default();
    let x = timed("oboe", || {
        o.render_with(total(&notes), |t| {
            reed_after(&notes, (&line, &sounding), &player, (5.4, 0.04), t)
        })
    });
    onsets("oboe after", &x, &notes);
    save(&dir, "onset-oboe-after.wav", x)?;

    let notes = place(&LINE, SAX_ROOT);
    let player = Player::new(37);
    if before {
        let mut s = Sax::default();
        let x = mono(
            total(&notes),
            |b, out| s.process(b, out),
            |t| reed_before(&notes, &player, 5.2, 0.05, t),
        );
        onsets("sax before", &x, &notes);
        save(&dir, "onset-sax-before.wav", x)?;
    }
    let (w, sounding) = written(&notes);
    let line = Line::new(&w, 37);
    let mut s = Sax::default();
    let x = timed("sax", || {
        s.render_with(total(&notes), |t| {
            reed_after(&notes, (&line, &sounding), &player, (5.2, 0.05), t)
        })
    });
    onsets("sax after", &x, &notes);
    save(&dir, "onset-sax-after.wav", x)?;

    let notes = place(&LINE, FLUTE_ROOT);
    let player = Player::new(41);
    if before {
        let mut f = Flute::default();
        let x = mono(
            total(&notes),
            |b, out| f.process(b, out),
            |t| flute_before(&notes, &player, t),
        );
        onsets("flute before", &x, &notes);
        save(&dir, "onset-flute-before.wav", x)?;
        let study = place(&STUDY, 880.0);
        let mut f = Flute::default();
        let x = mono(
            total(&study),
            |b, out| f.process(b, out),
            |t| flute_before(&study, &player, t),
        );
        onsets("flute articulations before", &x, &study);
    }
    let (w, sounding) = written(&notes);
    let line = Line::new(&w, 41);
    let mut f = Flute::default();
    let x = timed("flute", || {
        f.render_with(total(&notes), |t| {
            flute_after(&notes, (&line, &sounding), &player, t)
        })
    });
    onsets("flute after", &x, &notes);
    save(&dir, "onset-flute-after.wav", x)?;
    let study = place(&STUDY, 880.0);
    let (w, sounding) = written(&study);
    let line = Line::new(&w, 43);
    let mut f = Flute::default();
    let x = f.render_with(total(&study), |t| {
        flute_after(&study, (&line, &sounding), &player, t)
    });
    onsets("flute articulations", &x, &study);
    save(&dir, "onset-flute-articulations.wav", x)?;
    Ok(())
}
