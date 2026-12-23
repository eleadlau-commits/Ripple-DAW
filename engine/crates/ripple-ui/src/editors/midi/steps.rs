//! Step sequencer clips (Live 13's Step Sequencer): core/steps.js in Rust, for the roll's step
//! view. A MIDI clip may carry a step pattern (`seq`), which writes ordinary notes into the
//! clip, so the engine, export and every note edit work on it unchanged; the pattern is kept
//! only to edit it as steps again. The pattern owns the notes it renders, found again by pitch,
//! start and length: an edit takes the old pattern's notes out and puts the new one's in, and
//! every other note stays. Saved as the page saves it (`{ mode, lanes: [{ p, steps, rate, dir,
//! swing, hits: [{ s, v, c?, vr?, g?, r?, o?, p? }] }] }`).

use ripple_song::json::{Obj, Value};

use super::notes::Note;

pub const MAX_STEPS: usize = 128;
pub const MAX_LANES: usize = 16;
pub const MAX_REPEATS: f64 = 8.0;
pub const MAX_GATE: f64 = 8.0;
/// 1/32, 1/16T, 1/16, 1/8T, 1/8, 1/4.
pub const STEP_RATES: [f64; 6] = [0.125, 1.0 / 6.0, 0.25, 1.0 / 3.0, 0.5, 1.0];
pub const RATE_NAMES: [&str; 6] = ["1/32", "1/16T", "1/16", "1/8T", "1/8", "1/4"];
pub const STEP_DIRS: [&str; 3] = ["fwd", "rev", "pingpong"];
pub const DIR_NAMES: [&str; 3] = [">", "<", "<>"];
pub const STEP_COUNTS: [usize; 7] = [8, 16, 24, 32, 48, 64, 128];
/// Kick, snare, closed and open hat (a Drum Rack's pads).
pub const DRUM_LANES: [i32; 4] = [36, 38, 42, 46];
const MIN_D: f64 = 1.0 / 64.0;
const EPS: f64 = 1e-5;

fn jround(x: f64) -> f64 {
    (x + 0.5).floor()
}
fn fine(x: f64) -> f64 {
    jround(x * 1e6) / 1e6
}
fn num(v: Option<&Value>, d: f64) -> f64 {
    v.and_then(Value::as_f64)
        .filter(|x| x.is_finite())
        .unwrap_or(d)
}

/// One step that plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub s: usize,
    pub v: i32,
    /// Chance 0..1 (1 when None).
    pub c: Option<f64>,
    pub vr: Option<i32>,
    /// Length in steps (1 when None).
    pub g: Option<f64>,
    /// Repeats in the step (1 when None).
    pub r: Option<u32>,
    /// Offset in steps (0 when None).
    pub o: Option<f64>,
    /// Melodic: its pitch.
    pub p: Option<i32>,
}

impl Hit {
    pub fn new(s: usize, v: i32) -> Hit {
        Hit {
            s,
            v,
            c: None,
            vr: None,
            g: None,
            r: None,
            o: None,
            p: None,
        }
    }

    /// steps.js hitOf: made valid, its defaults left out.
    fn of(x: &Value, steps: usize) -> Option<Hit> {
        let s = jround(num(x.get("s"), -1.0));
        if s < 0.0 || s >= steps as f64 {
            return None;
        }
        let mut h = Hit::new(
            s as usize,
            jround(num(x.get("v"), 100.0)).clamp(1.0, 127.0) as i32,
        );
        let c = (jround(num(x.get("c"), 1.0) * 100.0) / 100.0).clamp(0.0, 1.0);
        h.c = (c < 1.0).then_some(c);
        let vr = jround(num(x.get("vr"), 0.0)).clamp(-127.0, 127.0) as i32;
        h.vr = (vr != 0).then_some(vr);
        let g = fine(num(x.get("g"), 1.0)).clamp(0.05, MAX_GATE);
        h.g = (g != 1.0).then_some(g);
        let r = jround(num(x.get("r"), 1.0)).clamp(1.0, MAX_REPEATS) as u32;
        h.r = (r > 1).then_some(r);
        let o = (jround(num(x.get("o"), 0.0) * 100.0) / 100.0).clamp(-0.5, 0.5);
        h.o = (o != 0.0).then_some(o);
        h.p = x
            .get("p")
            .and_then(Value::as_f64)
            .filter(|p| p.is_finite())
            .map(|p| jround(p).clamp(0.0, 127.0) as i32);
        Some(h)
    }

