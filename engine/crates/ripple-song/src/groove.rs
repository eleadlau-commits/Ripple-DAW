//! The groove pool's arithmetic (Live's Groove Pool, from its manual's "Using Grooves" chapter):
//! a groove is a pattern of hits (beat, velocity) over a loop of beats; Base measures it against
//! a grid, Quantize straightens notes onto that grid first, Timing moves them toward the
//! groove's hits, Random jitters them, Velocity follows the hits' loudness (negative: reversed),
//! and the pool's Global Amount scales Timing, Random and Velocity together (up to 130%).
//!
//! Pure functions only: no song, no undo. The commands that write grooves into the song are in
//! `cmd/groove.rs`. Between grid steps a groove's timing offsets are interpolated in straight
//! lines, so the ten built-in swing grooves (lite.js GROOVES) play exactly as they always have.

use crate::js::{clamp, round, to_number, truthy};
use crate::json::{Obj, Value};
use crate::obj;

/// Base choices (Live's): beats a grid step, and their names.
pub const BASES: [(f64, &str); 6] = [
    (1.0, "1/4"),
    (0.5, "1/8"),
    (1.0 / 3.0, "1/8T"),
    (0.25, "1/16"),
    (1.0 / 6.0, "1/16T"),
    (0.125, "1/32"),
];
/// Global Amount's top (Live: 130%).
pub const MAX_AMOUNT: f64 = 1.3;
/// A groove's loop is at most this many beats, with at most this many hits.
pub const MAX_LEN: f64 = 128.0;
pub const MAX_HITS: usize = 2048;
/// Custom grooves' ids start with this (built-in ones are swing8-54 ... swing16-71).
pub const CUSTOM_PREFIX: &str = "groove-";
/// The text format of a groove file (see [`write_file`]).
pub const FILE_FORMAT: &str = "ripple-groove/1";

const SWING_DIVS: [u32; 2] = [8, 16];
const SWING_PCS: [u32; 5] = [54, 58, 62, 66, 71];

/// A groove's pattern: hits (beat in the loop, velocity 1..127) over `len` beats.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub len: f64,
    pub hits: Vec<(f64, f64)>,
}

/// A groove's own settings in the pool (Live's Base, Quantize, Timing, Random, Velocity).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub base: f64,
    pub quantize: f64,
    pub timing: f64,
    pub random: f64,
    pub velocity: f64,
}

/// One groove of the pool, ready to apply.
#[derive(Clone, Debug, PartialEq)]
pub struct Groove {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    pub shape: Shape,
    pub params: Params,
}

/// The built-in swing grooves: (id, name, base, swing).
pub fn builtins() -> Vec<(String, String, f64, f64)> {
    SWING_DIVS
        .iter()
        .flat_map(|&d| {
            SWING_PCS.iter().map(move |&pc| {
                (
                    format!("swing{d}-{pc}"),
                    format!("Swing {d}ths {pc}%"),
                    if d == 8 { 0.5 } else { 0.25 },
                    f64::from(pc) / 100.0,
                )
            })
        })
        .collect()
}

fn builtin(id: &str) -> Option<(String, f64, f64)> {
    builtins()
        .into_iter()
        .find(|b| b.0 == id)
        .map(|(_, n, b, s)| (n, b, s))
}

/// A swing as a pattern: the pair's first step on the beat, its second at `swing` of the pair,
/// quieter the more it swings (lite.js grooveNotes' velocity).
pub fn swing_shape(base: f64, swing: f64) -> Shape {
    let pair = 2.0 * base;
    Shape {
        len: pair,
        hits: vec![
            (0.0, 127.0),
            (pair * swing, 127.0 * (1.0 - 0.4 * (swing - 0.5) * 4.0)),
        ],
    }
}

