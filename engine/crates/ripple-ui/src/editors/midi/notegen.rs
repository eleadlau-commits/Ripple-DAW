//! Note generators and transformations, after Live 12's MIDI tools: app/web/lite/notegen.js in
//! Rust (the same maths, the same seeded random numbers, so the native app and the page make the
//! same notes). Generators Euclidean rhythm, Seed, Stacks, Rhythm and Shape add notes in a span
//! and answer them selected; transformations Strum, Flam, Arpeggiate, Connect, Recombine, Span,
//! Time Warp, Velocity Shaper, Chop, Glissando, LFO and Ornament work on the selection (every
//! note when nothing is selected), as notes.rs does.

use std::collections::BTreeSet;

use ripple_song::json::Value;

use super::notes::{scope, snap_to_scale, Edited, Note, Scale, MIN_LEN};

const EPS: f64 = 1e-9;

/// JavaScript's Math.round (halves go up).
fn jround(x: f64) -> f64 {
    (x + 0.5).floor()
}
fn vel(v: f64) -> i32 {
    jround(v).clamp(1.0, 127.0) as i32
}
fn clamp_p(p: f64) -> i32 {
    p.clamp(0.0, 127.0) as i32
}

fn added(notes: &[Note], more: Vec<Note>) -> Edited {
    let ids = (notes.len()..notes.len() + more.len()).collect();
    let mut out = notes.to_vec();
    out.extend(more);
    (out, ids)
}

/// The selection (and the new notes) after an edit that adds notes to the selection's.
fn with_more(notes: &[Note], sel: &BTreeSet<usize>, more: Vec<Note>) -> Edited {
    let mut ids = scope(notes, sel);
    ids.extend(notes.len()..notes.len() + more.len());
    let mut out = notes.to_vec();
    out.extend(more);
    (out, ids)
}

// ---- Generators ----

/// Which of `steps` steps carry one of `pulses` hits, spread as evenly as they go (the pattern
/// Bjorklund's algorithm gives, up to rotation: Toussaint 2005), turned `rotate` steps later.
pub fn euclid_pattern(steps: f64, pulses: f64, rotate: f64) -> Vec<bool> {
    let n = jround(steps).max(1.0) as i64;
    let k = jround(pulses).clamp(0.0, n as f64) as i64;
    let r = (jround(rotate) as i64).rem_euclid(n);
    let out: Vec<bool> = (0..n).map(|i| (i * k) % n < k).collect();
    (0..n)
        .map(|i| out[((i - r).rem_euclid(n)) as usize])
        .collect()
}

/// Where a generator writes: from beat `from` for `len` beats, a step per `grid`.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub from: f64,
    pub len: f64,
    pub grid: f64,
}

/// A Euclidean rhythm on one pitch (`pulses` hits in `steps`), velocity 100, full steps.
pub fn euclid(notes: &[Note], sp: Span, steps: f64, pulses: f64, pitch: i32) -> Edited {
    let pat = euclid_pattern(steps, pulses, 0.0);
    let mut more = Vec::new();
    let mut i = 0usize;
    while (i as f64) * sp.grid < sp.len - EPS {
        if pat[i % pat.len()] {
            more.push(Note::new(
                pitch.clamp(0, 127),
                sp.from + i as f64 * sp.grid,
                MIN_LEN.max(sp.grid),
                100,
            ));
        }
        i += 1;
    }
    added(notes, more)
}

/// Mulberry32, a small seeded generator (Tommy Ettinger, public domain): the same seed always
/// gives the same numbers, as the page's `rng`.
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Rng {
        Rng(seed)
    }
    pub fn next_f(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        (t ^ (t >> 14)) as f64 / 4_294_967_296.0
    }
}

/// The page's seed for a clip's Seed: its id hashed (`h * 31 + char`, from 7) plus `count`.
pub fn id_seed(id: &str, count: u32) -> u32 {
    id.encode_utf16()
        .fold(7u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32))
        .wrapping_add(count)
}

/// Seed: `count` notes at random grid steps, random pitches in the scale between `lo` and
/// `hi`, velocities 100 ± 20, one or two steps long.
pub fn seed(
    notes: &[Note],
    sp: Span,
    count: usize,
    lo: i32,
    hi: i32,
    scale: Option<&Scale>,
    s: u32,
) -> Edited {
    let (v, spread, longest) = (100.0, 20.0, 2.0);
    let mut r = Rng::new(s);
    let steps = ((sp.len / sp.grid + EPS).floor()).max(1.0);
    let mut pitches: Vec<i32> = (lo.min(hi)..=lo.max(hi))
        .filter(|p| scale.is_none_or(|sc| super::notes::in_scale(*p, sc)))
        .collect();
    if pitches.is_empty() {
        pitches.push(scale.map_or(lo, |sc| snap_to_scale(lo, sc)));
    }
    let mut more = Vec::new();
    for _ in 0..count {
        let step = (r.next_f() * steps).floor();
        let d = ((1.0 + (r.next_f() * longest).floor()) * sp.grid).min(sp.len - step * sp.grid);
        let p = pitches[(r.next_f() * pitches.len() as f64).floor() as usize];
        let vv = vel(v + (r.next_f() * 2.0 - 1.0) * spread);
        more.push(Note::new(p, sp.from + step * sp.grid, MIN_LEN.max(d), vv));
    }
    more.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.p.cmp(&b.p)));
    added(notes, more)
}

const MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

/// The pitch `deg` scale degrees (0-based, may pass the octave) above the scale's root at or
/// below `base`.
fn degree_pitch(base: i32, deg: i32, scale: Option<&Scale>) -> i32 {
    let st: &[i32] = scale.map_or(&MAJOR, |s| s.steps());
    let root = scale.map_or(0, |s| s.root);
    let len = st.len() as i32;
    let oct = deg.div_euclid(len);
    let i = deg.rem_euclid(len) as usize;
    let lowest = base - (base - root).rem_euclid(12);
    lowest + oct * 12 + st[i]
}

/// Stacks: a triad (thirds of the scale) on each degree of `degrees` (1-based: I–V–vi–IV),
/// `each` beats apiece from `from`, the root in the octave of `base`, velocity 90.
pub fn stacks(
    notes: &[Note],
    from: f64,
    degrees: &[i32],
    each: f64,
    voices: i32,
    base: i32,
    scale: Option<&Scale>,
) -> Edited {
    let mut more = Vec::new();
    for (k, dg) in degrees.iter().enumerate() {
        for j in 0..voices.max(1) {
            let p = degree_pitch(base, dg - 1 + 2 * j, scale);
            if (0..=127).contains(&p) {
                more.push(Note::new(p, from + k as f64 * each, each, 90));
            }
        }
    }
    added(notes, more)
}

/// Rhythm: a repeating pattern of `steps` steps on one pitch, `density` of them playing (picked
/// by the seed `pattern`; step 0 always), every 4th hit accented (120, else 90), 90% gate.
pub fn rhythm(
    notes: &[Note],
    sp: Span,
    steps: f64,
    density: f64,
    pattern: u32,
    pitch: i32,
) -> Edited {
    let (shift, split, v, accent, accent_every, gate) = (0.0, 1.0, 90.0, 120.0, 4, 0.9);
    let n = jround(steps).max(1.0) as usize;
    let mut r = Rng::new(pattern);
    let mut order: Vec<(usize, f64)> = (1..n)
        .map(|i| {
            let w = if i % 4 == 0 {
                1.0
            } else if i % 2 == 0 {
                0.5
            } else {
                0.0
            };
            (i, r.next_f() + w)
        })
        .collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    let take = (jround(density.clamp(0.0, 1.0) * n as f64) - 1.0).max(0.0) as usize;
    let mut hits = BTreeSet::from([0usize]);
    hits.extend(order.iter().take(take).map(|x| x.0));
    let sh = (jround(shift) as i64).rem_euclid(n as i64) as usize;
    let on: Vec<bool> = (0..n).map(|i| hits.contains(&((i + n - sh) % n))).collect();
    let parts = jround(split).clamp(1.0, 4.0) as usize;
    let mut more = Vec::new();
    let mut k = 0;
    let mut i = 0usize;
    while (i as f64) * sp.grid < sp.len - EPS {
        if on[i % n] {
            let vv = if accent_every > 0 && k % accent_every == 0 {
                accent
            } else {
                v
            };
            k += 1;
            for j in 0..parts {
                let t = sp.from + i as f64 * sp.grid + (j as f64 * sp.grid) / parts as f64;
                let d = MIN_LEN.max(sp.grid / parts as f64 * gate);
                more.push(Note::new(pitch.clamp(0, 127), t, d, vel(vv)));
            }
        }
        i += 1;
    }
    added(notes, more)
}

/// The shapes Shape and the Velocity Shaper follow, 0..1 over 0..1, in the page's order.
pub const SHAPES: [&str; 6] = ["rise", "fall", "arch", "valley", "wave", "zigzag"];

pub fn shape_at(name: &str, x: f64) -> f64 {
    use std::f64::consts::PI;
    match name {
        "rise" => x,
        "fall" => 1.0 - x,
        "valley" => 1.0 - (PI * x).sin(),
        "wave" => 0.5 - 0.5 * (2.0 * PI * x * 2.0).cos(),
        "zigzag" => 1.0 - ((x * 4.0) % 2.0 - 1.0).abs(),
        _ => (PI * x).sin(),
    }
}

