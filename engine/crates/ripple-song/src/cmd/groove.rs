//! The groove pool's commands (Live's Groove Pool): the pool's settings, grooves added (from a
//! clip, from a file, as data), renamed and removed, a clip's groove (MIDI and warped audio)
//! and Commit. The arithmetic is `crate::groove`; this writes it into the song, one undo step a
//! command. Saved as:
//!
//! - `room.groove` `{ amount, grooves: { [id]: { timing, random, velocity, base?, quantize? } },
//!   custom?: [{ id, name, len, hits: [[beat, velocity]], base }] }` (amount and grooves as
//!   lite.js setGroovePool wrote them; `custom` new in M29, kept by every other edit);
//! - a MIDI clip's `groove` (room.midi[]), a MIDI slot's `groove` (as before), and an audio
//!   clip's `groove` (a memo item's own field, new in M29): a groove's id.
//!
//! Queries the page reads (stateless, `query`): the pool as a list, a clip's notes or warp
//! points with its groove applied (what the engine plays), a groove's file.

use crate::groove::{self as g, Groove, Params, Shape};
use crate::js::{clamp, max, to_number, truthy};
use crate::json::{Obj, Value};
use crate::lite;
use crate::model::{s, update_item, update_room};
use crate::obj;
use crate::song::{err, Error, Root, Seg, Tx};
use crate::tempo::TempoMap;

/// Runs a groove command, or None when `name` isn't one.
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Option<Value>, Error> {
    let id = c.get("id").cloned().unwrap_or_default();
    Ok(Some(match name {
        "setGroovePool" => set_pool(tx, c, now)?,
        "addGroove" => {
            let shape = g::shape_of(Some(&Value::Obj(c.clone())));
            let params = g::params_of(Some(&Value::Obj(c.clone())), default_params(c));
            add(tx, name_of(c.get("name")), shape, params, now)?
        }
        "importGroove" => {
            let text = c.get("text").and_then(Value::as_str).unwrap_or("");
            let (n, shape, params) = g::read_file(text).map_err(Error)?;
            let n = match c.get("name") {
                Some(Value::Str(x)) if !x.trim().is_empty() => name_of(c.get("name")),
                _ => n,
            };
            add(tx, n, shape, params, now)?
        }
        "extractGroove" => extract(tx, &id, c, now)?,
        "renameGroove" => rename(tx, c, now)?,
        "removeGroove" => remove(tx, c, now)?,
        "setClipGroove" => set_clip_groove(tx, &id, c.get("groove"), now)?,
        "commitGroove" => commit(tx, &id, c, now)?,
        _ => return Ok(None),
    }))
}

/// The undo step's name a groove command gets when it names none.
pub fn label_of(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "setGroovePool" => "Groove",
        "addGroove" | "importGroove" => "Add groove",
        "extractGroove" => "Extract groove",
        "renameGroove" => "Rename groove",
        "removeGroove" => "Remove groove",
        "setClipGroove" => "Groove",
        "commitGroove" => "Commit groove",
        _ => return None,
    })
}

fn default_params(c: &Obj) -> Params {
    Params {
        base: g::base_of(to_num(c.get("base"), 0.25)),
        quantize: 0.0,
        timing: 1.0,
        random: 0.0,
        velocity: 0.0,
    }
}

fn to_num(v: Option<&Value>, d: f64) -> f64 {
    match v {
        None | Some(Value::Null) => d,
        v => Some(to_number(v)).filter(|x| x.is_finite()).unwrap_or(d),
    }
}

fn name_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(n)) if !n.trim().is_empty() => crate::js::slice16(n.trim(), 60),
        _ => "Groove".into(),
    }
}

fn pool(tx: &Tx) -> Option<Value> {
    tx.room().get("groove").cloned()
}