/// Whether `v` names a groove a clip can carry: a built-in one or a custom one's id.
pub fn is_groove_id(v: Option<&Value>) -> bool {
    let Some(Value::Str(g)) = v else { return false };
    builtin(g).is_some()
        || (g.starts_with(CUSTOM_PREFIX)
            && g.len() <= 40
            && g.len() > CUSTOM_PREFIX.len()
            && g.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

fn num(v: Option<&Value>, d: f64) -> f64 {
    match v {
        None | Some(Value::Null) => d,
        v => {
            let x = to_number(v);
            if x.is_finite() {
                x
            } else {
                d
            }
        }
    }
}

/// The nearest Base choice to `b` (beats).
pub fn base_of(b: f64) -> f64 {
    BASES
        .iter()
        .map(|x| x.0)
        .min_by(|x, y| {
            (x - b)
                .abs()
                .partial_cmp(&(y - b).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(0.25)
}

/// A pattern from saved data `{ len, hits: [[beat, velocity], ...] }`: hits inside the loop,
/// in order, velocities 1..127.
pub fn shape_of(v: Option<&Value>) -> Shape {
    let len = clamp(num(v.and_then(|x| x.get("len")), 4.0), 0.125, MAX_LEN);
    let mut hits: Vec<(f64, f64)> = v
        .and_then(|x| x.get("hits"))
        .and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(|h| {
                    let h = h.as_arr()?;
                    let b = num(h.first(), f64::NAN);
                    let vel = clamp(num(h.get(1), 100.0), 1.0, 127.0);
                    (b.is_finite() && b >= 0.0 && b < len).then_some((b, vel))
                })
                .collect()
        })
        .unwrap_or_default();
    hits.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    hits.truncate(MAX_HITS);
    Shape { len, hits }
}

/// A pattern as saved: `{ len, hits }` (beats and velocities to a millionth / a hundredth).
pub fn shape_value(s: &Shape) -> Obj {
    let r6 = |x: f64| round(x * 1e6) / 1e6;
    obj![
        ("len", r6(s.len)),
        (
            "hits",
            s.hits
                .iter()
                .map(|&(b, v)| Value::Arr(vec![r6(b).into(), (round(v * 100.0) / 100.0).into()]))
                .collect::<Vec<_>>()
        ),
    ]
}

/// A groove's settings from saved data, `d` the groove's defaults.
pub fn params_of(v: Option<&Value>, d: Params) -> Params {
    let g = |k: &str| v.and_then(|x| x.get(k));
    Params {
        base: g("base").map_or(d.base, |b| base_of(num(Some(b), d.base))),
        quantize: clamp(num(g("quantize"), d.quantize), 0.0, 1.0),
        timing: clamp(num(g("timing"), d.timing), 0.0, 1.0),
        random: clamp(num(g("random"), d.random), 0.0, 1.0),
        velocity: clamp(num(g("velocity"), d.velocity), -1.0, 1.0),
    }
}

fn defaults(base: f64) -> Params {
    Params {
        base,
        quantize: 0.0,
        timing: 1.0,
        random: 0.0,
        velocity: 0.0,
    }
}

/// The pool as saved in `room.groove`: `{ amount, grooves: { [id]: settings }, custom: [{ id,
/// name, len, hits, base }] }`. Its Global Amount and every groove in it, built-in ones first.
pub fn pool_of(g: Option<&Value>) -> (f64, Vec<Groove>) {
    let amount = clamp(num(g.and_then(|x| x.get("amount")), 1.0), 0.0, MAX_AMOUNT);
    let set = |id: &str| g.and_then(|x| x.get("grooves")).and_then(|x| x.get(id));
    let mut out: Vec<Groove> = builtins()
        .into_iter()
        .map(|(id, name, base, swing)| Groove {
            params: params_of(set(&id), defaults(base)),
            id,
            name,
            builtin: true,
            shape: swing_shape(base, swing),
        })
        .collect();
    for c in g
        .and_then(|x| x.get("custom"))
        .and_then(Value::as_arr)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
    {
        let id = c.get("id");
        if !is_groove_id(id) || builtin(id.and_then(Value::as_str).unwrap_or("")).is_some() {
            continue;
        }
        let id = id.and_then(Value::as_str).unwrap_or("").to_string();
        if out.iter().any(|x| x.id == id) {
            continue;
        }
        let base = base_of(num(c.get("base"), 0.25));
        out.push(Groove {
            params: params_of(set(&id), defaults(base)),
            name: match c.get("name") {
                Some(Value::Str(n)) if !n.trim().is_empty() => crate::js::slice16(n, 60),
                _ => "Groove".into(),
            },
            id,
            builtin: false,
            shape: shape_of(Some(c)),
        });
    }
    (amount, out)
}

/// The groove `id` of the pool `g` (room.groove), if there is one.
pub fn find(g: Option<&Value>, id: &str) -> Option<(f64, Groove)> {
    let (amount, all) = pool_of(g);
    all.into_iter().find(|x| x.id == id).map(|x| (amount, x))
}

/// Each grid step of the groove measured against `base`: (timing offset in beats, loudness
/// 0..1 against the groove's loudest hit). A step with no hit within half a step: (0, 1).
pub fn steps(shape: &Shape, base: f64) -> Vec<(f64, f64)> {
    let n = ((shape.len / base).round() as usize).max(1);
    let loop_len = n as f64 * base;
    let top = shape.hits.iter().fold(0.0_f64, |m, h| m.max(h.1));
    (0..n)
        .map(|k| {
            let at = k as f64 * base;
            let mut best: Option<(f64, f64)> = None;
            for &(b, v) in &shape.hits {
                // The nearest way round the loop.
                let mut d = (b - at) % loop_len;
                if d > loop_len / 2.0 {
                    d -= loop_len;
                } else if d < -loop_len / 2.0 {
                    d += loop_len;
                }
                if d.abs() < base / 2.0 - 1e-12 && best.is_none_or(|x| d.abs() < x.0.abs()) {
                    best = Some((d, v));
                }
            }
            best.map_or((0.0, 1.0), |(d, v)| {
                (d, if top > 0.0 { v / top } else { 1.0 })
            })
        })
        .collect()
}

/// ToInt32 (JavaScript's `|0`) of a whole number.
fn int32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    x.trunc().rem_euclid(4_294_967_296.0) as u32
}

/// A note's own repeatable "random" -1..1 (lite.js noteRandom: the same each time it plays,
/// and different for each pitch, so notes played together part).
pub fn note_random(t: f64, p: f64, i: usize) -> f64 {
    let mut h = int32(round(t * 960.0) * 73_856_093.0)
        ^ int32(p * 19_349_663.0)
        ^ int32(i as f64 * 83_492_791.0);
    h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
    f64::from(h ^ (h >> 15)) / 2_147_483_648.0 - 1.0
}

/// A ready groove: its steps measured against its Base.
pub struct Applier {
    base: f64,
    steps: Vec<(f64, f64)>,
    params: Params,
    amount: f64,
}

impl Applier {
    pub fn new(g: &Groove, amount: f64) -> Applier {
        Applier {
            base: g.params.base,
            steps: steps(&g.shape, g.params.base),
            params: g.params,
            amount,
        }
    }

    fn step(&self, k: f64) -> (f64, f64) {
        let n = self.steps.len() as f64;
        self.steps[k.rem_euclid(n) as usize % self.steps.len()]
    }

    /// How far (beats) a note at song beat `b` moves: Quantize toward the grid, then Timing
    /// toward the groove (interpolated between grid steps), then Random (`t`, `p`, `i`: the note's
    /// own beat in its clip, pitch and index, for its repeatable random).
    pub fn shift(&self, b: f64, t: f64, p: f64, i: usize) -> f64 {
        let base = self.base;
        let q = (b / base).round() * base;
        let bq = b + (q - b) * self.params.quantize;
        let x = bq / base;
        let k = (x + 1e-9).floor();
        let f = x - k;
        let (o0, _) = self.step(k);
        let (o1, _) = self.step(k + 1.0);
        let off = o0 + (o1 - o0) * f;
        let mut d = (bq - b) + off * self.params.timing * self.amount;
        if self.params.random > 0.0 {
            d += note_random(t, p, i) * self.params.random * self.amount * base * 0.2;
        }
        d
    }

    /// A note's velocity at song beat `b` (Velocity: toward the groove's loudness at the grid
    /// step nearest it, fully on the step, not at all half a step away; negative: reversed).
    pub fn velocity(&self, b: f64, v: f64) -> f64 {
        if self.params.velocity == 0.0 {
            return v;
        }
        let x = b / self.base;
        let near = x.round();
        let w = clamp(1.0 - (x - near).abs() * 2.0, 0.0, 1.0);
        let (_, loud) = self.step(near);
        let factor = 1.0 + self.params.velocity * self.amount * w * (loud - 1.0);
        clamp(round(v * factor), 1.0, 127.0)
    }
}

/// A clip's notes (beats `t` in the clip, pitch `p`, velocity `v`, and whatever else they carry)
/// with a groove applied, `b0` the song beat the clip's beat 0 is on (lite.js grooveNotes).
pub fn apply_notes(notes: &[Value], g: &Groove, amount: f64, b0: f64) -> Vec<Value> {
    let a = Applier::new(g, amount);
    notes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let Value::Obj(o) = n else { return n.clone() };
            let t = num(o.get("t"), 0.0);
            let p = num(o.get("p"), 60.0);
            let b = b0 + t;
            let mut o = o.clone();
            o.insert("t", (t + a.shift(b, t, p, i)).max(0.0));
            if g.params.velocity != 0.0 {
                o.insert("v", a.velocity(b, num(o.get("v"), 100.0)));
            }
            Value::Obj(o)
        })
        .collect()
}

