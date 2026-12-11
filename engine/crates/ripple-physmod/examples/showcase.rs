//! Before and after: the same short phrase on each instrument, played twice. "Before" is how the
//! other examples write a part (clean ramps, vibrato on cue at one fixed rate, every attack alike;
//! dry, close, mono). "After" is the same part through a [`Player`] (wander, vibrato onset and
//! drift, pitch settling, varied attacks, phrase shaping) and placed on a stage in a [`Room`].
//! `cargo run --release -p ripple-physmod --example showcase [folder]` (default `target/physmod`).

use ripple_physmod::bowed::Gesture;
use ripple_physmod::flute::{self, Flute};
use ripple_physmod::human::{Note, Phrase, Player};
use ripple_physmod::reed::Breath;
use ripple_physmod::room::{Room, RoomSpec};
use ripple_physmod::section::{Kind, Seating, Section};
use ripple_physmod::{wav, Oboe, Sax, Violin, BLOCK, SAMPLE_RATE};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

/// Room left after the last note for it to ring, s.
const TAIL: f32 = 1.8;

/// Which note of `lens` (lengths, s) `t` falls in: `(index, start, length)`. The last note
/// holds on past its end.
fn find(lens: impl Iterator<Item = f32>, t: f32) -> (usize, f32, f32) {
    let (mut start, mut last) = (0.0, (0, 0.0, 0.0));
    for (i, len) in lens.enumerate() {
        last = (i, start, len);
        if t < start + len {
            break;
        }
        start += len;
    }
    last
}

/// The written vibrato onset the other examples use: a straight ramp from `delay` over `grow`.
fn ramp(local: f32, delay: f32, grow: f32) -> f32 {
    ((local - delay) / grow).clamp(0.0, 1.0)
}

/// A bow stroke's speed: up over `attack` s, held, and away over the last 0.15 s of `len`.
fn stroke(t: f32, len: f32, speed: f32, attack: f32) -> f32 {
    let up = (t / attack).clamp(0.0, 1.0);
    let down = ((len - t) / 0.15).clamp(0.0, 1.0);
    speed * up * down
}

/// A breath's envelope for one note: tongued notes rise over `attack`, slurred ones carry on;
/// it releases over `release` at the end only if the next note is tongued (or there is none).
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

// ---------------------------------------------------------------- violin (solo and section)

/// A singing D major line climbing to B5 and settling home: (Hz, length s, level 0 to 1). The
/// levels are the written hairpin, p up to f and back.
const VIOLIN: [(f32, f32, f32); 10] = [
    (440.00, 0.5, 0.40),
    (587.33, 0.5, 0.48),
    (739.99, 0.5, 0.58),
    (880.00, 1.2, 0.75),
    (987.77, 0.6, 0.95),
    (880.00, 0.6, 0.85),
    (783.99, 0.5, 0.70),
    (739.99, 0.5, 0.60),
    (659.25, 0.6, 0.50),
    (587.33, 2.0, 0.40),
];

fn violin(t: f32, who: Option<&Player>) -> Gesture {
    let (i, start, len) = find(VIOLIN.iter().map(|n| n.1), t);
    let (hz, _, level) = VIOLIN[i];
    let local = t - start;
    let last = i == VIOLIN.len() - 1;
    let dir = if i % 2 == 0 { 1.0 } else { -1.0 };
    let note = Note {
        index: i as u32,
        start,
        len,
    };
    let attack = 0.06 * who.map_or(1.0, |p| p.attack_scale(note));
    let g = Gesture {
        pitch_hz: hz,
        bow_speed: dir
            * stroke(
                local,
                len + 0.15 * (!last) as u8 as f32,
                0.12 + 0.15 * level,
                attack,
            ),
        bow_force: 0.22 + 0.4 * level,
        bow_position: 0.12 - 0.03 * level,
        vibrato_hz: 5.6,
        vibrato_cents: 20.0,
        ..Default::default()
    };
    match who {
        None => Gesture {
            vibrato_cents: g.vibrato_cents * ramp(local, 0.15, 0.3),
            ..g
        },
        Some(p) => p.bowed(g, note, &phrase_of(VIOLIN.iter().map(|n| n.1), 0.5), t),
    }
}

