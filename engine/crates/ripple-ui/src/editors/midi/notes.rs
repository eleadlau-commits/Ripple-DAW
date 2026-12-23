//! The piano roll's note maths, pure and tested: app/web/lite/notes.js in Rust. Notes are
//! `{ p, t, d, v }`: pitch 0..127, start and length in beats from the clip's beat 0, velocity
//! 1..127, plus whatever else the note holds (chance, velocity range, its own expression: kept
//! as it is). A selection is a set of indexes into the notes; an empty one means every note, as
//! in Live when nothing is selected. Functions that only change notes keep their order (so the
//! selection stays); those that add or take away notes answer the new selection too.

use std::collections::BTreeSet;

use ripple_song::json::{Obj, Value};

/// The shortest note (lite.js noteOf).
pub const MIN_LEN: f64 = 1.0 / 64.0;
const EPS: f64 = 1e-9;
/// A note's own expression (core/lite.js NOTE_EXPR): key, name, least and most.
pub const NOTE_EXPR: [(&str, &str, f64, f64); 3] = [
    ("bend", "Bend", -48.0, 48.0),
    ("slide", "Slide", 0.0, 1.0),
    ("pressure", "Pressure", 0.0, 1.0),
];
pub const EXPR_KEYS: [&str; 3] = ["bend", "slide", "pressure"];

/// One note, its other fields kept as they came.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub p: i32,
    pub t: f64,
    pub d: f64,
    pub v: i32,
    /// The note's other fields (chance, velRange, bend, slide, pressure, ones this build
    /// doesn't know), written back as they are.
    pub rest: Option<Box<Obj>>,
}

impl Note {
    pub fn new(p: i32, t: f64, d: f64, v: i32) -> Note {
        Note {
            p,
            t,
            d,
            v,
            rest: None,
        }
    }

    /// A note as the song keeps it (lite.js noteOf made it valid).
    pub fn of(v: &Value) -> Note {
        let num = |k: &str, d: f64| v.get(k).and_then(Value::as_f64).unwrap_or(d);
        let mut rest = Obj::new();
        if let Some(o) = v.as_obj() {
            for (k, x) in o.iter() {
                if !matches!(k.as_str(), "p" | "t" | "d" | "v") {
                    rest.insert(k.clone(), x.clone());
                }
            }
        }
        Note {
            p: num("p", 60.0).round().clamp(0.0, 127.0) as i32,
            t: num("t", 0.0).max(0.0),
            d: num("d", 1.0).max(MIN_LEN),
            v: num("v", 100.0).round().clamp(1.0, 127.0) as i32,
            rest: (!rest.is_empty()).then(|| Box::new(rest)),
        }
    }

    /// The note for a command.
    pub fn to_value(&self) -> Value {
        let mut o = Obj::new();
        o.insert("p", self.p as f64);
        o.insert("t", self.t);
        o.insert("d", self.d);
        o.insert("v", self.v as f64);
        if let Some(r) = &self.rest {
            for (k, x) in r.iter() {
                o.insert(k.clone(), x.clone());
            }
        }
        Value::Obj(o)
    }

    pub fn end(&self) -> f64 {
        self.t + self.d
    }

    /// One of its other fields (`chance`, `bend`...).
    pub fn field(&self, k: &str) -> Option<&Value> {
        self.rest.as_ref().and_then(|r| r.get(k))
    }

    /// Sets one of its other fields, or takes it away (None).
    pub fn set_field(&mut self, k: &str, v: Option<Value>) {
        match v {
            Some(v) => {
                self.rest.get_or_insert_with(Default::default).insert(k, v);
            }
            None => {
                if let Some(r) = &mut self.rest {
                    r.remove(k);
                    if r.is_empty() {
                        self.rest = None;
                    }
                }
            }
        }
    }

    /// The note without its own expression (bend, slide, pressure).
    pub fn without_expr(&self) -> Note {
        let mut n = self.clone();
        for k in EXPR_KEYS {
            n.set_field(k, None);
        }
        n
    }