/// Hits (beats from a clip's start, velocity) as a groove's pattern: hits closer than a
/// hundredth of a beat are one (the loudest), the loop the clip's length in whole beats.
pub fn extract(onsets: &[(f64, f64)], len: f64) -> Shape {
    let len = clamp((len - 1e-6).ceil(), 1.0, MAX_LEN);
    let mut hs: Vec<(f64, f64)> = onsets
        .iter()
        .filter(|h| h.0.is_finite() && h.0 >= -1e-9 && h.0 < len - 1e-9)
        .map(|&(b, v)| (b.max(0.0), clamp(v, 1.0, 127.0)))
        .collect();
    hs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut hits: Vec<(f64, f64)> = Vec::new();
    for h in hs {
        match hits.last_mut() {
            Some(last) if h.0 - last.0 < 0.01 => last.1 = last.1.max(h.1),
            _ => hits.push(h),
        }
    }
    hits.truncate(MAX_HITS);
    Shape { len, hits }
}

/// lite.js warpBeat: beats from the recording's start at its second `s`, through its warp
/// markers `(s, b)` at `bpm`.
pub fn warp_beat(bpm: f64, m: &[(f64, f64)], s: f64) -> f64 {
    let r = bpm / 60.0;
    let (Some(first), Some(last)) = (m.first(), m.last()) else {
        return s * r;
    };
    if s <= first.0 {
        return first.1 + (s - first.0) * r;
    }
    if s >= last.0 {
        return last.1 + (s - last.0) * r;
    }
    let mut i = 0;
    while m[i + 1].0 <= s {
        i += 1;
    }
    m[i].1 + ((s - m[i].0) * (m[i + 1].1 - m[i].1)) / (m[i + 1].0 - m[i].0)
}