    fn to_value(&self) -> Value {
        let mut o = Obj::new();
        o.insert("s", self.s as f64);
        o.insert("v", self.v as f64);
        if let Some(c) = self.c {
            o.insert("c", c);
        }
        if let Some(x) = self.vr {
            o.insert("vr", x as f64);
        }
        if let Some(x) = self.g {
            o.insert("g", x);
        }
        if let Some(x) = self.r {
            o.insert("r", x as f64);
        }
        if let Some(x) = self.o {
            o.insert("o", x);
        }
        if let Some(x) = self.p {
            o.insert("p", x as f64);
        }
        Value::Obj(o)
    }
}

/// A lane: a drum's note (or the melodic lane's home pitch), its own length, rate, direction
/// and swing.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub p: i32,
    pub steps: usize,
    pub rate: f64,
    pub dir: &'static str,
    pub swing: f64,
    pub hits: Vec<Hit>,
}

impl Lane {
    pub fn new(p: i32, steps: usize, rate: f64) -> Lane {
        Lane {
            p,
            steps,
            rate,
            dir: "fwd",
            swing: 0.0,
            hits: Vec::new(),
        }
    }
    pub fn hit(&self, s: usize) -> Option<&Hit> {
        self.hits.iter().find(|h| h.s == s)
    }
}

/// A step pattern.
#[derive(Clone, Debug, PartialEq)]
pub struct Seq {
    pub melodic: bool,
    pub lanes: Vec<Lane>,
}

pub fn rate_of(x: f64) -> f64 {
    STEP_RATES.iter().copied().fold(STEP_RATES[0], |a, b| {
        if (b - x).abs() < (a - x).abs() {
            b
        } else {
            a
        }
    })
}

impl Seq {
    /// A pattern made valid (steps.js seqOf: each lane's steps, rate, direction, swing; hits
    /// in range, one a step, in order; drum lanes one a pitch); None for none.
    pub fn of(x: Option<&Value>) -> Option<Seq> {
        let x = x?;
        let lanes = x.get("lanes")?.as_arr()?;
        let melodic = x.get("mode").and_then(Value::as_str) == Some("melodic");
        let take = if melodic { 1 } else { MAX_LANES };
        let mut out: Vec<Lane> = Vec::new();
        for l in lanes.iter().take(take) {
            let steps = jround(num(l.get("steps"), 16.0)).clamp(1.0, MAX_STEPS as f64) as usize;
            let p =
                jround(num(l.get("p"), if melodic { 60.0 } else { 36.0 })).clamp(0.0, 127.0) as i32;
            let mut hits: Vec<Hit> = Vec::new();
            for h in l.get("hits").and_then(Value::as_arr).map_or(&[][..], |a| a) {
                if let Some(mut h) = Hit::of(h, steps) {
                    if !hits.iter().any(|x| x.s == h.s) {
                        if !melodic {
                            h.p = None;
                        }
                        hits.push(h);
                    }
                }
            }
            hits.sort_by_key(|h| h.s);
            let dir = l
                .get("dir")
                .and_then(Value::as_str)
                .and_then(|d| STEP_DIRS.iter().find(|x| **x == d).copied())
                .unwrap_or("fwd");
            let lane = Lane {
                p,
                steps,
                rate: rate_of(num(l.get("rate"), 0.25)),
                dir,
                swing: (jround(num(l.get("swing"), 0.0) * 100.0) / 100.0).clamp(0.0, 1.0),
                hits,
            };
            if !melodic && out.iter().any(|o| o.p == lane.p) {
                continue;
            }
            out.push(lane);
        }
        (!out.is_empty()).then_some(Seq {
            melodic,
            lanes: out,
        })
    }

    /// Made valid again after an edit (steps past a shorter length go, and so on).
    fn valid(self) -> Seq {
        Seq::of(Some(&self.to_value())).unwrap_or(self)
    }

    pub fn to_value(&self) -> Value {
        let mut o = Obj::new();
        o.insert("mode", if self.melodic { "melodic" } else { "drum" });
        let lanes: Vec<Value> = self
            .lanes
            .iter()
            .map(|l| {
                let mut x = Obj::new();
                x.insert("p", l.p as f64);
                x.insert("steps", l.steps as f64);
                x.insert("rate", l.rate);
                x.insert("dir", l.dir);
                x.insert("swing", l.swing);
                x.insert(
                    "hits",
                    Value::Arr(l.hits.iter().map(Hit::to_value).collect()),
                );
                Value::Obj(x)
            })
            .collect();
        o.insert("lanes", Value::Arr(lanes));
        Value::Obj(o)
    }