    /// Its chance (0..1; 1 when it says none).
    pub fn chance(&self) -> f64 {
        self.field("chance").and_then(Value::as_f64).unwrap_or(1.0)
    }
}

/// Notes and the selection after an edit that adds or takes away notes.
pub type Edited = (Vec<Note>, BTreeSet<usize>);

pub fn snap_beat(t: f64, grid: f64) -> f64 {
    (t / grid).round() * grid
}

/// Every index when nothing is selected.
pub fn scope(notes: &[Note], sel: &BTreeSet<usize>) -> BTreeSet<usize> {
    if sel.is_empty() {
        (0..notes.len()).collect()
    } else {
        sel.iter().copied().filter(|i| *i < notes.len()).collect()
    }
}

fn picked<'a>(notes: &'a [Note], sel: &BTreeSet<usize>) -> Vec<&'a Note> {
    scope(notes, sel).into_iter().map(|i| &notes[i]).collect()
}

fn map_sel(notes: &[Note], sel: &BTreeSet<usize>, f: impl Fn(&Note) -> Note) -> Vec<Note> {
    let s = scope(notes, sel);
    notes
        .iter()
        .enumerate()
        .map(|(i, n)| if s.contains(&i) { f(n) } else { n.clone() })
        .collect()
}

pub fn clamp_vel(v: f64) -> i32 {
    v.round().clamp(1.0, 127.0) as i32
}

// ---- Quantise ----

/// The quantise settings (the popover's: its grid is the roll's when `grid` is None).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quant {
    /// 0..1.
    pub amount: f64,
    pub start: bool,
    pub end: bool,
}

impl Default for Quant {
    fn default() -> Quant {
        Quant {
            amount: 1.0,
            start: true,
            end: false,
        }
    }
}

/// Pulls starts (and/or ends) toward the grid by `q.amount`. Moving the start keeps the length
/// unless the end is quantised too; an end never lands on or before its start.
pub fn quantize(notes: &[Note], sel: &BTreeSet<usize>, grid: f64, q: Quant) -> Vec<Note> {
    let a = q.amount.clamp(0.0, 1.0);
    map_sel(notes, sel, |n| {
        let t = if q.start {
            (n.t + a * (snap_beat(n.t, grid) - n.t)).max(0.0)
        } else {
            n.t
        };
        if !q.end {
            return Note { t, ..n.clone() };
        }
        let old_end = n.end();
        let mut target = snap_beat(old_end, grid);
        if target <= t + EPS {
            target = (if q.start { snap_beat(t, grid) } else { t }) + grid;
        }
        let e = old_end + a * (target - old_end);
        Note {
            t,
            d: (e - t).max(MIN_LEN),
            ..n.clone()
        }
    })
}

// ---- Moving and transposing ----

/// Moves the selection by `dt` beats and `dp` semitones as one block: it stops at the
/// keyboard's ends and at zero instead of squashing a chord.
pub fn shift(notes: &[Note], sel: &BTreeSet<usize>, dt: f64, dp: i32) -> Vec<Note> {
    let s = picked(notes, sel);
    if s.is_empty() {
        return notes.to_vec();
    }
    let lo = s.iter().map(|n| n.p).min().unwrap_or(0);
    let hi = s.iter().map(|n| n.p).max().unwrap_or(127);
    let first = s.iter().map(|n| n.t).fold(f64::INFINITY, f64::min);
    let p = dp.clamp(-lo, 127 - hi);
    let t = dt.max(-first);
    map_sel(notes, sel, |n| Note {
        t: n.t + t,
        p: n.p + p,
        ..n.clone()
    })
}

pub fn transpose(notes: &[Note], sel: &BTreeSet<usize>, dp: i32) -> Vec<Note> {
    shift(notes, sel, 0.0, dp)
}

/// Moves the selection up or down (`dir` ±1) a scale degree; notes outside the scale go to the
/// nearest one that way. Stops at the keyboard's ends as a block.
pub fn transpose_in_scale(
    notes: &[Note],
    sel: &BTreeSet<usize>,
    dir: i32,
    scale: &Scale,
) -> Vec<Note> {
    let s = scope(notes, sel);
    let next: Vec<i32> = notes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            if s.contains(&i) {
                step_scale(n.p, dir, scale)
            } else {
                n.p
            }
        })
        .collect();
    if s.iter().any(|&i| next[i] == notes[i].p) {
        return notes.to_vec(); // one hit the end
    }
    notes
        .iter()
        .zip(next)
        .map(|(n, p)| Note { p, ..n.clone() })
        .collect()
}

