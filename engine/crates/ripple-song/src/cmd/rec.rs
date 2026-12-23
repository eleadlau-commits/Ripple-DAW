//! Recording and capture (M30 songrec): what was played, recorded or launched written into
//! the song, one undo step a take (a pass, a capture, a gesture), as the page's JS wrote it
//! before (app.js recordMidi, captureMidi; session.js captureInto, landRecordings' MIDI slots;
//! lite.js clipToSlot, slotToArrangement, compToArrangement; autorec.js and clipenv.js's slot
//! envelope writes; song.js endFollow). That JS is now only the oracle of the differential
//! test (core/tests/song-rs-rec.test.js, core/tests/rec-oracle.js).
//!
//! The page keeps what belongs to the live input: the note events as played (passes, punch,
//! MPE expression: capture.js), Capture's tempo found from the playing, which tracks are armed.
//! What becomes of them in the song (beats through the tempo map, the record quantisation,
//! overdub into the clip underneath, the clips, slots, scenes and loop made) is here.
//!
//! Commands:
//! - `recordMidi {lanes, from, to, notes, grid?, merge?, name?, cc?}`: notes played (song
//!   seconds: `{ p, t, d, v, x? }`, `x` each expression's points at seconds from the note's
//!   start) between `from` and `to` become a clip on each instrument track of `lanes`, or (with
//!   `merge`) go into the MIDI clip there under them, which grows to hold them. `cc` (controller
//!   lanes in beats from `from`): written into the clip (laid over its own when merged).
//!   Answers each lane's clip (null where none).
//! - `captureLoop {lanes, at, bars, notes, bpm?}`: Capture MIDI while stopped: `notes` (beats)
//!   as a clip `bars` bars long from the bar the playhead (`at`, s) is in, on each lane, and a
//!   loop over it; `bpm`: the song's tempo first (found from the playing).
//! - `captureSlots {lanes, notes, beats, from?}` or `{lanes, notes, at, to, grid?, from?}`:
//!   Capture in Session View: the notes (beats; or song seconds played from `at` to `to`, put
//!   in beats on the grid, the clip that long) in each instrument lane's first empty slot from
//!   scene index `from` (a new scene at the end when there is none). Answers
//!   `[{ lane, scene, row }]`.
//! - `recordSlot {lane, scene, at, end, rate, notes, name?, passes?, take?}`: a Session Record
//!   on a MIDI track landing in its slot: `notes` at seconds from `at` (frames at `rate`, as
//!   the engine counts; `end` too); `passes` ([{ from, to }] frames): loop recording's passes,
//!   each a take, `take` the one that plays.
//! - `clipToSlot {id, lane, scene}`: an arrangement clip copied into a slot.
//! - `slotToArrangement {lane, slot, at, base?, end, mime?}`: what a slot played from `at` to
//!   `end` (its loop counted from `base`) written into the arrangement (Record Session into
//!   Arrangement: one command per stretch, the list one step).
//! - `compToArrangement {lane, scene, at}`: a slot's takes onto its track (take lanes, comped).
//! - `setSlotEnvelope {lane, scene, key, points}`: a slot's clip envelope (none: taken off).
//! - `endFollow {bpm}`: following an outside tempo ended (song.js followTempo applies each
//!   followed tempo as a quiet `setTempo`): one step from the song at `bpm` (where following
//!   began) to the song as it is, every edit made meanwhile kept.

use crate::cmd::clips::{clip_of, midi_clips_of, take_group_parts};
use crate::js::{finite, max, min, round, to_number, truthy};
use crate::json::{Obj, Value};
use crate::lite::{
    add_midi_clip, clip_envelopes_of, env_loop, lane_kind, norm_midi_keep, note_of, update_midi,
};
use crate::model::{make_item, s, update_item};
use crate::obj;
use crate::session::{self, session_slot, slot_of};
use crate::song::{Error, Tx};
use crate::tempo::TempoMap;

/// The commands this module runs.
pub const NAMES: &[&str] = &[
    "recordMidi",
    "captureLoop",
    "captureSlots",
    "recordSlot",
    "clipToSlot",
    "slotToArrangement",
    "compToArrangement",
    "setSlotEnvelope",
    "endFollow",
];

/// The undo step's name a command of this family gets when it names none (the page's).
pub fn label(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "recordMidi" => "Record MIDI",
        "captureLoop" | "captureSlots" => "Capture MIDI",
        "recordSlot" => "Record into slot",
        "clipToSlot" => "Copy clip to slot",
        "slotToArrangement" => "Record Session into Arrangement",
        "compToArrangement" => "Comp to Arrangement",
        "setSlotEnvelope" => "Clip envelope",
        "endFollow" => "Tempo (sync)",
        _ => return None,
    })
}