/// A warped clip's time map with a groove applied, as the engine plays it: `points` its
/// (beat of the recording, frame) pairs in order, `hits` the recording's transients (frames),
/// `beat0` the song beat of the recording's beat 0. Each transient becomes a point and moves
/// with the groove (as Live's grooves on audio do, by the clip's warping); the first and last
/// points stay, so the clip starts and ends where it did. Beats stay increasing.
pub fn groove_points(
    points: &[(f64, f64)],
    hits: &[f64],
    beat0: f64,
    g: &Groove,
    amount: f64,
) -> Vec<(f64, f64)> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let (f0, f1) = (points[0].1, points[points.len() - 1].1);
    let beat_of = |f: f64| {
        let mut i = 0;
        while i + 2 < points.len() && points[i + 1].1 <= f {
            i += 1;
        }
        let (a, b) = (points[i], points[i + 1]);
        if (b.1 - a.1).abs() < 1e-12 {
            a.0
        } else {
            a.0 + (f - a.1) * (b.0 - a.0) / (b.1 - a.1)
        }
    };
    let mut all: Vec<(f64, f64, bool)> = points.iter().map(|&(b, f)| (b, f, false)).collect();
    for &f in hits {
        if f > f0 + 1.0 && f < f1 - 1.0 {
            all.push((beat_of(f), f, true));
        }
    }
    all.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    all.dedup_by(|b, a| (b.1 - a.1).abs() < 1.0);
    let a = Applier::new(g, amount);
    let last = all.len() - 1;
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(all.len());
    for (i, &(b, f, _)) in all.iter().enumerate() {
        let nb = if i == 0 || i == last {
            b
        } else {
            b + a.shift(beat0 + b, b, 0.0, i)
        };
        if out.last().is_some_and(|p| nb <= p.0 + 1e-6) {
            continue;
        }
        if i != last && nb >= all[last].0 - 1e-6 {
            continue;
        }
        out.push((nb, f));
    }
    out
}

/// A groove file's text: `{ "format": "ripple-groove/1", name, len, base, quantize, timing,
/// random, velocity, hits: [[beat, velocity], ...] }`. Live's own `.agr` files are not publicly
/// documented, so this is Ripple's own equivalent (the same contents), saved as `.agr`.
pub fn write_file(g: &Groove) -> String {
    let s = shape_value(&g.shape);
    let o = obj![
        ("format", FILE_FORMAT),
        ("name", g.name.as_str()),
        ("len", s.get("len").cloned().unwrap_or_default()),
        ("base", g.params.base),
        ("quantize", g.params.quantize),
        ("timing", g.params.timing),
        ("random", g.params.random),
        ("velocity", g.params.velocity),
        ("hits", s.get("hits").cloned().unwrap_or_default()),
    ];
    Value::Obj(o).to_json()
}