/// Longer or shorter by `dd` beats, never below `min`.
pub fn stretch_length(notes: &[Note], sel: &BTreeSet<usize>, dd: f64, min: f64) -> Vec<Note> {
    map_sel(notes, sel, |n| Note {
        d: (n.d + dd).max(min),
        ..n.clone()
    })
}

// ---- Velocity ----

/// Every selected note's velocity moved by `dv` (relative, as Live does for several).
pub fn add_velocity(notes: &[Note], sel: &BTreeSet<usize>, dv: i32) -> Vec<Note> {
    map_sel(notes, sel, |n| Note {
        v: clamp_vel((n.v + dv) as f64),
        ..n.clone()
    })
}

pub fn set_velocity(notes: &[Note], sel: &BTreeSet<usize>, v: i32) -> Vec<Note> {
    map_sel(notes, sel, |n| Note {
        v: clamp_vel(v as f64),
        ..n.clone()
    })
}

/// The selection's lowest and highest velocity, or None with no notes.
pub fn velocity_of(notes: &[Note], sel: &BTreeSet<usize>) -> Option<(i32, i32)> {
    let s = picked(notes, sel);
    let lo = s.iter().map(|n| n.v).min()?;
    let hi = s.iter().map(|n| n.v).max()?;
    Some((lo, hi))
}

/// Sets the selection's chance in per cent (notes.js setChance); 100 takes it off.
pub fn set_chance(notes: &[Note], sel: &BTreeSet<usize>, pct: f64) -> Vec<Note> {
    let c = (pct + 0.5).floor().clamp(0.0, 100.0);
    map_sel(notes, sel, |n| {
        let mut n = n.clone();
        n.set_field("chance", (c < 100.0).then(|| Value::Num(c / 100.0)));
        n
    })
}

/// Sets the selection's velocity range (-127..127); 0 takes it off (notes.js setVelRange).
pub fn set_vel_range(notes: &[Note], sel: &BTreeSet<usize>, r: f64) -> Vec<Note> {
    let v = (r + 0.5).floor().clamp(-127.0, 127.0);
    map_sel(notes, sel, |n| {
        let mut n = n.clone();
        n.set_field("velRange", (v != 0.0).then_some(Value::Num(v)));
        n
    })
}

/// The selection's lowest and highest chance in per cent, or None for none.
pub fn chance_of(notes: &[Note], sel: &BTreeSet<usize>) -> Option<(i32, i32)> {
    let cs: Vec<i32> = picked(notes, sel)
        .iter()
        .map(|n| (n.chance() * 100.0 + 0.5).floor() as i32)
        .collect();
    Some((*cs.iter().min()?, *cs.iter().max()?))
}

/// The selection's lowest and highest velocity range, or None for none.
pub fn vel_range_of(notes: &[Note], sel: &BTreeSet<usize>) -> Option<(i32, i32)> {
    let rs: Vec<i32> = picked(notes, sel)
        .iter()
        .map(|n| n.field("velRange").and_then(Value::as_f64).unwrap_or(0.0) as i32)
        .collect();
    Some((*rs.iter().min()?, *rs.iter().max()?))
}

// ---- Edits ----

/// Copies of the selection placed right after it (its span rounded up to the grid), selected.
pub fn duplicate(notes: &[Note], sel: &BTreeSet<usize>, grid: f64) -> Edited {
    let s = picked(notes, sel);
    if s.is_empty() {
        return (notes.to_vec(), BTreeSet::new());
    }
    let by = dup_offset(&s, grid);
    let copies: Vec<Note> = s
        .iter()
        .map(|n| Note {
            t: n.t + by,
            ..(*n).clone()
        })
        .collect();
    let mut out = notes.to_vec();
    let ids = (out.len()..out.len() + copies.len()).collect();
    out.extend(copies);
    (out, ids)
}