    /// A new pattern: drum lanes on a Drum Rack's first pads, or one melodic lane at `p`.
    pub fn new(melodic: bool, steps: usize, rate: f64, p: i32) -> Seq {
        let lanes = if melodic {
            vec![Lane::new(p, steps, rate)]
        } else {
            DRUM_LANES
                .iter()
                .map(|x| Lane::new(*x, steps, rate))
                .collect()
        };
        Seq { melodic, lanes }.valid()
    }
}

/// Which of a lane's steps plays at its j-th step from the clip's start.
pub fn step_index(j: usize, n: usize, dir: &str) -> usize {
    match dir {
        "rev" => n - 1 - (j % n),
        "pingpong" if n > 1 => {
            let period = 2 * n - 2;
            let m = j % period;
            if m < n {
                m
            } else {
                period - m
            }
        }
        _ => j % n,
    }
}

/// A rendered note with the lane and step that wrote it.
#[derive(Clone, Debug)]
pub struct Made {
    pub note: Note,
    pub lane: usize,
    pub s: usize,
}

/// The notes a pattern writes over `from`..`from + len` beats of the clip.
pub fn render(seq: Option<&Seq>, from: f64, len: f64) -> Vec<Made> {
    let mut out = Vec::new();
    let Some(seq) = seq else { return out };
    let end = from + len;
    for (li, lane) in seq.lanes.iter().enumerate() {
        if lane.hits.is_empty() {
            continue;
        }
        let count = (len / lane.rate + EPS).floor() as usize;
        for j in 0..count {
            let Some(h) = lane.hit(step_index(j, lane.steps, lane.dir)) else {
                continue;
            };
            let r = h.r.unwrap_or(1) as f64;
            let g = h.g.unwrap_or(1.0);
            let swing = if j % 2 == 1 {
                lane.swing * lane.rate / 2.0
            } else {
                0.0
            };
            let t0 = from + (j as f64 + h.o.unwrap_or(0.0)) * lane.rate + swing;
            let d = fine(MIN_D.max(if r > 1.0 {
                g.min(1.0) * lane.rate / r
            } else {
                g * lane.rate
            }));
            for i in 0..r as usize {
                let t = fine(from.max(t0 + (i as f64 * lane.rate) / r));
                if t >= end - EPS {
                    break;
                }
                let mut n = Note::new(h.p.unwrap_or(lane.p), t, d, h.v);
                if let Some(c) = h.c.filter(|c| *c < 1.0) {
                    n.set_field("chance", Some(Value::Num(c)));
                }
                if let Some(vr) = h.vr.filter(|v| *v != 0) {
                    n.set_field("velRange", Some(Value::Num(vr as f64)));
                }
                out.push(Made {
                    note: n,
                    lane: li,
                    s: h.s,
                });
            }
        }
    }
    out.sort_by(|a, b| a.note.t.total_cmp(&b.note.t).then(a.note.p.cmp(&b.note.p)));
    out
}

fn same(a: &Note, b: &Note) -> bool {
    a.p == b.p && (a.t - b.t).abs() < EPS && (a.d - b.d).abs() < EPS
}

fn sort(v: &mut [Note]) {
    v.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.p.cmp(&b.p)));
}

/// Takes `owned` out of `notes`, each once: (kept, taken).
fn take_out(notes: &[Note], owned: &[Note]) -> (Vec<Note>, Vec<Note>) {
    let mut left: Vec<&Note> = owned.iter().collect();
    let (mut kept, mut taken) = (Vec::new(), Vec::new());
    for n in notes {
        match left.iter().position(|m| same(m, n)) {
            Some(i) => {
                left.remove(i);
                taken.push(n.clone());
            }
            None => kept.push(n.clone()),
        }
    }
    (kept, taken)
}