/// The pool as the page shows it: `{ amount, grooves: [{ id, name, builtin, base, quantize,
/// timing, random, velocity, len, hits }] }`.
pub fn list(pool: Option<&Value>) -> Value {
    let (amount, all) = g::pool_of(pool);
    let grooves: Vec<Value> = all
        .iter()
        .map(|x| {
            let mut o = obj![
                ("id", x.id.as_str()),
                ("name", x.name.as_str()),
                ("builtin", x.builtin),
                ("base", x.params.base),
                ("quantize", x.params.quantize),
                ("timing", x.params.timing),
                ("random", x.params.random),
                ("velocity", x.params.velocity),
            ];
            for (k, v) in g::shape_value(&x.shape).iter() {
                o.insert(k.clone(), v.clone());
            }
            Value::Obj(o)
        })
        .collect();
    Value::Obj(obj![("amount", amount), ("grooves", grooves)])
}

/// A groove's settings as saved (lite.js grooveAmounts' three, then Base and Quantize where
/// they were ever set).
fn saved_params(p: &Params, base_set: bool, quantize_set: bool) -> Value {
    let mut o = obj![
        ("timing", p.timing),
        ("random", p.random),
        ("velocity", p.velocity)
    ];
    if base_set {
        o.insert("base", p.base);
    }
    if quantize_set {
        o.insert("quantize", p.quantize);
    }
    Value::Obj(o)
}

/// Writes the pool: `amount` and `grooves` first (as lite.js setGroovePool), then whatever
/// else it holds (custom grooves, fields a newer app wrote).
fn write_pool(tx: &mut Tx, amount: f64, grooves: Obj, rest: &Obj, now: f64) -> Result<(), Error> {
    let mut saved = obj![("amount", amount), ("grooves", grooves)];
    for (k, v) in rest.iter() {
        if k != "amount" && k != "grooves" {
            saved.insert(k.clone(), v.clone());
        }
    }
    update_room(tx, &obj![("groove", saved)], &[], now)?;
    Ok(())
}

fn pool_parts(tx: &Tx) -> (Obj, Obj) {
    let p = pool(tx);
    let rest = p
        .as_ref()
        .and_then(Value::as_obj)
        .cloned()
        .unwrap_or_default();
    let grooves = p
        .as_ref()
        .and_then(|x| x.get("grooves"))
        .and_then(Value::as_obj)
        .cloned()
        .unwrap_or_default();
    (rest, grooves)
}

/// lite.js setGroovePool `{ amount?, groove?, changes? }`: the Global Amount, and a groove's
/// Base, Quantize, Timing, Random and Velocity. Returns the pool (`list`).
fn set_pool(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let p = pool(tx);
    let (amount_now, all) = g::pool_of(p.as_ref());
    let amount = match c.get("amount") {
        None | Some(Value::Null) => amount_now,
        a => clamp(to_num(a, 1.0), 0.0, g::MAX_AMOUNT),
    };
    let (rest, mut grooves) = pool_parts(tx);
    if let Some(Value::Str(id)) = c.get("groove") {
        if let Some(x) = all.iter().find(|x| &x.id == id) {
            let was = grooves.get(id).cloned();
            let changes = c
                .get("changes")
                .and_then(Value::as_obj)
                .cloned()
                .unwrap_or_default();
            let mut merged = obj![
                ("timing", x.params.timing),
                ("random", x.params.random),
                ("velocity", x.params.velocity),
                ("base", x.params.base),
                ("quantize", x.params.quantize),
            ];
            for (k, v) in changes.iter() {
                if !v.is_null() {
                    merged.insert(k.clone(), v.clone());
                }
            }
            let next = g::params_of(Some(&Value::Obj(merged)), x.params);
            let had = |k: &str| {
                was.as_ref().and_then(|w| w.get(k)).is_some()
                    || changes.get(k).is_some_and(|v| !v.is_null())
            };
            grooves.insert(
                id.clone(),
                saved_params(&next, had("base"), had("quantize")),
            );
        }
    }
    write_pool(tx, amount, grooves, &rest, now)?;
    Ok(list(pool(tx).as_ref()))
}