/// Shape: a line of notes, one per step, whose pitches follow `name` from `lo` to `hi` (in the
/// scale when there is one); steps landing on the same pitch are tied.
pub fn shape(
    notes: &[Note],
    sp: Span,
    name: &str,
    lo: i32,
    hi: i32,
    scale: Option<&Scale>,
    s: u32,
) -> Edited {
    let (density, jitter) = (1.0, 0.0);
    let mut r = Rng::new(s);
    let count = ((sp.len / sp.grid + EPS).floor()).max(1.0) as usize;
    let mut more: Vec<Note> = Vec::new();
    for i in 0..count {
        let keep = r.next_f() < density + EPS;
        let wob = (r.next_f() * 2.0 - 1.0) * jitter;
        if !keep {
            continue;
        }
        let x = if count > 1 {
            i as f64 / (count - 1) as f64
        } else {
            0.0
        };
        let mut p = clamp_p(jround(
            lo as f64 + shape_at(name, x) * (hi - lo) as f64 + wob,
        ));
        if let Some(sc) = scale {
            p = snap_to_scale(p, sc);
        }
        let t = sp.from + i as f64 * sp.grid;
        match more.last_mut() {
            Some(last) if last.p == p && (last.end() - t).abs() < EPS => last.d += sp.grid,
            _ => more.push(Note::new(p, t, sp.grid, 100)),
        }
    }
    added(notes, more)
}

// ---- Transformations ----

/// The selection in time order (then by pitch).
fn selected(notes: &[Note], sel: &BTreeSet<usize>) -> Vec<usize> {
    let mut s: Vec<usize> = scope(notes, sel).into_iter().collect();
    s.sort_by(|a, b| {
        notes[*a]
            .t
            .total_cmp(&notes[*b].t)
            .then(notes[*a].p.cmp(&notes[*b].p))
    });
    s
}

/// The selection's notes grouped into chords: those starting within 1/64 of a beat.
fn chords(notes: &[Note], sel: &BTreeSet<usize>) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in selected(notes, sel) {
        match out.last_mut() {
            Some(last) if notes[i].t - notes[last[0]].t <= 1.0 / 64.0 + EPS => last.push(i),
            _ => out.push(vec![i]),
        }
    }
    out
}

/// Strum: each chord's notes start `step` beats apart, low to high (high to low when `step` is
/// negative); each keeps its end.
pub fn strum(notes: &[Note], sel: &BTreeSet<usize>, step: f64) -> Vec<Note> {
    let mut out = notes.to_vec();
    for ch in chords(notes, sel) {
        if ch.len() < 2 {
            continue;
        }
        let order: Vec<usize> = if step >= 0.0 {
            ch
        } else {
            ch.into_iter().rev().collect()
        };
        for (k, i) in order.into_iter().enumerate() {
            let n = &notes[i];
            let shift = (k as f64 * step.abs()).min(n.d - MIN_LEN);
            out[i].t = n.t + shift;
            out[i].d = n.d - shift;
        }
    }
    out
}

/// Flam: a grace note `gap` beats before each selected note, `interval` semitones away, at
/// `soft` of its velocity; the notes and their graces stay selected.
pub fn flam(notes: &[Note], sel: &BTreeSet<usize>, gap: f64, interval: i32, soft: f64) -> Edited {
    let mut more = Vec::new();
    for i in scope(notes, sel) {
        let n = &notes[i];
        let t = n.t - gap;
        if t < -EPS {
            continue;
        }
        more.push(Note::new(
            (n.p + interval).clamp(0, 127),
            t.max(0.0),
            MIN_LEN.max(gap.min(n.d)),
            vel(n.v as f64 * soft),
        ));
    }
    with_more(notes, sel, more)
}

/// Arpeggiate: each chord becomes its notes one at a time, `grid` beats each, over the chord's
/// length, up (`updown`: up and back down).
pub fn arpeggiate(notes: &[Note], sel: &BTreeSet<usize>, grid: f64, updown: bool) -> Edited {
    let groups = chords(notes, sel);
    let drop: BTreeSet<usize> = groups
        .iter()
        .filter(|g| g.len() > 1)
        .flatten()
        .copied()
        .collect();
    let keep: Vec<Note> = notes
        .iter()
        .enumerate()
        .filter(|(i, _)| !drop.contains(i))
        .map(|(_, n)| n.clone())
        .collect();
    let mut more = Vec::new();
    for g in &groups {
        if g.len() < 2 {
            continue;
        }
        let mut ps: Vec<&Note> = g.iter().map(|i| &notes[*i]).collect();
        ps.sort_by_key(|n| n.p);
        let mut seq = ps.clone();
        if updown {
            seq.extend(ps[1..ps.len() - 1].iter().rev());
        }
        let t0 = ps[0].t;
        let len = ps.iter().map(|n| n.end()).fold(f64::NEG_INFINITY, f64::max) - t0;
        let mut k = 0usize;
        while (k as f64) * grid < len - EPS {
            let n = seq[k % seq.len()];
            more.push(Note {
                t: t0 + k as f64 * grid,
                d: MIN_LEN.max(grid.min(len - k as f64 * grid)),
                ..n.clone()
            });
            k += 1;
        }
    }
    let ids = (keep.len()..keep.len() + more.len()).collect();
    let mut out = keep;
    out.extend(more);
    (out, ids)
}