/// A clip's notes after its pattern changes from `before` to `after`: the old pattern's notes
/// go, the new one's come, every other note stays (a note made again keeps its expression).
pub fn apply(
    notes: &[Note],
    before: Option<&Seq>,
    after: Option<&Seq>,
    from: f64,
    len: f64,
) -> Vec<Note> {
    let old: Vec<Note> = render(before, from, len)
        .into_iter()
        .map(|m| m.note)
        .collect();
    let (mut kept, taken) = take_out(notes, &old);
    for m in render(after, from, len) {
        let mut n = m.note;
        if let Some(o) = taken.iter().find(|o| same(o, &n)) {
            for k in super::notes::EXPR_KEYS {
                if let Some(v) = o.field(k) {
                    n.set_field(k, Some(v.clone()));
                }
            }
        }
        kept.push(n);
    }
    sort(&mut kept);
    kept
}

/// The pattern as the clip has it now: steps whose notes were all deleted as notes go.
pub fn reconcile(seq: &Seq, notes: &[Note], from: f64, len: f64) -> Seq {
    let tagged = render(Some(seq), from, len);
    let owned: Vec<Note> = tagged.iter().map(|m| m.note.clone()).collect();
    let (_, taken) = take_out(notes, &owned);
    let mut left: Vec<Note> = taken;
    let mut live = std::collections::HashSet::new();
    let mut rendered = std::collections::HashSet::new();
    for m in &tagged {
        rendered.insert((m.lane, m.s));
        if let Some(i) = left.iter().position(|x| same(x, &m.note)) {
            left.remove(i);
            live.insert((m.lane, m.s));
        }
    }
    let mut out = seq.clone();
    for (li, l) in out.lanes.iter_mut().enumerate() {
        l.hits
            .retain(|h| !rendered.contains(&(li, h.s)) || live.contains(&(li, h.s)));
    }
    out
}

/// A clip's notes as a pattern (Live 13's convert): notes on the grid of `rate` become steps,
/// a lane per pitch (drum) or one lane with a pitch per step (melodic; the default when no two
/// notes start together). Only steps that write exactly the notes the clip has are taken, so
/// converting never changes what plays.
pub fn from_notes(notes: &[Note], from: f64, len: f64, rate: f64, mode: Option<bool>) -> Seq {
    let rate = rate_of(rate);
    let inside: Vec<&Note> = notes
        .iter()
        .filter(|n| n.t >= from - EPS && n.t < from + len - EPS)
        .collect();
    let mut starts: Vec<f64> = inside.iter().map(|n| n.t).collect();
    starts.sort_by(f64::total_cmp);
    let melodic = mode
        .unwrap_or_else(|| !(starts.windows(2).any(|w| w[1] - w[0] < EPS) || inside.is_empty()));
    let steps = ((len / rate + EPS).floor() as usize).clamp(1, MAX_STEPS);
    let hit_for = |n: &Note| -> Option<Hit> {
        let k = (n.t - from) / rate;
        let s = jround(k);
        if (k - s).abs() > EPS / rate || s >= steps as f64 || s < 0.0 {
            return None;
        }
        let mut h = Hit::new(s as usize, n.v);
        h.g = Some(fine(n.d / rate));
        h.c = n.field("chance").and_then(Value::as_f64);
        h.vr = n
            .field("velRange")
            .and_then(Value::as_f64)
            .filter(|x| *x != 0.0)
            .map(|x| x as i32);
        Some(h)
    };
    let lanes: Vec<Lane> = if melodic {
        let mut hits: Vec<Hit> = Vec::new();
        for n in &inside {
            if let Some(mut h) = hit_for(n) {
                if !hits.iter().any(|x| x.s == h.s) {
                    h.p = Some(n.p);
                    hits.push(h);
                }
            }
        }
        let mut ps: Vec<i32> = hits.iter().filter_map(|h| h.p).collect();
        ps.sort();
        let p = ps.get(ps.len() / 2).copied().unwrap_or(60);
        let mut l = Lane::new(p, steps, rate);
        l.hits = hits;
        vec![l]
    } else {
        let mut pitches: Vec<i32> = inside.iter().map(|n| n.p).collect();
        pitches.sort();
        pitches.dedup();
        pitches.truncate(MAX_LANES);
        if pitches.is_empty() {
            return Seq::new(false, 16, rate, 60);
        }
        pitches
            .into_iter()
            .map(|p| {
                let mut l = Lane::new(p, steps, rate);
                for n in inside.iter().filter(|n| n.p == p) {
                    if let Some(h) = hit_for(n) {
                        if !l.hits.iter().any(|x| x.s == h.s) {
                            l.hits.push(h);
                        }
                    }
                }
                l
            })
            .collect()
    };
    let mut seq = Seq { melodic, lanes }.valid();
    // Keep only steps that write notes the clip already has.
    let tagged = render(Some(&seq), from, len);
    let mut pool: Vec<&Note> = notes.iter().collect();
    let mut bad = std::collections::HashSet::new();
    for m in &tagged {
        match pool.iter().position(|x| same(x, &m.note)) {
            Some(i) => {
                pool.remove(i);
            }
            None => {
                bad.insert((m.lane, m.s));
            }
        }
    }
    if !bad.is_empty() {
        for (li, l) in seq.lanes.iter_mut().enumerate() {
            l.hits.retain(|h| !bad.contains(&(li, h.s)));
        }
    }
    seq
}