/// A new groove in the pool; returns it (as `list` shows one) with its `id`.
fn add(tx: &mut Tx, name: String, shape: Shape, params: Params, now: f64) -> Result<Value, Error> {
    let id = tx.new_id(g::CUSTOM_PREFIX.trim_end_matches('-'), now);
    let (amount, _) = g::pool_of(pool(tx).as_ref());
    let (mut rest, mut grooves) = pool_parts(tx);
    let mut entry = obj![("id", id.as_str()), ("name", name.as_str())];
    for (k, v) in g::shape_value(&shape).iter() {
        entry.insert(k.clone(), v.clone());
    }
    entry.insert("base", params.base);
    let mut custom = rest
        .get("custom")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    custom.push(Value::Obj(entry));
    rest.insert("custom", custom);
    grooves.insert(id.clone(), saved_params(&params, true, true));
    write_pool(tx, amount, grooves, &rest, now)?;
    let all = list(pool(tx).as_ref());
    Ok(all
        .get("grooves")
        .and_then(Value::as_arr)
        .and_then(|a| {
            a.iter()
                .find(|x| x.get("id").and_then(Value::as_str) == Some(&id))
        })
        .cloned()
        .unwrap_or_default())
}

fn custom_pos(tx: &Tx, id: &str) -> Option<usize> {
    pool(tx)?
        .get("custom")?
        .as_arr()?
        .iter()
        .position(|x| x.get("id").and_then(Value::as_str) == Some(id))
}

fn rename(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let id = c.get("groove").and_then(Value::as_str).unwrap_or("");
    let Some(i) = custom_pos(tx, id) else {
        return err("only a groove added to the pool can be renamed");
    };
    let path = [
        Seg::Key("groove".into()),
        Seg::Key("custom".into()),
        Seg::Idx(i),
    ];
    tx.put(Root::Room, &path, "name", s(&name_of(c.get("name"))))?;
    tx.touch(now)?;
    Ok(Value::Null)
}