/// The whole part as one phrase peaking at `peak`.
fn phrase_of(lens: impl Iterator<Item = f32>, peak: f32) -> Phrase {
    Phrase {
        start: 0.0,
        len: lens.sum(),
        peak,
    }
}

// ---------------------------------------------------------------- oboe

/// A plaintive A minor line, mostly slurred: (Hz, length s, level, tongued).
const OBOE: [(f32, f32, f32, bool); 10] = [
    (659.25, 0.6, 0.45, true),
    (880.00, 0.4, 0.50, false),
    (987.77, 0.4, 0.56, false),
    (1046.50, 1.0, 0.70, false),
    (987.77, 0.4, 0.66, true),
    (880.00, 0.4, 0.62, false),
    (830.61, 0.5, 0.56, false),
    (880.00, 0.6, 0.52, false),
    (659.25, 0.5, 0.48, true),
    (440.00, 2.2, 0.42, false),
];

/// A reed part (oboe or sax): `notes` as (Hz, length, level, tongued), with vibrato at `rate`
/// and `depth`, and growl on notes whose level is marked by `growl`.
fn reed_part(
    notes: &[(f32, f32, f32, bool)],
    growl: Option<usize>,
    rate: f32,
    depth: f32,
    t: f32,
    who: Option<&Player>,
) -> Breath {
    let (i, start, len) = find(notes.iter().map(|n| n.1), t);
    let (hz, _, level, tongued) = notes[i];
    let local = t - start;
    let last = i == notes.len() - 1;
    let release_here = last || notes[i + 1].3;
    let note = Note {
        index: i as u32,
        start,
        len,
    };
    let attack = 0.03 * who.map_or(1.0, |p| p.attack_scale(note));
    // The last note fades from its middle, as written.
    let fade = if last {
        1.0 - 0.6 * ((local - 0.6) / (len - 0.6)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let b = Breath {
        pitch_hz: hz,
        pressure: level * fade * blow(local, len, tongued, release_here, attack, 0.06),
        vibrato_hz: rate,
        vibrato_depth: depth,
        growl_hz: 42.0,
        growl: if growl == Some(i) { 0.8 } else { 0.0 },
    };
    match who {
        // As the examples write it: vibrato only on long notes, ramped in on cue.
        None => Breath {
            vibrato_depth: if len > 0.9 {
                depth * ramp(local, 0.4, 0.4)
            } else {
                0.0
            },
            ..b
        },
        Some(p) => p.reed(b, note, &phrase_of(notes.iter().map(|n| n.1), 0.45), t),
    }
}

// ---------------------------------------------------------------- alto sax

/// A bluesy line in concert F, the high C growled, landing soft: (Hz, length s, level,
/// tongued).
const SAX: [(f32, f32, f32, bool); 10] = [
    (349.23, 0.35, 0.55, true),
    (415.30, 0.35, 0.60, false),
    (440.00, 0.35, 0.66, true),
    (523.25, 1.1, 0.85, true),
    (466.16, 0.3, 0.72, true),
    (440.00, 0.3, 0.68, false),
    (415.30, 0.3, 0.62, true),
    (349.23, 0.6, 0.55, false),
    (311.13, 0.4, 0.45, true),
    (261.63, 2.2, 0.32, true),
];

// ---------------------------------------------------------------- flute

/// The flautist's lips: as in the flute example, the jet lengthens with the breath but not all
/// the way.
fn lips(pressure: f32) -> f32 {
    0.5 * (pressure.max(0.2) / 0.5).powf(0.3)
}

/// A G major song line with a slurred turn at its top: (Hz, length s, level, tongued).
const FLUTE: [(f32, f32, f32, bool); 11] = [
    (587.33, 0.5, 0.50, true),
    (783.99, 0.5, 0.55, true),
    (880.00, 0.25, 0.60, true),
    (987.77, 0.25, 0.65, false),
    (1174.66, 1.0, 0.80, true),
    (1046.50, 0.2, 0.75, false),
    (987.77, 0.2, 0.72, false),
    (880.00, 0.2, 0.70, false),
    (987.77, 0.6, 0.66, false),
    (880.00, 0.6, 0.58, true),
    (783.99, 2.2, 0.50, true),
];

fn flute_part(t: f32, who: Option<&Player>) -> flute::Breath {
    let (i, start, len) = find(FLUTE.iter().map(|n| n.1), t);
    let (hz, _, level, tongued) = FLUTE[i];
    let local = t - start;
    let last = i == FLUTE.len() - 1;
    let release_here = last || FLUTE[i + 1].3;
    let note = Note {
        index: i as u32,
        start,
        len,
    };
    let attack = 0.04 * who.map_or(1.0, |p| p.attack_scale(note));
    let fade = if last {
        1.0 - 0.4 * ((local - 0.8) / (len - 0.8)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let p = level * fade * blow(local, len, tongued, release_here, attack, 0.08);
    let b = flute::Breath {
        pitch_hz: hz,
        pressure: p,
        jet_ratio: lips(level * fade),
        vibrato_hz: 5.3,
        vibrato_depth: 0.08,
        tongue: if tongued && local < 0.035 { 1.0 } else { 0.0 },
    };
    match who {
        None => flute::Breath {
            vibrato_depth: if len > 0.9 {
                0.08 * ramp(local, 0.4, 0.5)
            } else {
                0.0
            },
            ..b
        },
        Some(pl) => pl.flute(b, note, &phrase_of(FLUTE.iter().map(|n| n.1), 0.4), t),
    }
}

// ---------------------------------------------------------------- rendering

/// Renders `seconds` of a mono instrument block by block, the gesture read once a block.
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

/// Places mono `sources` (signal, pan, distance) in `room`, block by block, to a stereo pair.
fn stage(spec: RoomSpec, sources: &[(&[f32], f32, f32)]) -> (Vec<f32>, Vec<f32>) {
    let n = sources.iter().map(|s| s.0.len()).max().unwrap_or(0);
    let (mut left, mut right) = (vec![0.0; n], vec![0.0; n]);
    let mut room = Room::new(spec);
    let mut start = 0;
    while start < n {
        let end = (start + BLOCK).min(n);
        let (l, r) = (&mut left[start..end], &mut right[start..end]);
        for &(x, pan, distance) in sources {
            room.add(&x[start..end], pan, distance, l, r);
        }
        room.finish(l, r);
        start = end;
    }
    (left, right)
}

/// RMS per 100 ms, dB, over the frames within 40 dB of the loudest: `(quietest, loudest)`.
fn dynamics(x: &[f32]) -> (f32, f32) {
    let frames: Vec<f32> = x
        .chunks(4800)
        .map(|c| 10.0 * (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32 + 1e-20).log10())
        .collect();
    let hi = frames.iter().cloned().fold(f32::MIN, f32::max);
    let lo = frames
        .iter()
        .cloned()
        .filter(|&f| f > hi - 40.0)
        .fold(f32::MAX, f32::min);
    (lo, hi)
}

/// Scales a stereo pair so its loudest sample is at `peak`.
fn normalize_pair(left: &mut [f32], right: &mut [f32], peak: f32) {
    let max = left
        .iter()
        .chain(right.iter())
        .fold(0f32, |m, x| m.max(x.abs()));
    if max > 0.0 {
        for s in left.iter_mut().chain(right.iter_mut()) {
            *s *= peak / max;
        }
    }
}

fn save_mono(dir: &Path, name: &str, mut x: Vec<f32>) -> std::io::Result<()> {
    wav::normalize(&mut x, 0.89);
    let (lo, hi) = dynamics(&x);
    let path = dir.join(format!("showcase-{name}-before.wav"));
    wav::write(BufWriter::new(File::create(&path)?), &x)?;
    println!("{}  (100 ms RMS {lo:.1} to {hi:.1} dB)", path.display());
    Ok(())
}

fn save_stereo(
    dir: &Path,
    name: &str,
    (mut l, mut r): (Vec<f32>, Vec<f32>),
) -> std::io::Result<()> {
    normalize_pair(&mut l, &mut r, 0.89);
    let mid: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
    let (lo, hi) = dynamics(&mid);
    let path = dir.join(format!("showcase-{name}-after.wav"));
    wav::write_stereo(BufWriter::new(File::create(&path)?), &l, &r)?;
    println!("{}  (100 ms RMS {lo:.1} to {hi:.1} dB)", path.display());
    Ok(())
}

fn main() -> std::io::Result<()> {
    let dir: PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/physmod".into())
        .into();
    std::fs::create_dir_all(&dir)?;
    let len = |lens: &[f32]| lens.iter().sum::<f32>() + TAIL;

    // Violin solo: a little left of centre, near.
    let secs = len(&VIOLIN.map(|n| n.1));
    let player = Player::new(11);
    let mut v = Violin::default();
    save_mono(
        &dir,
        "violin",
        mono(secs, |g, o| v.process(g, o), |t| violin(t, None)),
    )?;
    let mut v = Violin::default();
    let dry = mono(secs, |g, o| v.process(g, o), |t| violin(t, Some(&player)));
    save_stereo(
        &dir,
        "violin",
        stage(RoomSpec::chamber(), &[(&dry, -0.15, 0.25)]),
    )?;

    // Oboe: just right of centre, a little back.
    let secs = len(&OBOE.map(|n| n.1));
    let player = Player::new(23);
    let mut o = Oboe::default();
    let before = mono(
        secs,
        |b, out| o.process(b, out),
        |t| reed_part(&OBOE, None, 5.4, 0.04, t, None),
    );
    save_mono(&dir, "oboe", before)?;
    let mut o = Oboe::default();
    let dry = mono(
        secs,
        |b, out| o.process(b, out),
        |t| reed_part(&OBOE, None, 5.4, 0.04, t, Some(&player)),
    );
    save_stereo(
        &dir,
        "oboe",
        stage(RoomSpec::chamber(), &[(&dry, 0.1, 0.35)]),
    )?;

    // Alto sax: right of centre, near.
    let secs = len(&SAX.map(|n| n.1));
    let player = Player::new(37);
    let mut s = Sax::default();
    let before = mono(
        secs,
        |b, out| s.process(b, out),
        |t| reed_part(&SAX, Some(3), 5.2, 0.05, t, None),
    );
    save_mono(&dir, "sax", before)?;
    let mut s = Sax::default();
    let dry = mono(
        secs,
        |b, out| s.process(b, out),
        |t| reed_part(&SAX, Some(3), 5.2, 0.05, t, Some(&player)),
    );
    save_stereo(
        &dir,
        "sax",
        stage(RoomSpec::chamber(), &[(&dry, 0.15, 0.3)]),
    )?;

    // Flute: left of centre, a little back.
    let secs = len(&FLUTE.map(|n| n.1));
    let player = Player::new(41);
    let mut f = Flute::default();
    save_mono(
        &dir,
        "flute",
        mono(secs, |b, out| f.process(b, out), |t| flute_part(t, None)),
    )?;
    let mut f = Flute::default();
    let dry = mono(
        secs,
        |b, out| f.process(b, out),
        |t| flute_part(t, Some(&player)),
    );
    save_stereo(
        &dir,
        "flute",
        stage(RoomSpec::chamber(), &[(&dry, -0.1, 0.35)]),
    )?;

    // Sixteen first violins, stage left, in a hall. The section already seats its players
    // (pan, distance, delay); its two sides go into the room hard left and hard right so that
    // picture is kept and the hall adds its distance and tail.
    let secs = len(&VIOLIN.map(|n| n.1));
    let mut sec = Section::new(Kind::Violin, 16, Seating::violins(), 7);
    let (mut l, mut r) = sec.render(secs, |t| violin(t, None));
    // "Before" is the section as it renders today: its own seating, no hall.
    normalize_pair(&mut l, &mut r, 0.89);
    let mid: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
    let (lo, hi) = dynamics(&mid);
    let path = dir.join("showcase-section-before.wav");
    wav::write_stereo(BufWriter::new(File::create(&path)?), &l, &r)?;
    println!("{}  (100 ms RMS {lo:.1} to {hi:.1} dB)", path.display());
    let leader = Player::new(53);
    let mut sec = Section::new(Kind::Violin, 16, Seating::violins(), 7);
    let (l, r) = sec.render(secs, |t| violin(t, Some(&leader)));
    save_stereo(
        &dir,
        "section",
        stage(RoomSpec::hall(), &[(&l, -1.0, 0.55), (&r, 1.0, 0.55)]),
    )?;
    Ok(())
}