// ---- Edits (each answers a new pattern) ----

/// A step on (with `hit`'s settings) or off, whatever it was.
pub fn set_step(seq: &Seq, li: usize, s: usize, on: bool, hit: &Hit) -> Seq {
    let mut out = seq.clone();
    let Some(l) = out.lanes.get_mut(li) else {
        return out;
    };
    let has = l.hit(s).is_some();
    if has == on {
        return out;
    }
    if on {
        l.hits.push(Hit { s, ..hit.clone() });
    } else {
        l.hits.retain(|h| h.s != s);
    }
    out.valid()
}

/// A step's settings changed (a step that is off is turned on).
pub fn set_hit(seq: &Seq, li: usize, s: usize, f: impl FnOnce(&mut Hit)) -> Seq {
    let mut out = seq.clone();
    let Some(l) = out.lanes.get_mut(li) else {
        return out;
    };
    let mut h = l.hit(s).cloned().unwrap_or_else(|| Hit::new(s, 100));
    f(&mut h);
    h.s = s;
    l.hits.retain(|x| x.s != s);
    l.hits.push(h);
    out.valid()
}

/// A lane's settings changed (steps past a shorter length go).
pub fn set_lane(seq: &Seq, li: usize, f: impl FnOnce(&mut Lane)) -> Seq {
    let mut out = seq.clone();
    if let Some(l) = out.lanes.get_mut(li) {
        f(l);
    }
    out.valid()
}

/// Every lane's length or rate at once.
pub fn set_all(seq: &Seq, steps: Option<usize>, rate: Option<f64>) -> Seq {
    let mut out = seq.clone();
    for l in &mut out.lanes {
        if let Some(s) = steps {
            l.steps = s;
        }
        if let Some(r) = rate {
            l.rate = r;
        }
    }
    out.valid()
}

/// Turns a lane's steps round by `by` (positive: later), within its length.
pub fn rotate(seq: &Seq, li: usize, by: i64) -> Seq {
    set_lane(seq, li, |l| {
        let n = l.steps as i64;
        for h in &mut l.hits {
            h.s = (h.s as i64 + by).rem_euclid(n) as usize;
        }
    })
}

pub fn clear_lane(seq: &Seq, li: usize) -> Seq {
    set_lane(seq, li, |l| l.hits.clear())
}

/// A drum lane for the next pitch nobody plays (from the highest up).
pub fn add_lane(seq: &Seq) -> Seq {
    if seq.melodic || seq.lanes.len() >= MAX_LANES {
        return seq.clone();
    }
    let used: Vec<i32> = seq.lanes.iter().map(|l| l.p).collect();
    let mut q = used.iter().copied().max().unwrap_or(35).max(35) + 1;
    while used.contains(&q) && q < 127 {
        q += 1;
    }
    if used.contains(&q) || q > 127 {
        return seq.clone();
    }
    let like = seq.lanes.last().cloned().unwrap_or(Lane::new(36, 16, 0.25));
    let mut out = seq.clone();
    out.lanes.push(Lane::new(q, like.steps, like.rate));
    out.valid()
}

pub fn remove_lane(seq: &Seq, li: usize) -> Seq {
    if seq.lanes.len() <= 1 {
        return seq.clone();
    }
    let mut out = seq.clone();
    out.lanes.remove(li);
    out.valid()
}