/// Takes a groove out of the pool; the clips and slots that used it play straight again.
fn remove(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let id = c
        .get("groove")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let Some(i) = custom_pos(tx, &id) else {
        return err("only a groove added to the pool can be removed");
    };
    let gp = [Seg::Key("groove".into())];
    tx.arr_del(Root::Room, &[gp[0].clone(), Seg::Key("custom".into())], i)?;
    tx.del(
        Root::Room,
        &[gp[0].clone(), Seg::Key("grooves".into())],
        &id,
    )?;
    let uses = |v: &Value| v.get("groove").and_then(Value::as_str) == Some(id.as_str());
    let clips: Vec<Value> = tx
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter(|x| uses(x))
                .filter_map(|x| x.get("id").cloned())
                .collect()
        })
        .unwrap_or_default();
    for cid in clips {
        lite::update_midi(tx, &cid, &obj![("groove", "")], now)?;
    }
    let items: Vec<Value> = tx
        .song()
        .items()
        .iter()
        .filter(|x| uses(x))
        .filter_map(|x| x.get("id").cloned())
        .collect();
    for iid in items {
        update_item(tx, &iid, &Obj::new(), &["groove".into()], now)?;
    }
    let slots: Vec<(String, String)> = tx
        .room()
        .get("session")
        .and_then(|x| x.get("slots"))
        .and_then(Value::as_obj)
        .map(|lanes| {
            lanes
                .iter()
                .flat_map(|(l, row)| {
                    row.as_obj()
                        .map(|r| {
                            r.iter()
                                .filter(|(_, x)| uses(x))
                                .map(|(sc, _)| (l.clone(), sc.clone()))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    for (l, sc) in slots {
        let path = [
            Seg::Key("session".into()),
            Seg::Key("slots".into()),
            Seg::Key(l),
            Seg::Key(sc),
        ];
        tx.del(Root::Room, &path, "groove")?;
    }
    tx.touch(now)?;
    Ok(Value::Null)
}

fn midi_clip(tx: &Tx, id: &Value) -> Option<Obj> {
    tx.room()
        .get("midi")?
        .as_arr()?
        .iter()
        .find(|c| c.get("id") == Some(id))
        .map(lite::norm_midi_keep)
}

fn is_memo(tx: &mut Tx, id: &Value) -> Option<usize> {
    let i = tx.find(id)?;
    (tx.item(i).get("kind").and_then(Value::as_str) == Some("memo")).then_some(i)
}

/// A clip's groove: a groove of the pool's id, or '' / null for none. MIDI clips and audio
/// clips (which follow it when warped, as in Live).
fn set_clip_groove(
    tx: &mut Tx,
    id: &Value,
    groove: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let none = matches!(groove, None | Some(Value::Null)) || groove == Some(&s(""));
    if !none {
        let gid = groove.and_then(Value::as_str).unwrap_or("");
        if g::find(pool(tx).as_ref(), gid).is_none() {
            return err("no such groove in the pool");
        }
    }
    let v = if none {
        s("")
    } else {
        groove.cloned().unwrap_or_default()
    };
    if midi_clip(tx, id).is_some() {
        return lite::update_midi(tx, id, &obj![("groove", v)], now);
    }
    if is_memo(tx, id).is_some() {
        return if none {
            update_item(tx, id, &Obj::new(), &["groove".into()], now)
        } else {
            update_item(tx, id, &obj![("groove", v)], &[], now)
        };
    }
    err("no such clip")
}

/// An audio clip's recording as grooves see it: its warp's tempo and markers, where it plays
/// in the recording (seconds), and the song beat of the recording's beat 0.
struct Audio {
    bpm: f64,
    markers: Vec<(f64, f64)>,
    start: f64,
    end: f64,
    beat0: f64,
}

fn audio(tx: &mut Tx, i: usize) -> Audio {
    let item = tx.item(i).clone();
    let w = lite::warp_of(Some(&item));
    let markers: Vec<(f64, f64)> = w
        .get("markers")
        .and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .map(|m| (to_num(m.get("s"), 0.0), to_num(m.get("b"), 0.0)))
                .collect()
        })
        .unwrap_or_default();
    let bpm = to_num(w.get("bpm"), 120.0);
    let takes = item.get("takes").and_then(Value::as_arr);
    let take = takes.and_then(|t| {
        t.iter()
            .find(|x| x.get("id").is_some() && x.get("id") == item.get("active"))
            .or(t.last())
    });
    let raw = clamp(
        to_num(
            take.and_then(|t| t.get("seconds")),
            to_num(item.get("seconds"), 0.0),
        ),
        0.0,
        86_400.0,
    );
    let trim = item.get("trim");
    let start = clamp(to_num(trim.and_then(|t| t.get("start")), 0.0), 0.0, raw);
    let end = clamp(to_num(trim.and_then(|t| t.get("end")), raw), start, raw);
    let at = max(0.0, to_num(item.get("at"), 0.0));
    let beat0 = TempoMap::of_room(tx.room()).beat_at(at) - g::warp_beat(bpm, &markers, start);
    Audio {
        bpm,
        markers,
        start,
        end,
        beat0,
    }
}

/// Seconds of the recording (`hits`), finite, in order.
fn seconds(c: &Obj, k: &str) -> Vec<f64> {
    let mut v: Vec<f64> = c
        .get(k)
        .and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .map(|x| to_num(Some(x), f64::NAN))
                .filter(|x| x.is_finite())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v
}

/// Extract Groove: the timing and loudness of what a clip plays, as a new groove in the pool
/// named after the clip. A MIDI clip: its notes' starts and velocities. An audio clip: its
/// transients (`hits`, seconds of its recording, which the page finds) and their levels
/// (`levels` 0..1, optional), through its warp markers. Only what the clip plays counts.
fn extract(tx: &mut Tx, id: &Value, c: &Obj, now: f64) -> Result<Value, Error> {
    if let Some(clip) = midi_clip(tx, id) {
        let map = TempoMap::of_room(tx.room());
        let at = to_num(clip.get("at"), 0.0);
        let len = to_num(clip.get("len"), 2.0);
        let beats = map.beat_at(at + len) - map.beat_at(at);
        let off = to_num(clip.get("offset"), 0.0);
        let onsets: Vec<(f64, f64)> = clip
            .get("notes")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .map(|n| (to_num(n.get("t"), 0.0) - off, to_num(n.get("v"), 100.0)))
                    .filter(|h| h.0 >= -1e-9 && h.0 < beats - 1e-9)
                    .collect()
            })
            .unwrap_or_default();
        if onsets.is_empty() {
            return err("this clip plays no notes to take a groove from");
        }
        let name = name_of(clip.get("name"));
        return add(
            tx,
            name,
            g::extract(&onsets, beats),
            default_params(&Obj::new()),
            now,
        );
    }
    let Some(i) = is_memo(tx, id) else {
        return err("no such clip");
    };
    let a = audio(tx, i);
    let hits = seconds(c, "hits");
    let levels: Vec<f64> = c
        .get("levels")
        .and_then(Value::as_arr)
        .map(|l| l.iter().map(|x| to_num(Some(x), 0.8)).collect())
        .unwrap_or_default();
    let rb0 = g::warp_beat(a.bpm, &a.markers, a.start);
    let beats = g::warp_beat(a.bpm, &a.markers, a.end) - rb0;
    let raw_hits: Vec<f64> = c
        .get("hits")
        .and_then(Value::as_arr)
        .map(|h| h.iter().map(|x| to_num(Some(x), f64::NAN)).collect())
        .unwrap_or_default();
    let onsets: Vec<(f64, f64)> = hits
        .iter()
        .filter(|&&h| h >= a.start && h < a.end)
        .map(|&h| {
            let lv = raw_hits
                .iter()
                .position(|&x| x == h)
                .and_then(|j| levels.get(j))
                .copied()
                .unwrap_or(0.8);
            (
                g::warp_beat(a.bpm, &a.markers, h) - rb0,
                clamp((clamp(lv, 0.0, 1.0) * 127.0).round(), 1.0, 127.0),
            )
        })
        .collect();
    if onsets.is_empty() {
        return err("this clip has no transients to take a groove from");
    }
    let name = name_of(Some(&s(&lite_name(tx.item(i)))));
    add(
        tx,
        name,
        g::extract(&onsets, beats),
        default_params(&Obj::new()),
        now,
    )
}

fn lite_name(item: &Value) -> String {
    match item.get("text") {
        Some(Value::Str(t)) if !t.trim().is_empty() => t.clone(),
        _ => "Recording".into(),
    }
}

/// Commit: the groove written into the clip, and taken off it (Live's Commit). A MIDI clip's
/// notes move; an audio clip gets warp markers at its transients (`hits`, seconds of its
/// recording), where the groove plays them, and at its start and end, which stay.
fn commit(tx: &mut Tx, id: &Value, c: &Obj, now: f64) -> Result<Value, Error> {
    let p = pool(tx);
    if let Some(clip) = midi_clip(tx, id) {
        let Some(gid) = clip.get("groove").and_then(Value::as_str) else {
            return Ok(Value::Obj(clip));
        };
        let Some((amount, gr)) = g::find(p.as_ref(), gid) else {
            return lite::update_midi(tx, id, &obj![("groove", "")], now);
        };
        let map = TempoMap::of_room(tx.room());
        let b0 = map.beat_at(to_num(clip.get("at"), 0.0)) - to_num(clip.get("offset"), 0.0);
        let notes = clip
            .get("notes")
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default();
        let notes = g::apply_notes(&notes, &gr, amount, b0);
        return lite::update_midi(tx, id, &obj![("notes", notes), ("groove", "")], now);
    }
    let Some(i) = is_memo(tx, id) else {
        return err("no such clip");
    };
    let Some(gid) = tx
        .item(i)
        .get("groove")
        .and_then(Value::as_str)
        .map(String::from)
    else {
        return Ok(tx.item(i).clone());
    };
    let found = g::find(p.as_ref(), &gid);
    let a = audio(tx, i);
    if let (Some((amount, gr)), true) = (found, truthy(lite::warp_of(Some(tx.item(i))).get("on"))) {
        let markers = commit_markers(&a, &seconds(c, "hits"), &gr, amount);
        lite::set_warp(tx, id, &obj![("markers", markers)], now)?;
    }
    update_item(tx, id, &Obj::new(), &["groove".into()], now)
}

fn commit_markers(a: &Audio, hits: &[f64], gr: &Groove, amount: f64) -> Vec<Value> {
    let mut secs: Vec<f64> = vec![a.start];
    secs.extend(
        a.markers
            .iter()
            .map(|m| m.0)
            .filter(|&x| x > a.start && x < a.end),
    );
    secs.extend(hits.iter().copied().filter(|&x| x > a.start && x < a.end));
    if a.end > a.start {
        secs.push(a.end);
    }
    secs.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    secs.dedup_by(|x, y| (*x - *y).abs() < 1e-4);
    let ap = g::Applier::new(gr, amount);
    let last = secs.len() - 1;
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (k, &sec) in secs.iter().enumerate() {
        let rb = g::warp_beat(a.bpm, &a.markers, sec);
        let b = if k == 0 || k == last {
            rb
        } else {
            rb + ap.shift(a.beat0 + rb, rb, 0.0, k)
        };
        if out.last().is_some_and(|p| b <= p.1 + 1e-5) {
            continue;
        }
        out.push((sec, b));
    }
    out.into_iter()
        .map(|(sec, b)| Value::Obj(obj![("s", sec), ("b", b)]))
        .collect()
}

fn pairs(v: Option<&Value>) -> Vec<(f64, f64)> {
    v.and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let p = p.as_arr()?;
                    Some((to_num(p.first(), f64::NAN), to_num(p.get(1), f64::NAN)))
                })
                .filter(|p| p.0.is_finite() && p.1.is_finite())
                .collect()
        })
        .unwrap_or_default()
}