/// Reads a groove file ([`write_file`]): its name, pattern and settings, or why not.
pub fn read_file(text: &str) -> Result<(String, Shape, Params), String> {
    let v = crate::json::parse(text.trim_start_matches('\u{feff}')).map_err(|_| not_ours(text))?;
    if v.get("format").and_then(Value::as_str) != Some(FILE_FORMAT) {
        return Err(not_ours(text));
    }
    let shape = shape_of(Some(&v));
    let params = params_of(Some(&v), defaults(0.25));
    let name = match v.get("name") {
        Some(Value::Str(n)) if !n.trim().is_empty() => crate::js::slice16(n, 60),
        _ => "Groove".into(),
    };
    if !truthy(v.get("hits")) {
        return Err("This groove file has no hits.".into());
    }
    Ok((name, shape, params))
}

fn not_ours(text: &str) -> String {
    if text.trim_start().starts_with('<') || text.starts_with("\u{1f}\u{8b}") {
        "This is one of Live's own groove files: their format isn't published, so Ripple can't read them (extract the groove from a clip instead).".into()
    } else {
        "This isn't a Ripple groove file.".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn swing(id: &str, set: &str) -> (f64, Groove) {
        let pool = parse(&format!(r#"{{"amount":1,"grooves":{{"{id}":{set}}}}}"#)).unwrap();
        find(Some(&pool), id).unwrap()
    }

    /// lite.js swingBeat, the old arithmetic the built-in grooves must keep.
    fn swing_beat(b: f64, base: f64, swing: f64) -> f64 {
        let pair = 2.0 * base;
        let k = (b / pair + 1e-9).floor();
        let pos = b - k * pair;
        let mid = pair * swing;
        let to = if pos < base {
            pos * (mid / base)
        } else {
            mid + (pos - base) * ((pair - mid) / base)
        };
        k * pair + to
    }

    #[test]
    fn built_in_swings_time_as_before() {
        for (id, _, base, sw) in builtins() {
            let (amt, g) = swing(&id, "{}");
            let a = Applier::new(&g, amt);
            for i in 0..200 {
                let b = i as f64 * 0.0731;
                let want = swing_beat(b, base, sw) - b;
                assert!((a.shift(b, b, 60.0, i) - want).abs() < 1e-9, "{id} at {b}");
            }
        }
    }

    #[test]
    fn built_in_swing_velocity_as_before() {
        let (amt, g) = swing("swing8-66", r#"{"timing":1,"velocity":1}"#);
        let a = Applier::new(&g, amt);
        // On the beat: as it was; on the off-beat: quieter by 0.4 * (swing - 0.5) * 4.
        assert_eq!(a.velocity(0.0, 100.0), 100.0);
        assert_eq!(
            a.velocity(0.5, 100.0),
            round(100.0 * (1.0 - 0.4 * 0.16 * 4.0))
        );
        // A quarter step off the off-beat: half of it.
        assert_eq!(
            a.velocity(0.375, 100.0),
            round(100.0 * (1.0 - 0.2 * 0.16 * 4.0))
        );
        // Negative velocity reverses: the off-beat gets louder.
        let (amt, g) = swing("swing8-66", r#"{"velocity":-1}"#);
        assert!(Applier::new(&g, amt).velocity(0.5, 100.0) > 100.0);
    }

    #[test]
    fn note_random_matches_javascript() {
        // Values from lite.js noteRandom (node): t, p, i → r.
        for (t, p, i, want) in [
            (0.0, 60.0, 0, 0.950_662_968_680_262_6),
            (0.5, 64.0, 1, 0.208_621_353_842_318_06),
            (3.25, 36.0, 7, -0.770_148_515_701_294),
            (1000.5, 127.0, 5000, 0.815_926_308_743_655_7),
        ] {
            assert!((note_random(t, p, i) - want).abs() < 1e-12, "{t} {p} {i}");
        }
    }

    #[test]
    fn quantize_then_groove() {
        let shape = Shape {
            len: 1.0,
            hits: vec![(0.0, 127.0), (0.6, 80.0)],
        };
        let mut g = Groove {
            id: "groove-x".into(),
            name: "x".into(),
            builtin: false,
            shape,
            params: Params {
                base: 0.5,
                quantize: 1.0,
                timing: 0.0,
                random: 0.0,
                velocity: 0.0,
            },
        };
        // Quantize alone: onto the 1/8 grid.
        let a = Applier::new(&g, 1.0);
        assert!((0.47 + a.shift(0.47, 0.47, 60.0, 0) - 0.5).abs() < 1e-12);
        // Then Timing: toward the groove's hit at 0.6; Global Amount scales it.
        g.params.timing = 1.0;
        let a = Applier::new(&g, 1.0);
        assert!((0.47 + a.shift(0.47, 0.47, 60.0, 0) - 0.6).abs() < 1e-12);
        let a = Applier::new(&g, 0.5);
        assert!((0.47 + a.shift(0.47, 0.47, 60.0, 0) - 0.55).abs() < 1e-12);
        // Base 1/16 measures the same hit against a finer grid: it sits nearest 0.5 still
        // (0.6 is 0.1 from 0.5, 0.15 from 0.75), the other steps have no hit.
        g.params.base = 0.25;
        let st = steps(&g.shape, 0.25);
        assert_eq!(st.len(), 4);
        assert!((st[2].0 - 0.1).abs() < 1e-12 && st[1].0 == 0.0 && st[3].0 == 0.0);
        // Velocity from the hit's loudness against the loudest.
        assert!((st[2].1 - 80.0 / 127.0).abs() < 1e-12);
    }

    #[test]
    fn random_is_repeatable_and_per_voice() {
        let (amt, g) = swing("swing16-54", r#"{"timing":0,"random":1}"#);
        let a = Applier::new(&g, amt);
        let x = a.shift(1.0, 1.0, 60.0, 0);
        assert_eq!(x, a.shift(1.0, 1.0, 60.0, 0));
        assert_ne!(x, a.shift(1.0, 1.0, 64.0, 1));
        assert!(x.abs() <= 0.25 * 0.2);
    }

    #[test]
    fn extract_merges_chords_and_keeps_the_loop() {
        let s = extract(
            &[(0.0, 90.0), (0.004, 110.0), (0.55, 70.0), (4.2, 1.0)],
            3.5,
        );
        assert_eq!(s.len, 4.0);
        assert_eq!(s.hits, vec![(0.0, 110.0), (0.55, 70.0)]);
    }

    #[test]
    fn files_round_trip() {
        let (_, mut g) = swing("swing8-62", r#"{"quantize":0.5,"velocity":-0.25}"#);
        g.name = "Swing \"8\"".into();
        let text = write_file(&g);
        let (name, shape, params) = read_file(&text).unwrap();
        assert_eq!(name, g.name);
        assert_eq!(params, g.params);
        assert_eq!(shape.hits.len(), 2);
        assert!((shape.hits[1].0 - g.shape.hits[1].0).abs() < 1e-6);
        assert!(read_file("<?xml version=\"1.0\"?><Ableton/>")
            .unwrap_err()
            .contains("Live's own"));
        assert!(read_file("{}").is_err());
    }

    #[test]
    fn audio_points_follow_the_groove() {
        let (amt, g) = swing("swing8-66", "{}");
        // A recording at 120 bpm, a beat a 24,000 frames; transients on each eighth.
        let pts = [(0.0, 0.0), (4.0, 96_000.0)];
        let hits: Vec<f64> = (0..8).map(|k| k as f64 * 12_000.0).collect();
        let out = groove_points(&pts, &hits, 0.0, &g, amt);
        assert_eq!(out.first(), Some(&(0.0, 0.0)));
        assert_eq!(out.last(), Some(&(4.0, 96_000.0)));
        // The off-beat eighth at frame 12,000 (beat 0.5) now plays at beat 0.66.
        let p = out.iter().find(|p| p.1 == 12_000.0).unwrap();
        assert!((p.0 - 0.66).abs() < 1e-9);
        let q = out.iter().find(|p| p.1 == 24_000.0).unwrap();
        assert!((q.0 - 1.0).abs() < 1e-9);
        assert!(out.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 > w[0].1));
    }

    #[test]
    fn ids() {
        assert!(is_groove_id(Some(&Value::from("swing8-54"))));
        assert!(is_groove_id(Some(&Value::from("groove-abc12"))));
        assert!(!is_groove_id(Some(&Value::from("groove-"))));
        assert!(!is_groove_id(Some(&Value::from("swing8-55"))));
        assert!(!is_groove_id(Some(&Value::from("groove-a b"))));
    }
}