fn num(v: Option<&Value>, d: f64) -> f64 {
    finite(v, d)
}
fn arr(v: Option<&Value>) -> Vec<Value> {
    v.and_then(Value::as_arr).cloned().unwrap_or_default()
}
fn lanes(c: &Obj) -> Vec<f64> {
    arr(c.get("lanes"))
        .iter()
        .filter_map(|l| match l {
            Value::Num(x) => Some(*x),
            _ => None,
        })
        .collect()
}
/// Whether `lane` is an instrument track (tracksOf(...)[lane]?.instrument).
fn instrument(tx: &Tx, lane: f64) -> bool {
    matches!(lane_kind(tx, lane), Some((false, _, true)))
}

/// Runs a command of this family.
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Value, Error> {
    let none = Value::Null;
    match name {
        "recordMidi" => record_midi(tx, c, now),
        "captureLoop" => capture_loop(tx, c, now),
        "captureSlots" => capture_slots(tx, c, now),
        "recordSlot" => record_slot(tx, c, now),
        "clipToSlot" => {
            let id = c.get("id").unwrap_or(&none);
            let lane = c.get("lane").unwrap_or(&none);
            let scene = c.get("scene").unwrap_or(&none);
            clip_to_slot(tx, id, lane, scene, now)
        }
        "slotToArrangement" => slot_to_arrangement(tx, c, now).map(Value::Arr),
        "compToArrangement" => comp_to_arrangement(tx, c, now).map(Value::Arr),
        "setSlotEnvelope" => set_slot_envelope(tx, c, now),
        "endFollow" => end_follow(tx, c, now),
        _ => Ok(Value::Null),
    }
}

// ---- Notes played, into clips ----

/// mpe.js exprInBeats: a note's expression (`x`: { key: [[s, v], ...] }) as beats from its start.
fn expr_in_beats(n: &Value, out: &mut Obj, beats: impl Fn(f64) -> f64) {
    let Some(Value::Obj(x)) = n.get("x").filter(|x| truthy(Some(x))) else {
        return;
    };
    for (k, pts) in x.iter() {
        let list: Vec<Value> = arr(Some(pts))
            .iter()
            .map(|p| {
                let s = to_number(p.as_arr().and_then(|p| p.first()));
                let v = p
                    .as_arr()
                    .and_then(|p| p.get(1))
                    .cloned()
                    .unwrap_or_default();
                Value::Arr(vec![Value::Num(max(0.0, beats(s))), v])
            })
            .collect();
        out.insert(k.clone(), list);
    }
}

/// capture.js quantizeBeats: starts on a grid of `grid` beats counted from song beat `origin`.
fn quantize(notes: &mut [Obj], grid: f64, origin: f64) {
    if grid.is_nan() || grid <= 0.0 {
        return;
    }
    for n in notes.iter_mut() {
        let t = to_number(n.get("t"));
        n.insert("t", max(0.0, round((t + origin) / grid) * grid - origin));
    }
}

/// app.js clipNotes: notes in song seconds as a clip starting at `at` has them (beats from its
/// start), starts on the record quantisation's grid of the song; those before it dropped.
fn clip_notes(list: &[Value], at: f64, tm: &TempoMap, grid: f64) -> Vec<Obj> {
    let b0 = tm.beat_at(at);
    let mut out: Vec<Obj> = list
        .iter()
        .map(|n| {
            let t = to_number(n.get("t"));
            let d = to_number(n.get("d"));
            let b = tm.beat_at(t);
            let mut o = obj![
                ("p", n.get("p").cloned().unwrap_or_default()),
                ("t", b - b0),
                ("d", max(1.0 / 64.0, tm.beat_at(t + d) - b)),
                ("v", n.get("v").cloned().unwrap_or_default())
            ];
            expr_in_beats(n, &mut o, |s| tm.beat_at(t + s) - b);
            o
        })
        .collect();
    quantize(&mut out, grid, b0);
    out.retain(|n| to_number(n.get("t")) >= -1e-6);
    out
}