/// How far Duplicate moves the copies: the span rounded up to the grid.
pub fn dup_offset(s: &[&Note], grid: f64) -> f64 {
    let from = s.iter().map(|n| n.t).fold(f64::INFINITY, f64::min);
    let to = s.iter().map(|n| n.end()).fold(f64::NEG_INFINITY, f64::max);
    grid.max(((to - from) / grid - EPS).ceil() * grid)
}

/// Each note lasts until the next start in the selection; the last ones keep their length.
pub fn legato(notes: &[Note], sel: &BTreeSet<usize>) -> Vec<Note> {
    let mut starts: Vec<f64> = picked(notes, sel).iter().map(|n| n.t).collect();
    starts.sort_by(f64::total_cmp);
    starts.dedup();
    map_sel(notes, sel, |n| {
        let i = starts.partition_point(|s| *s <= n.t + EPS);
        match starts.get(i) {
            Some(next) => Note {
                d: next - n.t,
                ..n.clone()
            },
            None => n.clone(),
        }
    })
}

/// Mirrors the selection in time across its own span.
pub fn reverse(notes: &[Note], sel: &BTreeSet<usize>) -> Vec<Note> {
    let s = picked(notes, sel);
    if s.is_empty() {
        return notes.to_vec();
    }
    let a = s.iter().map(|n| n.t).fold(f64::INFINITY, f64::min);
    let b = s.iter().map(|n| n.end()).fold(f64::NEG_INFINITY, f64::max);
    map_sel(notes, sel, |n| Note {
        t: (a + b - n.end()).max(0.0),
        ..n.clone()
    })
}

/// Turns the selection upside down between its lowest and highest notes.
pub fn invert(notes: &[Note], sel: &BTreeSet<usize>) -> Vec<Note> {
    let s = picked(notes, sel);
    let (Some(lo), Some(hi)) = (s.iter().map(|n| n.p).min(), s.iter().map(|n| n.p).max()) else {
        return notes.to_vec();
    };
    map_sel(notes, sel, |n| Note {
        p: lo + hi - n.p,
        ..n.clone()
    })
}

/// Cuts each selected note at every grid line inside it.
pub fn split(notes: &[Note], sel: &BTreeSet<usize>, grid: f64) -> Edited {
    let s = scope(notes, sel);
    let mut out = Vec::with_capacity(notes.len());
    let mut ids = BTreeSet::new();
    for (i, n) in notes.iter().enumerate() {
        if !s.contains(&i) {
            out.push(n.clone());
            continue;
        }
        let end = n.end();
        let mut t = n.t;
        let mut g = (n.t / grid + EPS).floor() * grid + grid;
        while g < end - EPS {
            if g - t >= MIN_LEN - EPS {
                ids.insert(out.len());
                out.push(Note {
                    t,
                    d: g - t,
                    ..n.clone()
                });
                t = g;
            }
            g += grid;
        }
        ids.insert(out.len());
        out.push(Note {
            t,
            d: end - t,
            ..n.clone()
        });
    }
    (out, ids)
}

/// Joins the selected notes of each pitch into one, from the first start to the last end, with
/// the first one's velocity.
pub fn join(notes: &[Note], sel: &BTreeSet<usize>) -> Edited {
    let s = scope(notes, sel);
    let mut by: Vec<(i32, Vec<&Note>)> = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        if s.contains(&i) {
            match by.iter_mut().find(|(p, _)| *p == n.p) {
                Some((_, g)) => g.push(n),
                None => by.push((n.p, vec![n])),
            }
        }
    }
    let mut out: Vec<Note> = notes
        .iter()
        .enumerate()
        .filter(|(i, _)| !s.contains(i))
        .map(|(_, n)| n.clone())
        .collect();
    let mut ids = BTreeSet::new();
    for (_, mut g) in by {
        g.sort_by(|a, b| a.t.total_cmp(&b.t));
        let t = g[0].t;
        let end = g.iter().map(|n| n.end()).fold(f64::NEG_INFINITY, f64::max);
        ids.insert(out.len());
        out.push(Note {
            t,
            d: end - t,
            ..g[0].clone()
        });
    }
    (out, ids)
}