/// Drum to melodic: one lane, each step the highest pitch that played on it. Melodic to drum:
/// a lane per pitch played.
pub fn set_mode(seq: &Seq, melodic: bool) -> Seq {
    if seq.melodic == melodic {
        return seq.clone();
    }
    let first = seq.lanes[0].clone();
    if melodic {
        let mut hits: Vec<Hit> = Vec::new();
        for l in &seq.lanes {
            for h in &l.hits {
                if h.s >= first.steps {
                    continue;
                }
                match hits.iter_mut().find(|x| x.s == h.s) {
                    Some(x) if x.p.unwrap_or(0) < l.p => {
                        *x = Hit {
                            p: Some(l.p),
                            ..h.clone()
                        }
                    }
                    Some(_) => {}
                    None => hits.push(Hit {
                        p: Some(l.p),
                        ..h.clone()
                    }),
                }
            }
        }
        let p = match hits.first() {
            Some(h) => h.p.unwrap_or(60),
            None => seq.lanes[(seq.lanes.len() - 1) / 2].p + 24,
        };
        let mut l = first;
        l.p = p;
        l.hits = hits;
        return Seq {
            melodic: true,
            lanes: vec![l],
        }
        .valid();
    }
    let mut ps: Vec<i32> = first.hits.iter().map(|h| h.p.unwrap_or(first.p)).collect();
    ps.sort();
    ps.dedup();
    ps.truncate(MAX_LANES);
    if ps.is_empty() {
        return Seq::new(false, first.steps, first.rate, 60);
    }
    let lanes = ps
        .into_iter()
        .map(|p| {
            let mut l = first.clone();
            l.p = p;
            l.hits = first
                .hits
                .iter()
                .filter(|h| h.p.unwrap_or(first.p) == p)
                .map(|h| Hit {
                    p: None,
                    ..h.clone()
                })
                .collect();
            l
        })
        .collect();
    Seq {
        melodic: false,
        lanes,
    }
    .valid()
}

/// What a step parameter shows and takes (the bars under the grid).
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub key: &'static str,
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub def: f64,
    pub step: f64,
}

pub const PARAMS: [Param; 7] = [
    Param {
        key: "v",
        name: "Velocity",
        min: 1.0,
        max: 127.0,
        def: 100.0,
        step: 1.0,
    },
    Param {
        key: "c",
        name: "Chance",
        min: 0.0,
        max: 1.0,
        def: 1.0,
        step: 0.01,
    },
    Param {
        key: "g",
        name: "Length",
        min: 0.05,
        max: 4.0,
        def: 1.0,
        step: 0.05,
    },
    Param {
        key: "r",
        name: "Repeat",
        min: 1.0,
        max: MAX_REPEATS,
        def: 1.0,
        step: 1.0,
    },
    Param {
        key: "o",
        name: "Offset",
        min: -0.5,
        max: 0.5,
        def: 0.0,
        step: 0.01,
    },
    Param {
        key: "vr",
        name: "Vel range",
        min: -127.0,
        max: 127.0,
        def: 0.0,
        step: 1.0,
    },
    Param {
        key: "p",
        name: "Pitch",
        min: -12.0,
        max: 12.0,
        def: 0.0,
        step: 1.0,
    },
];

pub fn param(key: &str) -> Param {
    PARAMS
        .iter()
        .copied()
        .find(|p| p.key == key)
        .unwrap_or(PARAMS[0])
}