/// Connect: notes of `rate` beats fill each gap between one selected note's end and the next
/// start, stepping in pitch from the one to the next (in the scale when there is one), at 80%
/// of the earlier note's velocity.
pub fn connect(notes: &[Note], sel: &BTreeSet<usize>, rate: f64, scale: Option<&Scale>) -> Edited {
    let (density, soft) = (1.0, 0.8);
    let s = selected(notes, sel);
    let mut r = Rng::new(1);
    let mut more = Vec::new();
    for w in s.windows(2) {
        let (a, b) = (&notes[w[0]], &notes[w[1]]);
        let end = a.end();
        if b.t - end < rate - EPS {
            continue;
        }
        let count = ((b.t - end) / rate + EPS).floor() as usize;
        for j in 0..count {
            if r.next_f() >= density + EPS {
                continue;
            }
            let mut p =
                jround(a.p as f64 + ((b.p - a.p) as f64 * (j + 1) as f64) / (count + 1) as f64)
                    as i32;
            if let Some(sc) = scale {
                p = snap_to_scale(p, sc);
            }
            more.push(Note::new(
                p.clamp(0, 127),
                end + j as f64 * rate,
                MIN_LEN.max(rate),
                vel(a.v as f64 * soft),
            ));
        }
    }
    with_more(notes, sel, more)
}

/// What Recombine moves round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quality {
    Pitch,
    Velocity,
}

/// How Recombine moves it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Recombine {
    /// One note on.
    Rotate,
    /// The last's to the first.
    Mirror,
    /// By a seed.
    Shuffle(u32),
}

/// Recombine: one quality of the selection, in time order, moved round between its notes.
pub fn recombine(
    notes: &[Note],
    sel: &BTreeSet<usize>,
    what: Quality,
    mode: Recombine,
) -> Vec<Note> {
    let s = selected(notes, sel);
    if s.len() < 2 {
        return notes.to_vec();
    }
    let get = |n: &Note| match what {
        Quality::Pitch => n.p,
        Quality::Velocity => n.v,
    };
    let mut vals: Vec<i32> = s.iter().map(|i| get(&notes[*i])).collect();
    match mode {
        Recombine::Mirror => vals.reverse(),
        Recombine::Shuffle(seed) => {
            let mut r = Rng::new(seed);
            for i in (1..vals.len()).rev() {
                let j = (r.next_f() * (i + 1) as f64).floor() as usize;
                vals.swap(i, j);
            }
        }
        Recombine::Rotate => vals.rotate_right(1),
    }
    let mut out = notes.to_vec();
    for (k, i) in s.iter().enumerate() {
        match what {
            Quality::Pitch => out[*i].p = vals[k],
            Quality::Velocity => out[*i].v = vals[k],
        }
    }
    out
}

/// Span's modes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpanMode {
    /// Each note to the next start.
    Legato,
    /// Each note `amount` of the way to the next start.
    Tenuto(f64),
    /// Each note `amount` of its own length.
    Staccato(f64),
}

/// Span: the selection's lengths (the last notes keep theirs in legato and tenuto).
pub fn span(notes: &[Note], sel: &BTreeSet<usize>, mode: SpanMode) -> Vec<Note> {
    let s = selected(notes, sel);
    let mut starts: Vec<f64> = s.iter().map(|i| notes[*i].t).collect();
    starts.sort_by(f64::total_cmp);
    starts.dedup();
    let mut out = notes.to_vec();
    for i in s {
        let n = &notes[i];
        let next = starts.iter().copied().find(|t| *t > n.t + EPS);
        let d = match (mode, next) {
            (SpanMode::Staccato(a), _) => n.d * a.clamp(0.0, 1.0),
            (SpanMode::Tenuto(a), Some(nx)) => (nx - n.t) * a.clamp(0.0, 1.0),
            (SpanMode::Legato, Some(nx)) => nx - n.t,
            _ => n.d,
        };
        out[i].d = MIN_LEN.max(d);
    }
    out
}

/// Time Warp: the selection's span played slower then faster (`amount` above 0: the notes
/// bunch at the start) or the other way; its ends stay: x moves to x ** 2^amount.
pub fn time_warp(notes: &[Note], sel: &BTreeSet<usize>, amount: f64) -> Vec<Note> {
    let s = selected(notes, sel);
    if s.len() < 2 {
        return notes.to_vec();
    }
    let a = s.iter().map(|i| notes[*i].t).fold(f64::INFINITY, f64::min);
    let b = s
        .iter()
        .map(|i| notes[*i].end())
        .fold(f64::NEG_INFINITY, f64::max);
    let len = b - a;
    if len <= EPS {
        return notes.to_vec();
    }
    let k = 2f64.powf(amount.clamp(-3.0, 3.0));
    let warp = |t: f64| a + len * ((t - a) / len).clamp(0.0, 1.0).powf(k);
    let mut out = notes.to_vec();
    for i in s {
        let n = &notes[i];
        let t = warp(n.t);
        let e = warp(n.end());
        out[i].t = t;
        out[i].d = MIN_LEN.max(e - t);
    }
    out
}