/// Takes the selection away.
pub fn delete(notes: &[Note], sel: &BTreeSet<usize>) -> Edited {
    let out = notes
        .iter()
        .enumerate()
        .filter(|(i, _)| !sel.contains(i))
        .map(|(_, n)| n.clone())
        .collect();
    (out, BTreeSet::new())
}

/// Indexes of the notes overlapping a box (`t0..t1` beats, `p0..p1` pitches, either order).
pub fn in_box(notes: &[Note], t0: f64, t1: f64, p0: i32, p1: i32) -> BTreeSet<usize> {
    let (ta, tb) = if t0 < t1 { (t0, t1) } else { (t1, t0) };
    let (pa, pb) = if p0 < p1 { (p0, p1) } else { (p1, p0) };
    notes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.p >= pa && n.p <= pb && n.t < tb && n.end() > ta)
        .map(|(i, _)| i)
        .collect()
}

// ---- Scales ----

/// core/lite.js SCALES: each mode's name and steps (ripple-song keeps the ids).
pub const SCALE_STEPS: [(&str, &str, &[i32]); 14] = [
    ("major", "Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("minor", "Minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("dorian", "Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", "Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("lydian", "Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("mixolydian", "Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("locrian", "Locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("harmonic-minor", "Harmonic Minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("melodic-minor", "Melodic Minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("major-pentatonic", "Major Pentatonic", &[0, 2, 4, 7, 9]),
    ("minor-pentatonic", "Minor Pentatonic", &[0, 3, 5, 7, 10]),
    ("blues", "Minor Blues", &[0, 3, 5, 6, 7, 10]),
    ("whole-tone", "Whole Tone", &[0, 2, 4, 6, 8, 10]),
    (
        "diminished",
        "Half-Whole Diminished",
        &[0, 1, 3, 4, 6, 7, 9, 10],
    ),
];

pub const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// A clip's scale (lite.js scaleOf).
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub on: bool,
    pub root: i32,
    pub mode: String,
}

impl Default for Scale {
    fn default() -> Scale {
        Scale {
            on: false,
            root: 0,
            mode: "major".into(),
        }
    }
}

impl Scale {
    pub fn of(v: Option<&Value>) -> Scale {
        let Some(v) = v else {
            return Scale::default();
        };
        let mode = v
            .get("mode")
            .and_then(Value::as_str)
            .filter(|m| SCALE_STEPS.iter().any(|s| s.0 == *m))
            .unwrap_or("major");
        Scale {
            on: matches!(v.get("on"), Some(Value::Bool(true))),
            root: v
                .get("root")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .round()
                .clamp(0.0, 11.0) as i32,
            mode: mode.into(),
        }
    }

    pub fn steps(&self) -> &'static [i32] {
        SCALE_STEPS
            .iter()
            .find(|s| s.0 == self.mode)
            .map_or(SCALE_STEPS[0].2, |s| s.2)
    }

    pub fn name(&self) -> &'static str {
        SCALE_STEPS
            .iter()
            .find(|s| s.0 == self.mode)
            .map_or("Major", |s| s.1)
    }

    pub fn to_value(&self) -> Value {
        let mut o = Obj::new();
        o.insert("on", self.on);
        o.insert("root", self.root as f64);
        o.insert("mode", self.mode.as_str());
        Value::Obj(o)
    }
}

pub fn in_scale(p: i32, scale: &Scale) -> bool {
    scale.steps().contains(&(p - scale.root).rem_euclid(12))
}

/// The nearest pitch in the scale (a tie goes down), kept on the keyboard.
pub fn snap_to_scale(p: i32, scale: &Scale) -> i32 {
    for d in 0..12 {
        if p - d >= 0 && in_scale(p - d, scale) {
            return p - d;
        }
        if p + d <= 127 && in_scale(p + d, scale) {
            return p + d;
        }
    }
    p
}

/// The next pitch in the scale above (`dir` 1) or below (-1), or `p` at the keyboard's end.
pub fn step_scale(p: i32, dir: i32, scale: &Scale) -> i32 {
    let mut q = p + dir;
    while (0..=127).contains(&q) {
        if in_scale(q, scale) {
            return q;
        }
        q += dir;
    }
    p
}

/// What the rows show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fold {
    #[default]
    All,
    /// Only the rows with notes.
    Notes,
    /// Only the scale's rows.
    Scale,
    /// A Drum Rack's pads, named.
    Pads,
}