impl Param {
    pub fn share(&self, v: f64) -> f64 {
        (v - self.min) / (self.max - self.min)
    }
    pub fn value(&self, share: f64) -> f64 {
        let v = self.min + share.clamp(0.0, 1.0) * (self.max - self.min);
        (jround(v / self.step) * self.step).clamp(self.min, self.max)
    }
    pub fn text(&self, x: f64) -> String {
        let sign = if x > 0.0 { "+" } else { "" };
        match self.key {
            "c" | "g" => format!("{}%", jround(x * 100.0)),
            "r" => format!("×{}", jround(x)),
            "o" => format!("{sign}{}%", jround(x * 100.0)),
            "vr" | "p" => format!("{sign}{}", jround(x)),
            _ => format!("{}", jround(x)),
        }
    }
    /// A step's value of it (its default when it doesn't say).
    pub fn of(&self, lane: &Lane, h: &Hit) -> f64 {
        match self.key {
            "v" => h.v as f64,
            "c" => h.c.unwrap_or(1.0),
            "g" => h.g.unwrap_or(1.0),
            "r" => h.r.unwrap_or(1) as f64,
            "o" => h.o.unwrap_or(0.0),
            "vr" => h.vr.unwrap_or(0) as f64,
            _ => (h.p.unwrap_or(lane.p) - lane.p) as f64,
        }
    }
    /// Sets it on a step (pitch: from the lane's own).
    pub fn set(&self, lane_p: i32, h: &mut Hit, v: f64) {
        match self.key {
            "v" => h.v = v.round().clamp(1.0, 127.0) as i32,
            "c" => h.c = Some(v),
            "g" => h.g = Some(v),
            "r" => h.r = Some(v.round() as u32),
            "o" => h.o = Some(v),
            "vr" => h.vr = Some(v.round() as i32),
            _ => h.p = Some((lane_p + v.round() as i32).clamp(0, 127)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(p: i32, t: f64, d: f64) -> Note {
        Note::new(p, t, d, 100)
    }

    #[test]
    fn renders_and_applies_steps() {
        let mut s = Seq::new(false, 16, 0.25, 60);
        s = set_step(&s, 0, 0, true, &Hit::new(0, 100));
        s = set_step(&s, 0, 4, true, &Hit::new(0, 90));
        let notes = apply(&[n(70, 3.5, 0.5)], None, Some(&s), 0.0, 4.0);
        assert_eq!(notes.len(), 3);
        assert_eq!((notes[0].p, notes[0].t, notes[0].d), (36, 0.0, 0.25));
        assert_eq!(notes[1].t, 1.0);
        // Taking a step off takes its note, the hand-drawn one stays.
        let off = set_step(&s, 0, 4, false, &Hit::new(4, 100));
        let after = apply(&notes, Some(&s), Some(&off), 0.0, 4.0);
        assert_eq!(after.len(), 2);
        assert!(after.iter().any(|x| x.p == 70));
    }

    #[test]
    fn converts_notes_without_changing_them() {
        let notes = [n(60, 0.0, 0.25), n(62, 0.5, 0.25), n(64, 0.6, 0.25)];
        let s = from_notes(&notes, 0.0, 4.0, 0.25, None);
        assert!(s.melodic);
        assert_eq!(s.lanes[0].hits.len(), 2);
        let back = apply(&notes, Some(&s), Some(&s), 0.0, 4.0);
        assert_eq!(back.len(), 3);
        let drums = from_notes(&[n(36, 0.0, 0.25), n(38, 0.0, 0.25)], 0.0, 4.0, 0.25, None);
        assert!(!drums.melodic);
        assert_eq!(drums.lanes.len(), 2);
    }

    #[test]
    fn reconciles_deleted_steps() {
        let s = set_step(
            &Seq::new(false, 16, 0.25, 60),
            0,
            2,
            true,
            &Hit::new(2, 100),
        );
        let r = reconcile(&s, &[], 0.0, 4.0);
        assert!(r.lanes[0].hits.is_empty());
    }

    #[test]
    fn edits_lanes() {
        let s = Seq::new(false, 16, 0.25, 60);
        let s = set_step(&s, 1, 0, true, &Hit::new(0, 100));
        let r = rotate(&s, 1, 1);
        assert_eq!(r.lanes[1].hits[0].s, 1);
        assert_eq!(add_lane(&s).lanes.len(), 5);
        assert_eq!(remove_lane(&s, 0).lanes.len(), 3);
        let m = set_mode(&s, true);
        assert!(m.melodic);
        assert_eq!(m.lanes[0].hits[0].p, Some(38));
        let short = set_all(&r, Some(1), None);
        assert!(short.lanes[1].hits.is_empty());
        assert_eq!(step_index(5, 4, "pingpong"), 1);
        assert_eq!(step_index(0, 4, "rev"), 3);
        let x = param("o");
        assert_eq!(x.value(1.0), 0.5);
        assert_eq!(x.text(0.25), "+25%");
    }

    #[test]
    fn reads_and_writes_the_page_pattern() {
        let v = ripple_song::json::parse(
            r#"{"mode":"drum","lanes":[{"p":36,"steps":16,"rate":0.25,"dir":"fwd","swing":0,"hits":[{"s":0,"v":100,"c":0.5,"r":2}]}]}"#,
        )
        .unwrap();
        let s = Seq::of(Some(&v)).unwrap();
        assert_eq!(s.lanes[0].hits[0].c, Some(0.5));
        assert_eq!(Seq::of(Some(&s.to_value())), Some(s.clone()));
        let made = render(Some(&s), 0.0, 1.0);
        assert_eq!(made.len(), 2);
        assert_eq!(made[0].note.chance(), 0.5);
    }
}