/// Velocity Shaper: the selection's velocities follow shape `name` across its starts from `lo`
/// to `hi`.
pub fn velocity_shaper(
    notes: &[Note],
    sel: &BTreeSet<usize>,
    name: &str,
    lo: f64,
    hi: f64,
) -> Vec<Note> {
    let s = selected(notes, sel);
    if s.is_empty() {
        return notes.to_vec();
    }
    let a = s.iter().map(|i| notes[*i].t).fold(f64::INFINITY, f64::min);
    let b = s
        .iter()
        .map(|i| notes[*i].t)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut out = notes.to_vec();
    for i in s {
        let n = &notes[i];
        let x = if b > a + EPS {
            (n.t - a) / (b - a)
        } else {
            0.0
        };
        out[i].v = vel(n.v as f64 + (lo + shape_at(name, x) * (hi - lo) - n.v as f64));
    }
    out
}

/// Chop: each selected note cut into `parts` pieces; `every_other` keeps only the 1st, 3rd...
/// The pieces lose the note's own expression (it would start again on each).
pub fn chop(notes: &[Note], sel: &BTreeSet<usize>, parts: usize, every_other: bool) -> Edited {
    let s = scope(notes, sel);
    let n = parts.clamp(1, 64);
    let mut out = Vec::new();
    let mut ids = BTreeSet::new();
    for (i, m) in notes.iter().enumerate() {
        if !s.contains(&i) {
            out.push(m.clone());
            continue;
        }
        let piece = m.d / n as f64;
        if piece < MIN_LEN - EPS {
            ids.insert(out.len());
            out.push(m.clone());
            continue;
        }
        for j in 0..n {
            if every_other && j % 2 == 1 {
                continue;
            }
            ids.insert(out.len());
            out.push(Note {
                t: m.t + j as f64 * piece,
                d: MIN_LEN.max(piece),
                ..m.without_expr()
            });
        }
    }
    (out, ids)
}

/// Glissando: each selected note bends (its own pitch bend) into the next one's pitch, from
/// halfway through it to its end, within ±48 semitones. A bend already on a note is replaced.
pub fn glissando(notes: &[Note], sel: &BTreeSet<usize>) -> Vec<Note> {
    let (start, curve, steps) = (0.5f64, 1.0f64, 8);
    let s = selected(notes, sel);
    let mut out = notes.to_vec();
    for (k, &i) in s.iter().enumerate() {
        let n = &notes[i];
        let Some(next) = s[k + 1..]
            .iter()
            .map(|j| &notes[*j])
            .find(|m| m.t > n.t + EPS)
        else {
            continue;
        };
        let to = ((next.p - n.p) as f64).clamp(-48.0, 48.0);
        if to == 0.0 {
            continue;
        }
        let t0 = n.d * start.clamp(0.0, 0.99);
        let mut pts = vec![(0.0, 0.0), (t0, 0.0)];
        for j in 1..=steps {
            let x = j as f64 / steps as f64;
            pts.push((
                t0 + (n.d - t0) * x,
                jround(to * x.powf(curve.max(0.1)) * 1000.0) / 1000.0,
            ));
        }
        let kept: Vec<Value> = pts
            .iter()
            .enumerate()
            .filter(|(j, p)| *j == 0 || p.0 > pts[j - 1].0 + EPS)
            .map(|(_, p)| Value::Arr(vec![Value::Num(p.0), Value::Num(p.1)]))
            .collect();
        out[i].set_field("bend", Some(Value::Arr(kept)));
    }
    out
}

/// What an LFO moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LfoTarget {
    /// 40..127.
    Velocity,
    /// ±12 semitones round the note's own (in the scale when given).
    Pitch,
    /// The note's own length times 0.25..1 (a triangle).
    Length,
    /// 30%..100%.
    Chance,
}