/// The rows, highest first: every pitch, those with notes, or those in the scale.
pub fn rows_of(notes: &[Note], fold: Fold, scale: &Scale) -> Vec<i32> {
    let all = (0..128).rev();
    match fold {
        Fold::Notes => {
            let mut used = [false; 128];
            for n in notes {
                used[n.p as usize] = true;
            }
            let rows: Vec<i32> = all.filter(|p| used[*p as usize]).collect();
            if rows.is_empty() {
                (0..128).rev().collect()
            } else {
                rows
            }
        }
        Fold::Scale => all.filter(|p| in_scale(*p, scale)).collect(),
        _ => all.collect(),
    }
}

/// drumpads.js padRows: the pads' notes, highest first (the rack's pads, or its first 16 from
/// C1 when it has none), with every note the clip has off them.
pub fn pad_rows(pads: &[(i32, String)], notes: &[Note]) -> Vec<i32> {
    let mut set = [false; 128];
    if pads.is_empty() {
        set[36..52].fill(true);
    }
    for (p, _) in pads {
        if (0..128).contains(p) {
            set[*p as usize] = true;
        }
    }
    for n in notes {
        set[n.p as usize] = true;
    }
    (0..128).rev().filter(|p| set[*p as usize]).collect()
}

/// core/notes.js noteName: 60 is C3.
pub fn note_name(p: i32) -> String {
    format!(
        "{}{}",
        NOTE_NAMES[p.rem_euclid(12) as usize],
        p.div_euclid(12) - 2
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(p: i32, t: f64, d: f64) -> Note {
        Note::new(p, t, d, 100)
    }
    fn set(ids: &[usize]) -> BTreeSet<usize> {
        ids.iter().copied().collect()
    }
    fn none() -> BTreeSet<usize> {
        BTreeSet::new()
    }

    #[test]
    fn names_notes_as_the_page_does() {
        assert_eq!(note_name(60), "C3");
        assert_eq!(note_name(36), "C1");
        assert_eq!(note_name(0), "C-2");
        assert_eq!(note_name(127), "G8");
        assert_eq!(note_name(61), "C#3");
    }

    #[test]
    fn reads_and_writes_notes_keeping_other_fields() {
        let v =
            ripple_song::json::parse(r#"{"p":61,"t":0.5,"d":0.25,"v":90,"chance":0.5}"#).unwrap();
        let x = Note::of(&v);
        assert_eq!((x.p, x.t, x.d, x.v), (61, 0.5, 0.25, 90));
        assert_eq!(x.field("chance"), Some(&Value::Num(0.5)));
        assert_eq!(x.to_value().to_json(), v.to_json());
    }

    #[test]
    fn quantises_starts_and_ends() {
        let notes = [n(60, 0.1, 1.0), n(62, 1.4, 0.3)];
        let q = quantize(&notes, &none(), 0.5, Quant::default());
        assert!((q[0].t - 0.0).abs() < 1e-9 && (q[0].d - 1.0).abs() < 1e-9);
        assert!((q[1].t - 1.5).abs() < 1e-9);
        let half = quantize(
            &notes,
            &set(&[0]),
            0.5,
            Quant {
                amount: 0.5,
                ..Quant::default()
            },
        );
        assert!((half[0].t - 0.05).abs() < 1e-9);
        assert_eq!(half[1], notes[1]);
        let ends = quantize(
            &notes,
            &none(),
            0.5,
            Quant {
                amount: 1.0,
                start: true,
                end: true,
            },
        );
        assert!((ends[1].t - 1.5).abs() < 1e-9 && (ends[1].d - 0.5).abs() < 1e-9);
    }

    #[test]
    fn moves_as_a_block() {
        let notes = [n(126, 1.0, 1.0), n(120, 2.0, 1.0)];
        let up = shift(&notes, &none(), 0.0, 5);
        assert_eq!((up[0].p, up[1].p), (127, 121));
        let back = shift(&notes, &none(), -3.0, 0);
        assert_eq!((back[0].t, back[1].t), (0.0, 1.0));
        let one = shift(&notes, &set(&[1]), 0.5, -1);
        assert_eq!(one[0], notes[0]);
        assert_eq!((one[1].p, one[1].t), (119, 2.5));
    }

    #[test]
    fn transposes_in_the_scale() {
        let c = Scale {
            on: true,
            root: 0,
            mode: "major".into(),
        };
        let notes = [n(60, 0.0, 1.0), n(64, 0.0, 1.0), n(61, 0.0, 1.0)];
        let up = transpose_in_scale(&notes, &none(), 1, &c);
        assert_eq!((up[0].p, up[1].p, up[2].p), (62, 65, 62));
        let down = transpose_in_scale(&notes, &none(), -1, &c);
        assert_eq!((down[0].p, down[1].p, down[2].p), (59, 62, 60));
        assert!(in_scale(67, &c) && !in_scale(66, &c));
        assert_eq!(snap_to_scale(66, &c), 65);
        let rows = rows_of(&[], Fold::Scale, &c);
        assert_eq!(rows.len(), 75);
        assert_eq!(rows[0], 127);
    }

    #[test]
    fn velocity_lengths_and_edits() {
        let notes = [n(60, 0.0, 1.0), n(62, 1.0, 1.0), n(64, 3.0, 0.5)];
        let v = add_velocity(&notes, &set(&[0]), 40);
        assert_eq!((v[0].v, v[1].v), (127, 100));
        assert_eq!(velocity_of(&v, &none()), Some((100, 127)));
        let l = stretch_length(&notes, &none(), -2.0, 0.25);
        assert!(l.iter().all(|x| x.d == 0.25));
        let leg = legato(&notes, &none());
        assert_eq!((leg[0].d, leg[1].d, leg[2].d), (1.0, 2.0, 0.5));
        let rev = reverse(&notes, &none());
        assert_eq!((rev[0].t, rev[1].t, rev[2].t), (2.5, 1.5, 0.0));
        let inv = invert(&notes, &none());
        assert_eq!((inv[0].p, inv[2].p), (64, 60));
        let (dup, ids) = duplicate(&notes, &set(&[0, 1]), 0.25);
        assert_eq!(dup.len(), 5);
        assert_eq!(ids, set(&[3, 4]));
        assert_eq!((dup[3].t, dup[4].t), (2.0, 3.0));
        let (sp, ids) = split(&notes, &set(&[0]), 0.25);
        assert_eq!(sp.len(), 6);
        assert_eq!(ids, set(&[0, 1, 2, 3]));
        let (j, ids) = join(
            &[n(60, 0.0, 0.5), n(60, 1.0, 0.5), n(62, 0.0, 1.0)],
            &none(),
        );
        assert_eq!(j.len(), 2);
        assert_eq!((j[0].t, j[0].d), (0.0, 1.5));
        assert_eq!(ids.len(), 2);
        let (d, ids) = delete(&notes, &set(&[1]));
        assert_eq!(d.len(), 2);
        assert!(ids.is_empty());
        assert_eq!(in_box(&notes, 0.5, 1.5, 59, 61), set(&[0]));
    }

    #[test]
    fn folds_to_notes_and_pads() {
        let notes = [n(62, 0.0, 1.0), n(60, 0.0, 1.0)];
        assert_eq!(
            rows_of(&notes, Fold::Notes, &Scale::default()),
            vec![62, 60]
        );
        assert_eq!(rows_of(&[], Fold::Notes, &Scale::default()).len(), 128);
        let pads = pad_rows(&[(36, "Kick".into()), (38, "Snare".into())], &notes);
        assert_eq!(pads, vec![62, 60, 38, 36]);
        assert_eq!(pad_rows(&[], &[]).len(), 16);
    }
}