/// The page's questions (no song needed): `{ q: "list", pool }` the pool (`list`);
/// `{ q: "notes", notes, groove, pool, b0 }` a clip's notes as they play under its groove;
/// `{ q: "points", points, hits, beat0, groove, pool }` a warped clip's (beat, frame) points
/// with its groove (engine.js addClip's warp points); `{ q: "file", groove, pool }` a groove's
/// file text; `{ q: "bases" }` the Base choices.
pub fn query(q: &Value) -> Result<Value, Error> {
    let p = q.get("pool");
    let gid = q.get("groove").and_then(Value::as_str).unwrap_or("");
    let found = || g::find(p, gid);
    Ok(match q.get("q").and_then(Value::as_str).unwrap_or("") {
        "list" => list(p),
        "bases" => Value::Arr(
            g::BASES
                .iter()
                .map(|(b, n)| Value::Arr(vec![(*b).into(), (*n).into()]))
                .collect(),
        ),
        "notes" => {
            let notes = q
                .get("notes")
                .and_then(Value::as_arr)
                .cloned()
                .unwrap_or_default();
            match found() {
                Some((amount, gr)) => Value::Arr(g::apply_notes(
                    &notes,
                    &gr,
                    amount,
                    to_num(q.get("b0"), 0.0),
                )),
                None => Value::Arr(notes),
            }
        }
        "points" => {
            let pts = pairs(q.get("points"));
            let hits: Vec<f64> = q
                .get("hits")
                .and_then(Value::as_arr)
                .map(|a| {
                    a.iter()
                        .map(|x| to_num(Some(x), f64::NAN))
                        .filter(|x| x.is_finite())
                        .collect()
                })
                .unwrap_or_default();
            let out = match found() {
                Some((amount, gr)) => {
                    g::groove_points(&pts, &hits, to_num(q.get("beat0"), 0.0), &gr, amount)
                }
                None => pts,
            };
            Value::Arr(
                out.into_iter()
                    .map(|(b, f)| Value::Arr(vec![b.into(), f.into()]))
                    .collect(),
            )
        }
        "file" => match found() {
            Some((_, gr)) => Value::from(g::write_file(&gr)),
            None => return err("no such groove in the pool"),
        },
        other => return err(format!("unknown groove query {other:?}")),
    })
}