/// LFO: a wave one cycle a bar (from the selection's first start) moves one quality of each
/// selected note, read at its start.
pub fn lfo(
    notes: &[Note],
    sel: &BTreeSet<usize>,
    target: LfoTarget,
    scale: Option<&Scale>,
) -> Vec<Note> {
    use std::f64::consts::PI;
    let rate = 0.25;
    let s = selected(notes, sel);
    let Some(first) = s.first() else {
        return notes.to_vec();
    };
    let a = notes[*first].t;
    let mut out = notes.to_vec();
    for i in s {
        let n = &notes[i];
        let x = ((n.t - a) * rate).rem_euclid(1.0);
        let y = if target == LfoTarget::Length {
            1.0 - (2.0 * x - 1.0).abs()
        } else {
            0.5 - 0.5 * (2.0 * PI * x).cos()
        };
        match target {
            LfoTarget::Pitch => {
                let mut p = jround(n.p as f64 + 12.0 * (2.0 * y - 1.0)) as i32;
                if let Some(sc) = scale {
                    p = snap_to_scale(p, sc);
                }
                out[i].p = p.clamp(0, 127);
            }
            LfoTarget::Length => {
                let k = 0.25 + y * 0.75;
                out[i].d = MIN_LEN.max(n.d * k);
            }
            LfoTarget::Chance => {
                let c = n.chance().clamp(0.0, 1.0);
                let want = (0.3 + y * 0.7).clamp(0.0, 1.0);
                let next = jround((c + (want - c)) * 100.0) / 100.0;
                out[i].set_field("chance", (next < 1.0).then_some(Value::Num(next)));
            }
            LfoTarget::Velocity => {
                out[i].v = vel(40.0 + y * 87.0);
            }
        }
    }
    out
}

/// Ornament's kinds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ornament {
    Mordent,
    Turn,
    Trill,
}