/// lite.js mergeNotes: a new note on the same key and beat as an old one takes its place.
fn merge_notes(old: &[Value], add: &[Obj]) -> Vec<Value> {
    let same = |o: &Value, n: &Obj| {
        n.get("p") == o.get("p")
            && (to_number(n.get("t")) - to_number(o.get("t"))).abs() < 1.0 / 64.0
    };
    let mut out: Vec<Obj> = old
        .iter()
        .filter(|o| !add.iter().any(|n| same(o, n)))
        .map(|o| note_of(o, true))
        .collect();
    out.extend(add.iter().map(|n| note_of(&Value::Obj(n.clone()), true)));
    out.sort_by(|a, b| {
        let d = to_number(a.get("t")) - to_number(b.get("t"));
        let d = if d == 0.0 || d.is_nan() {
            to_number(a.get("p")) - to_number(b.get("p"))
        } else {
            d
        };
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    out.into_iter().map(Value::Obj).collect()
}

#[allow(clippy::too_many_arguments)]
/// app.js mergeIntoClip: notes (song seconds) played over `range` go into clip `c`, which grows
/// to hold them; `cc` laid over its lanes.
fn merge_into(
    tx: &mut Tx,
    c: &Obj,
    notes: &[Value],
    range: (f64, f64),
    tm: &TempoMap,
    grid: f64,
    cc: Option<&Obj>,
    now: f64,
) -> Result<Value, Error> {
    let mut at = to_number(c.get("at"));
    let mut len = to_number(c.get("len"));
    let mut old = arr(c.get("notes"));
    if range.0 < at - 1e-6 {
        let shift = tm.beat_at(at) - tm.beat_at(range.0);
        for n in old.iter_mut() {
            if let Value::Obj(o) = n {
                let t = to_number(o.get("t"));
                o.insert("t", t + shift);
            }
        }
        len += at - range.0;
        at = range.0;
    }
    if range.1 > at + len {
        len = range.1 - at;
    }
    let offset = to_number(c.get("offset"));
    let mut add = clip_notes(notes, at, tm, grid);
    for n in add.iter_mut() {
        let t = to_number(n.get("t"));
        n.insert("t", t + offset);
    }
    let mut changes = obj![("at", at), ("len", len), ("notes", merge_notes(&old, &add))];
    if let Some(cc) = cc.filter(|cc| !cc.is_empty()) {
        let mine = match c.get("cc") {
            Some(Value::Obj(o)) => o.clone(),
            _ => Obj::new(),
        };
        changes.insert("cc", crate::cmd::clips::merge_lanes(&mine, cc));
    }
    update_midi(tx, c.get("id").unwrap_or(&Value::Null), &changes, now)
}

/// The first MIDI clip on `lane` overlapping `range` (lite.js midiClipsOf order). Only clips
/// saved on that lane are read in their normal form (a song's clips are, from its open on):
/// a take in a 2,000-clip song doesn't normalise every clip.
fn clip_under(tx: &Tx, lane: f64, range: (f64, f64)) -> Option<Obj> {
    let list = tx.room().get("midi").and_then(Value::as_arr)?;
    list.iter()
        .filter(|c| truthy(c.get("id")))
        .filter(|c| {
            !matches!(c.get("lane"), Some(Value::Num(_)))
                || crate::js::clamp(
                    round(num(c.get("lane"), 0.0)),
                    0.0,
                    crate::lite::MAX_TRACKS - 1.0,
                ) == lane
        })
        .map(norm_midi_keep)
        .find(|c| {
            let at = to_number(c.get("at"));
            let len = to_number(c.get("len"));
            c.get("lane") == Some(&Value::Num(lane))
                && at < range.1 - 1e-6
                && at + len > range.0 + 1e-6
        })
}

/// app.js recordMidi's and captureMidi's (playing) edit.
fn record_midi(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let range = (num(c.get("from"), 0.0), num(c.get("to"), 0.0));
    if range.1.is_nan() || range.1 <= range.0 {
        return Ok(Value::Arr(Vec::new()));
    }
    let notes = arr(c.get("notes"));
    let grid = num(c.get("grid"), 0.0);
    let merge = truthy(c.get("merge"));
    let name = c.get("name").cloned().unwrap_or_else(|| s("Recorded"));
    let cc = c.get("cc").and_then(Value::as_obj).cloned();
    let tm = TempoMap::of_room(tx.room());
    let mut out = Vec::new();
    for lane in lanes(c) {
        if !instrument(tx, lane) {
            out.push(Value::Null);
            continue;
        }
        if let Some(under) = merge.then(|| clip_under(tx, lane, range)).flatten() {
            out.push(merge_into(
                tx,
                &under,
                &notes,
                range,
                &tm,
                grid,
                cc.as_ref(),
                now,
            )?);
            continue;
        }
        let list: Vec<Value> = clip_notes(&notes, range.0, &tm, grid)
            .into_iter()
            .map(Value::Obj)
            .collect();
        let f = obj![
            ("lane", lane),
            ("at", range.0),
            ("len", range.1 - range.0),
            ("name", name.clone()),
            ("notes", list)
        ];
        let made = add_midi_clip(tx, &f, now)?;
        out.push(match (&made, &cc) {
            (Value::Obj(m), Some(cc)) => update_midi(
                tx,
                m.get("id").unwrap_or(&Value::Null),
                &obj![("cc", cc.clone())],
                now,
            )?,
            _ => made,
        });
    }
    Ok(Value::Arr(out))
}

/// lite.js barAt's start and length (beats) of the bar beat `b` is in.
fn bar_at(tm: &TempoMap, b: f64) -> (f64, f64) {
    let sig = tm
        .sigs
        .iter()
        .rev()
        .find(|m| m.b <= b)
        .copied()
        .unwrap_or(tm.sigs[0]);
    let n = ((b - sig.b) / sig.beats + 1e-9).floor();
    (sig.b + n * sig.beats, sig.beats)
}

/// app.js captureMidi's edit while stopped.
fn capture_loop(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    if let Some(bpm) = c.get("bpm").filter(|b| !b.is_null()) {
        crate::time::set_tempo(tx, &obj![("bpm", bpm.clone())], now)?;
    }
    let tm = TempoMap::of_room(tx.room());
    let b = tm.beat_at(num(c.get("at"), 0.0));
    let (b0, beats) = bar_at(&tm, b + 1e-6);
    let at = tm.time_at(b0);
    let end = tm.time_at(b0 + num(c.get("bars"), 1.0) * beats);
    let notes = c.get("notes").cloned().unwrap_or(Value::Arr(Vec::new()));
    let mut out = Vec::new();
    for lane in lanes(c) {
        let f = obj![
            ("lane", lane),
            ("at", at),
            ("len", end - at),
            ("name", "Captured"),
            ("notes", notes.clone())
        ];
        out.push(add_midi_clip(tx, &f, now)?);
    }
    crate::time::set_loop(tx, &obj![("start", at), ("end", end), ("on", true)], now)?;
    Ok(Value::Arr(out))
}

/// session.js captureInto's edit.
fn capture_slots(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let from = num(c.get("from"), 0.0);
    let mut notes = c.get("notes").cloned().unwrap_or(Value::Arr(Vec::new()));
    let mut beats = c.get("beats").cloned().unwrap_or(Value::Num(4.0));
    // Played with the transport running: notes in song seconds from `at` to `to`, put in
    // beats on the record quantisation's grid (`grid`), the clip as long as that.
    if let Some(Value::Num(at)) = c.get("at") {
        let tm = TempoMap::of_room(tx.room());
        let list = clip_notes(&arr(Some(&notes)), *at, &tm, num(c.get("grid"), 0.0));
        notes = Value::Arr(list.into_iter().map(Value::Obj).collect());
        let to = num(c.get("to"), *at);
        beats = Value::Num(max(0.25, tm.beat_at(to) - tm.beat_at(*at)));
    }
    let mut out = Vec::new();
    for lane in lanes(c) {
        if !instrument(tx, lane) {
            continue;
        }
        let (ids, full) = session::scenes_and_row(tx.room(), lane);
        let found = (0..ids.len()).find(|&k| k as f64 >= from && !full[k]);
        let (i, scene) = match found {
            Some(k) => (k, ids[k].clone()),
            None => {
                let sc = session::add_scene(tx, Some(&Value::Num(ids.len() as f64)), None, now)?;
                let Some(id) = sc.get("id").cloned() else {
                    continue;
                };
                (ids.len(), id)
            }
        };
        let slot = Value::Obj(obj![
            ("kind", "midi"),
            ("name", "Captured"),
            ("notes", notes.clone()),
            ("loop", beats.clone())
        ]);
        let set = session::set_slot(tx, &Value::Num(lane), &scene, Some(&slot), now)?;
        if truthy(Some(&set)) {
            out.push(Value::Obj(obj![
                ("lane", lane),
                ("scene", scene),
                ("row", i as f64)
            ]));
        }
    }
    Ok(Value::Arr(out))
}

/// session.js landRecordings' MIDI slot (and passesSlot's): notes at seconds from `at`.
fn record_slot(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let rate = num(c.get("rate"), 48_000.0);
    let at = num(c.get("at"), 0.0);
    let end = num(c.get("end"), at);
    let tm = TempoMap::of_room(tx.room());
    let beat_of = |f: f64| tm.beat_at(f / rate);
    let played = arr(c.get("notes"));
    let note = |n: &Value, b0: f64| {
        let t = to_number(n.get("t"));
        let d = to_number(n.get("d"));
        let on = beat_of(at + t * rate);
        let mut o = obj![
            ("p", n.get("p").cloned().unwrap_or_default()),
            ("t", on - b0),
            ("d", beat_of(at + (t + d) * rate) - on),
            ("v", n.get("v").cloned().unwrap_or_default())
        ];
        expr_in_beats(n, &mut o, |x| beat_of(at + (t + x) * rate) - on);
        Value::Obj(o)
    };
    let passes = arr(c.get("passes"));
    let slot = if passes.len() > 1 {
        let pass = num(c.get("pass"), 0.0);
        let looped = beat_of(at + pass) - beat_of(at);
        let takes: Vec<Value> = passes
            .iter()
            .enumerate()
            .map(|(j, ps)| {
                let (f0, f1) = (to_number(ps.get("from")), to_number(ps.get("to")));
                let b0 = beat_of(f0);
                let notes: Vec<Value> = played
                    .iter()
                    .filter(|n| {
                        let f = at + to_number(n.get("t")) * rate;
                        f >= f0 && f < f1
                    })
                    .map(|n| note(n, b0))
                    .collect();
                Value::Obj(obj![
                    ("id", format!("t{}", j + 1)),
                    ("name", format!("Take {}", j + 1)),
                    ("notes", notes)
                ])
            })
            .collect();
        let k =
            (num(c.get("take"), (takes.len() - 1) as f64).max(0.0) as usize).min(takes.len() - 1);
        let chosen = takes[k].clone();
        obj![
            ("kind", "midi"),
            (
                "name",
                c.get("name").cloned().unwrap_or_else(|| s("Recording"))
            ),
            ("loop", looped),
            ("notes", chosen.get("notes").cloned().unwrap_or_default()),
            ("takes", takes),
            (
                "comp",
                vec![Value::Obj(obj![
                    ("from", 0.0),
                    ("to", looped),
                    ("take", chosen.get("id").cloned().unwrap_or_default())
                ])]
            )
        ]
    } else {
        let b0 = beat_of(at);
        let notes: Vec<Value> = played.iter().map(|n| note(n, b0)).collect();
        obj![
            ("kind", "midi"),
            (
                "name",
                c.get("name").cloned().unwrap_or_else(|| s("Recorded"))
            ),
            ("loop", beat_of(end) - b0),
            ("notes", notes)
        ]
    };
    let lane = c.get("lane").cloned().unwrap_or_default();
    let scene = c.get("scene").cloned().unwrap_or_default();
    session::set_slot(tx, &lane, &scene, Some(&Value::Obj(slot)), now)
}

// ---- Between the arrangement and the session ----

/// lite.js slotFromClip: an arrangement clip as a slot, looping its length.
fn slot_from_clip(tx: &Tx, id: &Value) -> Option<Obj> {
    let tm = TempoMap::of_room(tx.room());
    if let Some(c) = midi_clips_of(tx)
        .into_iter()
        .find(|c| c.get("id") == Some(id))
    {
        let at = to_number(c.get("at"));
        let offset = to_number(c.get("offset"));
        let len = tm.beat_at(at + to_number(c.get("len"))) - tm.beat_at(at);
        let notes: Vec<Value> = arr(c.get("notes"))
            .into_iter()
            .filter_map(|n| {
                let Value::Obj(mut o) = n else { return None };
                let t = to_number(o.get("t")) - offset;
                if !(t >= -1e-9 && t < len) {
                    return None;
                }
                let d = to_number(o.get("d"));
                o.insert("t", max(0.0, t));
                o.insert("d", min(d, len - max(0.0, t)));
                Some(Value::Obj(o))
            })
            .collect();
        let mut x = obj![
            ("kind", "midi"),
            ("name", c.get("name").cloned().unwrap_or_default()),
            ("notes", notes),
            ("loop", len),
            (
                "cc",
                crate::cmd::clips::lanes_in(c.get("cc"), offset, offset + len, -offset)
            )
        ];
        if let Some(g) = c.get("groove") {
            x.insert("groove", g.clone());
        }
        if let Some(Value::Obj(env)) = c.get("envelopes").filter(|e| truthy(Some(e))) {
            let mut out = Obj::new();
            for (k, ps) in env.iter() {
                let list: Vec<Value> = arr(Some(ps))
                    .into_iter()
                    .map(|p| {
                        let mut p = p.as_arr().cloned().unwrap_or_default();
                        if let Some(t) = p.first_mut() {
                            *t = Value::Num(max(0.0, to_number(Some(t)) - offset));
                        }
                        Value::Arr(p)
                    })
                    .collect();
                out.insert(k.clone(), list);
            }
            x.insert("envelopes", out);
        }
        if let Some(l) = c.get("envLoop") {
            x.insert("envLoop", l.clone());
        }
        if offset < 1e-9 {
            if let Some(q) = c.get("seq") {
                x.insert("seq", q.clone());
            }
        }
        return slot_of(Some(&Value::Obj(x)));
    }
    let i = tx
        .song()
        .items()
        .iter()
        .position(|it| it.get("id") == Some(id))?;
    let item = &tx.song().items()[i];
    if item.get("room") != Some(&tx.song().room_id()) {
        return None;
    }
    let c = clip_of(item, tx.room())?;
    let f = c.stretch;
    let start = c.source(c.offset);
    let end = c.source(c.offset + c.len);
    let take = crate::cmd::clips::active_take(item)?;
    let name = {
        let text = item.get("text").filter(|t| truthy(Some(t)));
        let tn = take.get("name").filter(|t| truthy(Some(t)));
        let n = match text.or(tn) {
            Some(v) => crate::js::to_string(Some(v)),
            None => "Recording".to_string(),
        };
        crate::js::slice16(&n, 80)
    };
    let mut x = obj![
        ("kind", "audio"),
        ("media", take.get("media").cloned().unwrap_or_default()),
        ("name", name),
        ("offset", start),
        ("len", end - start),
        ("seconds", c.raw),
        (
            "gain",
            crate::js::clamp(num(item.get("gain"), 1.0), 0.0, 4.0)
        ),
        ("fadeIn", c.fade_in / f),
        ("fadeOut", c.fade_out / f),
        ("warp", crate::lite::warp_of(Some(item))),
        ("loop", tm.beat_at(c.at + c.len) - tm.beat_at(c.at)),
        ("envelopes", clip_envelopes_of(item.get("envelopes")))
    ];
    if let Some(l) = env_loop(item.get("envLoop")) {
        x.insert("envLoop", l);
    }
    slot_of(Some(&Value::Obj(x)))
}

/// lite.js clipToSlot: null when there is no such clip or it doesn't fit the track.
fn clip_to_slot(
    tx: &mut Tx,
    id: &Value,
    lane: &Value,
    scene: &Value,
    now: f64,
) -> Result<Value, Error> {
    let Some(x) = slot_from_clip(tx, id) else {
        return Ok(Value::Null);
    };
    if !session::fits(tx, lane, &x) {
        return Ok(Value::Null);
    }
    session::set_slot(tx, lane, scene, Some(&Value::Obj(x)), now)
}

/// lite.js slotTiming's loop (s), and an audio slot's stretch and length (s), at `bpm`.
fn timing(x: &Obj, bpm: f64) -> (f64, f64, f64) {
    let beat = 60.0 / bpm;
    let looped = to_number(x.get("loop")) * beat;
    let w = x.get("warp");
    let f = if truthy(w.and_then(|w| w.get("on"))) {
        to_number(w.and_then(|w| w.get("bpm"))) / bpm
    } else {
        1.0
    };
    (looped, f, to_number(x.get("len")) * f)
}

fn room_bpm(tx: &Tx) -> f64 {
    to_number(crate::time::tempo_of(tx.room().get("tempo")).get("bpm"))
}

/// lite.js slotToArrangement.
fn slot_to_arrangement(tx: &mut Tx, c: &Obj, now: f64) -> Result<Vec<Value>, Error> {
    let at = num(c.get("at"), f64::NAN);
    let end = num(c.get("end"), f64::NAN);
    let base = num(c.get("base"), at);
    let lane = c.get("lane").cloned().unwrap_or(Value::Num(0.0));
    let mime = c.get("mime").cloned().unwrap_or_else(|| s("audio/wav"));
    place_slot(tx, c.get("slot"), lane, at, base, end, mime, now)
}

#[allow(clippy::too_many_arguments)]
fn place_slot(
    tx: &mut Tx,
    slot: Option<&Value>,
    lane: Value,
    at: f64,
    base: f64,
    end: f64,
    mime: Value,
    now: f64,
) -> Result<Vec<Value>, Error> {
    let Some(x) = slot_of(slot) else {
        return Ok(Vec::new());
    };
    if end.is_nan() || at.is_nan() || end <= at {
        return Ok(Vec::new());
    }
    let bpm = room_bpm(tx);
    let (looped, f, tlen) = timing(&x, bpm);
    if looped.is_nan() || looped <= 0.0 {
        return Ok(Vec::new());
    }
    let first = max(0.0, ((at - base) / looped - 1e-9).floor());
    let mut made = Vec::new();
    if x.get("kind") == Some(&s("midi")) {
        let beat = 60.0 / bpm;
        let sl = to_number(x.get("loop"));
        // slotTiming's notes: those inside the loop, cut at its end, in seconds.
        let tn: Vec<(Value, f64, f64, Value)> = arr(x.get("notes"))
            .iter()
            .filter(|n| to_number(n.get("t")) < sl)
            .map(|n| {
                let t = to_number(n.get("t"));
                (
                    n.get("p").cloned().unwrap_or_default(),
                    t * beat,
                    min(to_number(n.get("d")), sl - t) * beat,
                    n.get("v").cloned().unwrap_or_default(),
                )
            })
            .collect();
        let mut notes = Vec::new();
        let mut k = first;
        while base + k * looped < end {
            let st = base + k * looped;
            for (p, t, d, v) in &tn {
                let on = st + t;
                if on < at - 1e-9 || on >= end {
                    continue;
                }
                notes.push(Value::Obj(obj![
                    ("p", p.clone()),
                    ("t", (on - at) / beat),
                    ("d", min(*d, end - on) / beat),
                    ("v", v.clone())
                ]));
            }
            k += 1.0;
        }
        let f = obj![
            ("lane", lane),
            ("at", at),
            ("len", end - at),
            ("name", x.get("name").cloned().unwrap_or_default()),
            ("notes", notes)
        ];
        let c = add_midi_clip(tx, &f, now)?;
        let Value::Obj(co) = &c else {
            return Ok(Vec::new());
        };
        let id = co.get("id").cloned().unwrap_or_default();
        if let Some(env) = x.get("envelopes") {
            let el = x
                .get("envLoop")
                .map(|v| to_number(Some(v)))
                .filter(|l| *l != 0.0);
            let el = el.unwrap_or(sl);
            let into = ((at - base) / beat) % el;
            let notes: Vec<Value> = arr(co.get("notes"))
                .into_iter()
                .map(|n| match n {
                    Value::Obj(mut o) => {
                        let t = to_number(o.get("t"));
                        o.insert("t", t + into);
                        Value::Obj(o)
                    }
                    n => n,
                })
                .collect();
            let mut ch = obj![
                ("offset", into),
                ("notes", notes),
                ("envelopes", env.clone()),
                ("envLoop", el)
            ];
            if let Some(g) = x.get("groove") {
                ch.insert("groove", g.clone());
            }
            return Ok(vec![update_midi(tx, &id, &ch, now)?]);
        }
        if let Some(g) = x.get("groove").filter(|g| truthy(Some(g))) {
            return Ok(vec![update_midi(
                tx,
                &id,
                &obj![("groove", g.clone())],
                now,
            )?]);
        }
        return Ok(vec![c]);
    }
    let offset = to_number(x.get("offset"));
    let mut k = first;
    while base + k * looped < end {
        let st = base + k * looped;
        k += 1.0;
        let from = max(st, at);
        let to = min(st + min(looped, tlen), end);
        if to - from < 1e-3 {
            continue;
        }
        let tm = TempoMap::of_room(tx.room());
        let fields = obj![
            ("kind", "memo"),
            ("media", x.get("media").cloned().unwrap_or_default()),
            ("mime", mime.clone()),
            ("seconds", x.get("seconds").cloned().unwrap_or_default()),
            ("takeName", "Take 1"),
            ("text", x.get("name").cloned().unwrap_or_default()),
            ("at", tm.grid_time(Some(&Value::Num(from)))),
            ("lane", lane.clone())
        ];
        let item = make_item(tx, &fields, now)?;
        let id = item.get("id").cloned().unwrap_or_default();
        let warp = x
            .get("warp")
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default();
        crate::lite::set_warp(tx, &id, &warp, now)?;
        crate::lite::trim_clip(
            tx,
            &id,
            Some(&Value::Num(offset + (from - st) / f)),
            Some(&Value::Num(offset + (to - st) / f)),
            now,
        )?;
        // As the JS spread them: a field the slot doesn't have is left out.
        let mut fade = Obj::new();
        let edge = |on: bool, k: &str| {
            if on {
                x.get(k).cloned()
            } else {
                Some(Value::Num(0.0))
            }
        };
        if let Some(v) = edge(from == st, "fadeIn") {
            fade.insert("in", v);
        }
        if let Some(v) = edge(to == st + tlen, "fadeOut") {
            fade.insert("out", v);
        }
        let mut ch = Obj::new();
        if let Some(g) = x.get("gain") {
            ch.insert("gain", g.clone());
        }
        ch.insert("fade", fade);
        if let Some(e) = x.get("envelopes") {
            ch.insert("envelopes", e.clone());
        }
        if let Some(l) = x.get("envLoop").filter(|l| truthy(Some(l))) {
            ch.insert("envLoop", l.clone());
        }
        update_item(tx, &id, &ch, &[], now)?;
        if let Some(i) = tx.find(&id) {
            made.push(tx.item(i).clone());
        }
    }
    Ok(made)
}

/// lite.js compToArrangement.
fn comp_to_arrangement(tx: &mut Tx, c: &Obj, now: f64) -> Result<Vec<Value>, Error> {
    let none = Value::Null;
    let lane = c.get("lane").unwrap_or(&none).clone();
    let scene = c.get("scene").unwrap_or(&none);
    let at = num(c.get("at"), 0.0);
    let Some(x) = session_slot(tx.room(), &lane, scene) else {
        return Ok(Vec::new());
    };
    let bpm = room_bpm(tx);
    let (looped, _, len) = timing(&x, bpm);
    let slot = Value::Obj(x.clone());
    let wav = s("audio/wav");
    if x.get("kind") == Some(&s("midi")) {
        return place_slot(tx, Some(&slot), lane, at, at, at + looped, wav, now);
    }
    let Some(takes) = x.get("takes").and_then(Value::as_arr).cloned() else {
        return place_slot(
            tx,
            Some(&slot),
            lane,
            at,
            at,
            at + min(looped, len),
            wav,
            now,
        );
    };
    let warp = x.get("warp");
    let bpm_v = if truthy(warp.and_then(|w| w.get("on"))) {
        warp.and_then(|w| w.get("bpm")).cloned().unwrap_or_default()
    } else {
        Value::Null
    };
    let list: Vec<Value> = takes
        .iter()
        .map(|t| {
            Value::Obj(obj![
                ("media", t.get("media").cloned().unwrap_or_default()),
                ("mime", "audio/wav"),
                ("seconds", t.get("seconds").cloned().unwrap_or_default()),
                ("name", t.get("name").cloned().unwrap_or_default())
            ])
        })
        .collect();
    let g = obj![
        ("lane", lane.clone()),
        ("at", at),
        ("text", x.get("name").cloned().unwrap_or_default()),
        ("bpm", bpm_v),
        ("takes", list)
    ];
    let item = crate::cmd::clips::add_take_group(tx, &g, now)?;
    let Some(gid) = item.get("id").cloned() else {
        return Ok(Vec::new());
    };
    if let Value::Num(l) = lane {
        crate::tracks::set_track(tx, l as usize, &obj![("takeLanes", true)], now)?;
    }
    let Some((origin, f, ids, _)) = take_group_parts(tx, &gid) else {
        return Ok(Vec::new());
    };
    for cp in arr(x.get("comp")) {
        let k = takes.iter().position(|t| t.get("id") == cp.get("take"));
        let take = k.and_then(|k| ids.get(k)).cloned().unwrap_or_default();
        let from = origin + to_number(cp.get("from")) * f;
        let to = origin + to_number(cp.get("to")) * f;
        crate::cmd::clips::comp_range(tx, &gid, &take, from, to, now)?;
    }
    let segs = take_group_parts(tx, &gid).map(|p| p.3).unwrap_or_default();
    if to_number(x.get("gain")) != 1.0 {
        for id in &segs {
            update_item(
                tx,
                id,
                &obj![("gain", x.get("gain").cloned().unwrap_or_default())],
                &[],
                now,
            )?;
        }
    }
    let segs = take_group_parts(tx, &gid).map(|p| p.3).unwrap_or_default();
    Ok(segs
        .iter()
        .filter_map(|id| tx.find(id).map(|i| tx.item(i).clone()))
        .collect())
}

/// clipenv.js's and autorec.js's write of a slot's clip envelope `key` (no points: taken off).
fn set_slot_envelope(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let none = Value::Null;
    let lane = c.get("lane").unwrap_or(&none);
    let scene = c.get("scene").unwrap_or(&none);
    let key = crate::js::to_string(c.get("key"));
    let Some(x) = session_slot(tx.room(), lane, scene) else {
        return Ok(Value::Null);
    };
    let mut env = match x.get("envelopes") {
        Some(Value::Obj(o)) => o.clone(),
        _ => Obj::new(),
    };
    match c
        .get("points")
        .filter(|p| p.as_arr().is_some_and(|a| !a.is_empty()))
    {
        Some(p) => {
            env.insert(key, p.clone());
        }
        None => {
            env.remove(&key);
        }
    }
    session::update_slot(tx, lane, scene, &obj![("envelopes", env)], now)
}

// ---- A followed tempo ----

/// song.js endFollow: the song now (a followed tempo applied quietly) as one step from the
/// song at `bpm`: the tempo goes back there, and the ops that bring it back here are made as
/// the step, so undo lands on the song at `bpm` with every edit made meanwhile.
fn end_follow(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let Some(bpm) = c
        .get("bpm")
        .filter(|b| matches!(b, Value::Num(x) if *x > 0.0))
    else {
        return Ok(Value::Null);
    };
    let n0 = tx.len();
    crate::time::set_tempo(tx, &obj![("bpm", bpm.clone())], now)?;
    // What takes the song back to now, made as the step's change.
    let back = tx.take_since(n0);
    if back.is_empty() {
        return Ok(Value::Null);
    }
    for op in back.into_iter().rev() {
        tx.op(op)?;
    }
    Ok(Value::Bool(true))
}

/// lite.js slotFromClip, read from a song (the browser's Save to User Clips): arrangement clip
/// `id` as a slot, looping its length; None when there is no such clip.
pub fn clip_as_slot(song: &crate::Song, id: &str) -> Option<Obj> {
    let mut s = song.clone();
    s.set_logging(false);
    let mut out = None;
    let id = Value::Str(id.to_string());
    let _ = s.edit("Read", |tx| {
        out = slot_from_clip(tx, &id);
        Ok(())
    });
    out
}