/// Ornament: a mordent (the note, a step up, the note), a turn (above, the note, below, the
/// note) at each start, each piece `gap` long, or a trill (the note and the step above, every
/// `gap`, for its whole length), `interval` semitones; the pieces after the first at 80%. The
/// new notes and the originals stay selected. (Grace notes are Flam a semitone below.)
pub fn ornament(
    notes: &[Note],
    sel: &BTreeSet<usize>,
    kind: Ornament,
    gap: f64,
    interval: i32,
) -> Edited {
    let soft = 0.8;
    let s = scope(notes, sel);
    let mut out = Vec::new();
    let mut ids = BTreeSet::new();
    for (i, n) in notes.iter().enumerate() {
        if !s.contains(&i) {
            out.push(n.clone());
            continue;
        }
        let g = MIN_LEN.max(gap);
        let (up, down) = (
            (n.p + interval).clamp(0, 127),
            (n.p - interval).clamp(0, 127),
        );
        let bare = n.without_expr();
        let mut piece = |p: i32, t: f64, d: f64, v: f64| {
            ids.insert(out.len());
            out.push(Note {
                p,
                t,
                d: MIN_LEN.max(d),
                v: vel(v),
                ..bare.clone()
            });
        };
        let nv = n.v as f64;
        if kind == Ornament::Trill {
            let count = ((n.d / g + EPS).floor() as usize).max(1);
            for k in 0..count {
                let p = if k % 2 == 1 { up } else { n.p };
                let d = if k == count - 1 {
                    n.d - k as f64 * g
                } else {
                    g
                };
                piece(p, n.t + k as f64 * g, d, if k > 0 { nv * soft } else { nv });
            }
            continue;
        }
        let steps: Vec<i32> = if kind == Ornament::Turn {
            vec![up, n.p, down]
        } else {
            vec![n.p, up]
        };
        let sl = steps.len() as f64;
        if n.d <= sl * g + EPS {
            ids.insert(out.len());
            out.push(n.clone());
            continue;
        }
        for (k, p) in steps.iter().enumerate() {
            piece(
                *p,
                n.t + k as f64 * g,
                g,
                if k > 0 { nv * soft } else { nv },
            );
        }
        ids.insert(out.len());
        out.push(Note {
            t: n.t + sl * g,
            d: n.d - sl * g,
            ..n.clone()
        });
    }
    (out, ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(p: i32, t: f64, d: f64) -> Note {
        Note::new(p, t, d, 100)
    }
    fn none() -> BTreeSet<usize> {
        BTreeSet::new()
    }
    fn sp(len: f64, grid: f64) -> Span {
        Span {
            from: 0.0,
            len,
            grid,
        }
    }

    #[test]
    fn mulberry_matches_the_page() {
        // node -e "rng(1)" in notegen.js: 0.6270739405881613, 0.002735721180215478
        let mut r = Rng::new(1);
        assert!((r.next_f() - 0.627_073_940_588_161_3).abs() < 1e-15);
        assert!((r.next_f() - 0.002_735_721_180_215_478).abs() < 1e-15);
    }

    #[test]
    fn makes_what_the_page_makes() {
        // From app/web/lite/notegen.js under node, with the same arguments.
        let (r, _) = rhythm(&[], sp(4.0, 0.25), 16.0, 0.5, 1, 36);
        let got: Vec<(f64, i32)> = r.iter().map(|x| (x.t, x.v)).collect();
        let want = [
            (0.0, 120),
            (1.0, 90),
            (1.25, 90),
            (1.5, 90),
            (2.0, 120),
            (2.5, 90),
            (3.0, 90),
            (3.5, 90),
        ];
        assert_eq!(got, want);
        let ns = [n(60, 0.0, 0.5), n(62, 1.0, 0.5), n(64, 2.0, 0.5)];
        let sh = recombine(&ns, &none(), Quality::Pitch, Recombine::Shuffle(2));
        assert_eq!(sh.iter().map(|x| x.p).collect::<Vec<_>>(), vec![62, 60, 64]);
        let (s, _) = seed(&[], sp(4.0, 0.25), 8, 60, 72, None, 5);
        let got: Vec<(i32, f64, f64, i32)> = s.iter().map(|x| (x.p, x.t, x.d, x.v)).collect();
        assert_eq!(got[0], (69, 0.25, 0.5, 98));
        assert_eq!(got[7], (70, 3.5, 0.25, 110));
    }

    #[test]
    fn euclid_spreads_hits() {
        let p = euclid_pattern(8.0, 3.0, 0.0);
        assert_eq!(p.iter().filter(|x| **x).count(), 3);
        assert!(p[0]);
        let (out, ids) = euclid(&[], sp(4.0, 0.25), 16.0, 5.0, 36);
        assert_eq!(out.len(), 5);
        assert_eq!(ids.len(), 5);
        assert!(out.iter().all(|x| x.p == 36));
    }

    #[test]
    fn seed_is_repeatable_and_in_scale() {
        let sc = Scale {
            on: true,
            root: 0,
            mode: "major".into(),
        };
        let a = seed(&[], sp(4.0, 0.25), 8, 60, 72, Some(&sc), 5).0;
        let b = seed(&[], sp(4.0, 0.25), 8, 60, 72, Some(&sc), 5).0;
        assert_eq!(a, b);
        assert_eq!(a.len(), 8);
        assert!(a.iter().all(|x| super::super::notes::in_scale(x.p, &sc)));
        assert!(a.windows(2).all(|w| w[0].t <= w[1].t));
    }

    #[test]
    fn stacks_make_triads() {
        let (out, _) = stacks(&[], 0.0, &[1, 5, 6, 4], 4.0, 3, 48, None);
        assert_eq!(out.len(), 12);
        let first: Vec<i32> = out[..3].iter().map(|x| x.p).collect();
        assert_eq!(first, vec![48, 52, 55]);
        let fifth: Vec<i32> = out[3..6].iter().map(|x| x.p).collect();
        assert_eq!(fifth, vec![55, 59, 62]);
    }

    #[test]
    fn rhythm_has_the_downbeat_and_accents() {
        let (out, _) = rhythm(&[], sp(4.0, 0.25), 16.0, 0.5, 1, 36);
        assert_eq!(out.len(), 8);
        assert_eq!(out[0].t, 0.0);
        assert_eq!(out[0].v, 120);
        assert_eq!(out[1].v, 90);
    }

    #[test]
    fn shape_ties_and_rises() {
        let (out, _) = shape(&[], sp(4.0, 0.5), "rise", 60, 72, None, 1);
        assert!(out.windows(2).all(|w| w[0].p <= w[1].p));
        assert_eq!(out.first().unwrap().p, 60);
        assert_eq!(out.last().unwrap().p, 72);
    }

    #[test]
    fn strum_and_arpeggiate_chords() {
        let chord = [n(60, 0.0, 1.0), n(64, 0.0, 1.0), n(67, 0.0, 1.0)];
        let s = strum(&chord, &none(), 0.125);
        assert_eq!(s[1].t, 0.125);
        assert_eq!(s[2].end(), 1.0);
        let down = strum(&chord, &none(), -0.125);
        assert_eq!(down[2].t, 0.0);
        assert_eq!(down[0].t, 0.25);
        let (a, ids) = arpeggiate(&chord, &none(), 0.25, false);
        let ps: Vec<i32> = a.iter().map(|x| x.p).collect();
        assert_eq!(ps, vec![60, 64, 67, 60]);
        assert_eq!(ids.len(), 4);
        let (ud, _) = arpeggiate(&chord, &none(), 0.25, true);
        let ps: Vec<i32> = ud.iter().map(|x| x.p).collect();
        assert_eq!(ps, vec![60, 64, 67, 64]);
    }

    #[test]
    fn flam_and_grace() {
        let (out, ids) = flam(&[n(60, 1.0, 1.0)], &none(), 1.0 / 32.0, 0, 0.6);
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].t, 1.0 - 1.0 / 32.0);
        assert_eq!(out[1].v, 60);
        assert_eq!(ids.len(), 2);
        let (g, _) = flam(&[n(60, 1.0, 1.0)], &none(), 0.0625, -1, 0.8);
        assert_eq!(g[1].p, 59);
    }

    #[test]
    fn connect_fills_gaps() {
        let (out, _) = connect(&[n(60, 0.0, 0.25), n(64, 1.0, 0.25)], &none(), 0.25, None);
        assert_eq!(out.len(), 5);
        let ps: Vec<i32> = out[2..].iter().map(|x| x.p).collect();
        assert_eq!(ps, vec![61, 62, 63]);
        assert_eq!(out[2].v, 80);
    }

    #[test]
    fn recombines() {
        let ns = [n(60, 0.0, 0.5), n(62, 1.0, 0.5), n(64, 2.0, 0.5)];
        let r = recombine(&ns, &none(), Quality::Pitch, Recombine::Rotate);
        assert_eq!(r.iter().map(|x| x.p).collect::<Vec<_>>(), vec![64, 60, 62]);
        let mut vs = ns.to_vec();
        vs[0].v = 10;
        let m = recombine(&vs, &none(), Quality::Velocity, Recombine::Mirror);
        assert_eq!(m[2].v, 10);
        let sh = recombine(&ns, &none(), Quality::Pitch, Recombine::Shuffle(2));
        let mut ps: Vec<i32> = sh.iter().map(|x| x.p).collect();
        ps.sort();
        assert_eq!(ps, vec![60, 62, 64]);
    }

    #[test]
    fn spans_and_warps() {
        let ns = [n(60, 0.0, 0.25), n(62, 1.0, 0.25), n(64, 2.0, 1.0)];
        assert_eq!(span(&ns, &none(), SpanMode::Legato)[0].d, 1.0);
        assert_eq!(span(&ns, &none(), SpanMode::Tenuto(0.75))[0].d, 0.75);
        assert_eq!(span(&ns, &none(), SpanMode::Staccato(0.5))[2].d, 0.5);
        let w = time_warp(&ns, &none(), 0.6);
        assert_eq!(w[0].t, 0.0);
        assert!(w[1].t < 1.0);
        assert!((w[2].end() - 3.0).abs() < 1e-9);
        let f = time_warp(&ns, &none(), -0.6);
        assert!(f[1].t > 1.0);
    }

    #[test]
    fn shapes_velocities() {
        let ns = [n(60, 0.0, 0.25), n(62, 1.0, 0.25), n(64, 2.0, 0.25)];
        let r = velocity_shaper(&ns, &none(), "rise", 40.0, 127.0);
        assert_eq!((r[0].v, r[2].v), (40, 127));
        let a = velocity_shaper(&ns, &none(), "arch", 50.0, 127.0);
        assert_eq!((a[0].v, a[1].v), (50, 127));
    }

    #[test]
    fn chops() {
        let mut x = n(60, 0.0, 1.0);
        x.set_field("bend", Some(Value::Arr(vec![])));
        x.set_field("chance", Some(Value::Num(0.5)));
        let (out, ids) = chop(&[x], &none(), 4, false);
        assert_eq!(out.len(), 4);
        assert_eq!(ids.len(), 4);
        assert!(out[0].field("bend").is_none());
        assert_eq!(out[0].chance(), 0.5);
        let (g, _) = chop(&[n(60, 0.0, 1.0)], &none(), 4, true);
        assert_eq!(g.iter().map(|x| x.t).collect::<Vec<_>>(), vec![0.0, 0.5]);
    }

    #[test]
    fn glissando_bends_into_the_next() {
        let out = glissando(&[n(60, 0.0, 1.0), n(64, 1.0, 1.0)], &none());
        let b = out[0].field("bend").and_then(Value::as_arr).unwrap();
        let last = b.last().and_then(Value::as_arr).unwrap();
        assert_eq!(last[1].as_f64(), Some(4.0));
        assert!(out[1].field("bend").is_none());
    }

    #[test]
    fn lfos() {
        let ns: Vec<Note> = (0..4).map(|i| n(60, i as f64, 1.0)).collect();
        let v = lfo(&ns, &none(), LfoTarget::Velocity, None);
        assert_eq!(v[0].v, 40);
        assert_eq!(v[2].v, 127);
        let p = lfo(&ns, &none(), LfoTarget::Pitch, None);
        assert_eq!((p[0].p, p[2].p), (48, 72));
        let l = lfo(&ns, &none(), LfoTarget::Length, None);
        assert_eq!(l[0].d, 0.25);
        let c = lfo(&ns, &none(), LfoTarget::Chance, None);
        assert_eq!(c[0].chance(), 0.3);
        assert!(c[2].field("chance").is_none());
    }

    #[test]
    fn ornaments() {
        let (m, ids) = ornament(&[n(60, 0.0, 1.0)], &none(), Ornament::Mordent, 0.0625, 2);
        assert_eq!(m.iter().map(|x| x.p).collect::<Vec<_>>(), vec![60, 62, 60]);
        assert_eq!(m[2].t, 0.125);
        assert_eq!(ids.len(), 3);
        let (t, _) = ornament(&[n(60, 0.0, 1.0)], &none(), Ornament::Turn, 0.0625, 2);
        assert_eq!(
            t.iter().map(|x| x.p).collect::<Vec<_>>(),
            vec![62, 60, 58, 60]
        );
        let (tr, _) = ornament(&[n(60, 0.0, 0.25)], &none(), Ornament::Trill, 0.0625, 2);
        assert_eq!(
            tr.iter().map(|x| x.p).collect::<Vec<_>>(),
            vec![60, 62, 60, 62]
        );
    }
}
