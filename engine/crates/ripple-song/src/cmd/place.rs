//! Placing what the page made elsewhere (M30 songimport): the stems of Separate to Stems
//! (app/web/lite/stemrange.js), the clips of a bounce (bounce.js), a MIDI file's parts with its
//! tempo map (midifile.js, smf.js partClip), the notes of Convert to MIDI (convert.js
//! noteInClip), and the warp-marker drag's preview (app.js startWarp), as commands and queries.
//! The page renders, separates, transcribes and parses; these decide where everything lands.
//! Every lane, group and routing question goes through crate::lite (`Lanes`) and the track
//! commands (crate::tracks). The JS each stands for is the oracle of the differential test
//! (core/tests/song-place.test.js).

// NaN-safe comparisons as the JS writes them (`!(a > b)`), and the commands' many inputs.
#![allow(
    clippy::neg_cmp_op_on_partial_ord,
    clippy::too_many_arguments,
    clippy::type_complexity
)]

use crate::cmd::clips::{
    bpm_at, clip_of, midi_clips_of, set_clip_envelope, set_crossfade, split_clip, take_groups,
    Clip, Warp,
};
use crate::cmd::time::value_at;
use crate::js::{clamp, finite, is_space, max, min, round, slice16, to_number, truthy};
use crate::json::{Obj, Value};
use crate::lite::{
    add_midi_clip, clip_envelopes_of, fade_clip, move_clip, set_warp, trim_clip, update_midi,
    warp_of, Lanes, MAX_TRACKS,
};
use crate::model::{make_item, remove_item, s, update_item};
use crate::obj;
use crate::song::{err, Error, List, Root, Seg, Tx};
use crate::tempo::TempoMap;
use crate::tracks::{insert_tracks, mixer_field, set_track};

/// Frames a second (stemrange.js RATE).
pub const RATE: f64 = 48000.0;
/// Seconds: less than this isn't worth separating (stemrange.js MIN_PART).
pub const MIN_PART: f64 = 0.05;
/// A bounce's recording plays warped this way (lite.js FROZEN_WARP_MODE).
pub const FROZEN_WARP_MODE: &str = "complex";

/// The commands of this family.
pub const NAMES: &[&str] = &[
    "separateStems",
    "bounceToNewTrack",
    "placeBounce",
    "layoutBounce",
    "addBounceTake",
    "importMidi",
    "convertToMidi",
];

/// The undo step's name for a command of this family (None: not one of them).
pub fn label(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "separateStems" => "Separate to stems",
        "bounceToNewTrack" => "Bounce to new track",
        "placeBounce" | "addBounceTake" => "Paste bounced audio",
        "layoutBounce" => "Bounce track in place",
        "importMidi" => "Import MIDI file",
        "convertToMidi" => "Convert to MIDI",
        _ => return None,
    })
}

/// Runs a command of this family; None when `name` isn't one.
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Option<Result<Value, Error>> {
    Some(match name {
        "separateStems" => separate_stems(tx, c, now),
        "bounceToNewTrack" => bounce_to_new_track(tx, c, now),
        "placeBounce" => place_bounce(tx, c, now),
        "layoutBounce" => layout_bounce(tx, c, now),
        "addBounceTake" => add_bounce_take(tx, c, now),
        "importMidi" => import_midi(tx, c, now),
        "convertToMidi" => convert_to_midi(tx, c, now),
        _ => return None,
    })
}

fn num(v: Option<&Value>, d: f64) -> f64 {
    finite(v, d)
}
fn arr(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_arr).map_or(&[], |a| a.as_slice())
}
fn r5(x: f64) -> f64 {
    round(x * 1e5) / 1e5
}
fn round6(x: f64) -> f64 {
    round(x * 1e6) / 1e6
}
fn cmp(a: f64, b: f64) -> std::cmp::Ordering {
    (a - b)
        .partial_cmp(&0.0)
        .unwrap_or(std::cmp::Ordering::Equal)
}
fn pair(a: f64, b: f64) -> Value {
    Value::Arr(vec![Value::Num(a), Value::Num(b)])
}
/// `String(x).trim()`.
fn js_trim(x: &str) -> &str {
    x.trim_matches(is_space)
}
/// What a lane-moving command returns (crate::tracks): its answer and the renumberings.
fn answer(v: Value, relanes: Vec<Value>) -> Value {
    Value::Obj(obj![("value", v), ("relanes", relanes)])
}
/// A track command's answer taken apart: (value, renumberings).
fn unwrap(r: Value, relanes: &mut Vec<Value>) -> Value {
    match r {
        Value::Obj(mut o) if o.has("relanes") => {
            if let Some((_, Value::Arr(l))) = o.remove("relanes") {
                relanes.extend(l);
            }
            o.remove("value").map(|x| x.1).unwrap_or_default()
        }
        v => v,
    }
}
fn insert_below(
    tx: &mut Tx,
    lane: usize,
    count: usize,
    relanes: &mut Vec<Value>,
    now: f64,
) -> Result<Option<usize>, Error> {
    let r = insert_tracks(
        tx,
        &obj![("lane", lane as f64), ("count", count as f64)],
        now,
    )?;
    Ok(match unwrap(r, relanes) {
        Value::Num(l) => Some(l as usize),
        _ => None,
    })
}
/// The item `id`'s clip (lite.js clipOf) as it is now.
fn clip_now(tx: &mut Tx, id: &Value) -> Option<Clip> {
    let i = tx.find(id)?;
    clip_of(tx.item(i), tx.room())
}
/// lite.js clipOf's name.
fn clip_name(item: &Value) -> String {
    let take = crate::cmd::clips::active_take(item);
    let t = item.get("text").filter(|t| truthy(Some(t)));
    let n = t
        .or_else(|| take.and_then(|t| t.get("name")).filter(|t| truthy(Some(t))))
        .map(|v| crate::js::to_string(Some(v)))
        .unwrap_or_else(|| "Recording".into());
    slice16(&n, 80)
}

// ---- Separate to Stems (stemrange.js) ----

/// stemrange.js stemPart: the part of clip `c` to separate (its audible part, within `range`
/// when given): (at, end) on the time scale and (from, to) in frames of the recording.
pub fn stem_part(c: &Clip, range: Option<(f64, f64)>) -> Option<(f64, f64, f64, f64)> {
    let (mut at, mut end) = (c.at, c.at + c.len);
    if let Some((a, b)) = range {
        at = max(at, a);
        end = min(end, b);
    }
    if !(end - at >= MIN_PART) {
        return None;
    }
    let from = (source_at(c, at) * RATE).floor();
    let to = (source_at(c, end) * RATE).ceil();
    if !(to > from) {
        return None;
    }
    Some((at, end, from, to))
}

/// stemrange.js sourceAt: the recording's second the clip plays at time `t`.
pub fn source_at(c: &Clip, t: f64) -> f64 {
    min(c.raw, max(0.0, c.source(c.offset + (t - c.at))))
}

/// stemrange.js cropPoints: envelope points for [a, b) as a recording of its own.
pub fn crop_points(pts: &[Value], a: f64, b: f64) -> Vec<Value> {
    if pts.is_empty() {
        return Vec::new();
    }
    let p = |i: usize, k: usize| to_number(pts[i].as_arr().and_then(|x| x.get(k)));
    let curve = |i: usize| pts[i].as_arr().and_then(|x| x.get(2)).cloned();
    let seg = |t: f64| -> isize {
        let mut i: isize = -1;
        while ((i + 1) as usize) < pts.len() && p((i + 1) as usize, 0) <= t {
            i += 1;
        }
        i
    };
    let point = |t: f64, v: Value, c: f64| {
        let mut out = vec![Value::Num(t - a), v];
        // `if (c && Math.abs(c) >= 0.001)`
        if c != 0.0 && !c.is_nan() && c.abs() >= 0.001 {
            out.push(Value::Num(round(c * 1000.0) / 1000.0));
        }
        Value::Arr(out)
    };
    let bend = |i: usize, x: f64, y: f64| -> f64 {
        if i + 1 >= pts.len() || !truthy(curve(i).as_ref()) {
            return 0.0;
        }
        to_number(curve(i).as_ref()) * ((y - x) / (p(i + 1, 0) - p(i, 0)))
    };
    let next_t = |i: usize| if i < pts.len() { p(i, 0) } else { b };
    let ia = seg(a);
    let inside: Vec<usize> = (0..pts.len())
        .filter(|&i| p(i, 0) > a && p(i, 0) < b)
        .collect();
    let first_end = inside.first().map_or(b, |&i| p(i, 0));
    let mut out = Vec::new();
    let c0 = if ia >= 0 {
        let ia = ia as usize;
        bend(ia, a, min(first_end, next_t(ia + 1)))
    } else {
        0.0
    };
    out.push(point(a, Value::Num(value_at(pts, a)), c0));
    for &i in &inside {
        let next = min(b, next_t(i + 1));
        let v = pts[i]
            .as_arr()
            .and_then(|x| x.get(1))
            .cloned()
            .unwrap_or_default();
        out.push(point(p(i, 0), v, bend(i, p(i, 0), next)));
    }
    out.push(point(b, Value::Num(value_at(pts, b)), 0.0));
    out
}

/// stemrange.js shiftMarkers: warp markers for the recording's [s0, s0 + len) as its own.
fn shift_markers(w: &Warp, s0: f64, len: f64) -> Vec<Value> {
    let b0 = w.beat(s0);
    let mut out = vec![Value::Obj(obj![("s", 0.0), ("b", 0.0)])];
    for m in &w.markers {
        if m.0 > s0 + 1e-6 && m.0 < s0 + len - 1e-6 {
            out.push(Value::Obj(obj![("s", m.0 - s0), ("b", m.1 - b0)]));
        }
    }
    out.push(Value::Obj(obj![("s", len), ("b", w.beat(s0 + len) - b0)]));
    out
}

/// lite.js stemItem: a copy of recording `src` playing other audio, on `lane`, named `text`.
fn stem_item(
    tx: &mut Tx,
    src: &Value,
    lane: f64,
    media: &Value,
    mime: &Value,
    seconds: f64,
    text: &str,
    now: f64,
) -> Result<Value, Error> {
    let Value::Obj(mut copy) = src.clone() else {
        return Ok(Value::Null);
    };
    copy.insert("id", tx.new_id("i", now));
    copy.insert("created", now);
    copy.insert("updated", now);
    copy.remove("takeGroup");
    let tid = tx.new_id("t", now);
    let take = obj![
        ("id", tid.as_str()),
        ("media", media.clone()),
        ("mime", mime.clone()),
        ("seconds", max(0.0, seconds)),
        ("name", "Take 1"),
        ("created", now),
    ];
    copy.insert("takes", vec![Value::Obj(take)]);
    copy.insert("active", tid.as_str());
    copy.insert("media", media.clone());
    copy.insert("mime", mime.clone());
    copy.insert("seconds", max(0.0, seconds));
    if !text.is_empty() {
        copy.insert("text", slice16(text, 80));
    }
    let l = if lane.is_finite() {
        lane
    } else {
        num(src.get("lane"), f64::NAN)
    };
    copy.insert("lane", clamp(round(l), 0.0, MAX_TRACKS - 1.0));
    let v = Value::Obj(copy);
    tx.push(List::Items, v.clone())?;
    Ok(v)
}

/// stemrange.js stemFields then placeStem: stem `id` (a copy of `item`, clip `c`) moved onto
/// the part's recording (`part` from [`stem_part`]).
fn place_stem(
    tx: &mut Tx,
    id: &Value,
    item: &Value,
    c: &Clip,
    part: (f64, f64, f64, f64),
    now: f64,
) -> Result<(), Error> {
    let (at, end, from, to) = part;
    let s0 = from / RATE;
    let len = (to - from) / RATE;
    let cut_start = at > c.at + 1e-9;
    let cut_end = end < c.at + c.len - 1e-9;
    let clamp_len = |x: f64| min(len, max(0.0, x));
    let fade = item.get("fade");
    // fields, in placeStem's order
    if cut_start {
        move_clip(tx, id, Some(&Value::Num(at)), None, now)?;
    } else if let Some(a) = item.get("at").filter(|a| !a.is_null()) {
        move_clip(tx, id, Some(a), None, now)?;
    }
    let ts = clamp_len(source_at(c, at) - s0);
    let te = clamp_len(source_at(c, end) - s0);
    trim_clip(tx, id, Some(&Value::Num(ts)), Some(&Value::Num(te)), now)?;
    if cut_start || cut_end || truthy(fade) {
        let side = |k: &str| {
            let v = fade.and_then(|f| f.get(k));
            if truthy(v) {
                v.cloned().unwrap_or_default()
            } else {
                Value::Num(0.0)
            }
        };
        let fi = if cut_start {
            Value::Num(0.0)
        } else {
            side("in")
        };
        let fo = if cut_end {
            Value::Num(0.0)
        } else {
            side("out")
        };
        fade_clip(tx, id, Some(&fi), Some(&fo), now)?;
    }
    if cut_start && item.get("xfade").is_some_and(|x| !x.is_null()) {
        set_crossfade(tx, id, 0.0, now)?;
    }
    let w = Warp::of(&warp_of(Some(item)));
    if !w.markers.is_empty() {
        set_warp(tx, id, &obj![("markers", shift_markers(&w, s0, len))], now)?;
    }
    if item
        .get("envelopes")
        .and_then(Value::as_obj)
        .is_some_and(|e| !e.is_empty())
    {
        let mut env = Obj::new();
        for (key, pts) in clip_envelopes_of(item.get("envelopes")).iter() {
            let p = crop_points(arr(Some(pts)), s0, s0 + len);
            if !p.is_empty() {
                env.insert(key.clone(), p);
            }
        }
        let had: Vec<String> = match tx.find(id) {
            Some(i) => tx
                .item(i)
                .get("envelopes")
                .and_then(Value::as_obj)
                .map(|o| o.keys().cloned().collect())
                .unwrap_or_default(),
            None => Vec::new(),
        };
        for key in had {
            if !env.has(&key) {
                set_clip_envelope(tx, id, &key, None, now)?;
            }
        }
        for (key, pts) in env.iter() {
            set_clip_envelope(tx, id, key, Some(pts), now)?;
        }
    }
    Ok(())
}

/// stemrange.js silencePart: the part split off the clip and silenced by a flat gain envelope.
fn silence_part(tx: &mut Tx, c: &Clip, part: (f64, f64, f64, f64), now: f64) -> Result<(), Error> {
    let (at, end, from, to) = part;
    if end < c.at + c.len - 0.001 {
        split_clip(tx, &c.id, end, now)?;
    }
    let mid = if at > c.at + 0.001 {
        split_clip(tx, &c.id, at, now)?
    } else {
        match tx.find(&c.id) {
            Some(i) => tx.item(i).clone(),
            None => Value::Null,
        }
    };
    let Some(mid_id) = mid.get("id").cloned() else {
        return Ok(());
    };
    let pts = Value::Arr(vec![pair(from / RATE, 0.0), pair(to / RATE, 0.0)]);
    set_clip_envelope(tx, &mid_id, "gain", Some(&pts), now)?;
    Ok(())
}

/// `separateStems {rows, range?, parts: [{id, stems: [{media, mime?, seconds}]}]}` (convert.js
/// separateClips' one change): for each clip's track, from the bottom one up, `rows.length`
/// new tracks below it named "<track> <row>", a stem's clip on each playing the part the
/// original plays (its place, trim, fades, warp and envelopes moved onto the part's recording);
/// then the original track muted, or with a time selection only its part split off and
/// silenced. `rows`: the stems' labels, in track order; each part's `stems` one per row.
/// Returns `{ value: [the stems' ids], relanes }`.
pub fn separate_stems(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let rows: Vec<String> = arr(c.get("rows"))
        .iter()
        .map(|r| crate::js::to_string(Some(r)))
        .collect();
    if rows.is_empty() {
        return err("separateStems: no rows");
    }
    let range = c
        .get("range")
        .filter(|r| truthy(Some(r)))
        .map(|r| (to_number(r.get("start")), to_number(r.get("end"))));
    let mut parts: Vec<(Clip, (f64, f64, f64, f64), Vec<Value>)> = Vec::new();
    for p in arr(c.get("parts")) {
        let id = p.get("id").cloned().unwrap_or_default();
        let Some(clip) = clip_now(tx, &id) else {
            continue;
        };
        let Some(part) = stem_part(&clip, range) else {
            continue;
        };
        parts.push((clip, part, arr(p.get("stems")).to_vec()));
    }
    let mut lanes: Vec<f64> = Vec::new();
    for (clip, _, _) in &parts {
        if !lanes.contains(&clip.lane) {
            lanes.push(clip.lane);
        }
    }
    lanes.sort_by(|a, b| cmp(*b, *a));
    let mut relanes = Vec::new();
    let mut ids = Vec::new();
    for lane in lanes {
        let Some(at) = insert_below(tx, lane as usize, rows.len(), &mut relanes, now)? else {
            continue;
        };
        let name = crate::js::to_string(Some(&mixer_field(tx, lane as usize, "name")));
        for (k, l) in rows.iter().enumerate() {
            set_track(
                tx,
                at + k,
                &obj![("name", slice16(&format!("{name} {l}"), 40))],
                now,
            )?;
        }
        let here: Vec<&(Clip, (f64, f64, f64, f64), Vec<Value>)> =
            parts.iter().filter(|x| x.0.lane == lane).collect();
        for (clip, part, stems) in &here {
            let Some(i) = tx.find(&clip.id) else { continue };
            let item = tx.item(i).clone();
            if item.get("kind") != Some(&s("memo")) {
                continue;
            }
            let cname = clip_name(&item);
            for (k, l) in rows.iter().enumerate() {
                let Some(st) = stems.get(k) else { continue };
                let mime = st
                    .get("mime")
                    .filter(|m| truthy(Some(m)))
                    .cloned()
                    .unwrap_or(s("audio/wav"));
                let stem = stem_item(
                    tx,
                    &item,
                    (at + k) as f64,
                    &st.get("media").cloned().unwrap_or_default(),
                    &mime,
                    num(st.get("seconds"), 0.0),
                    &format!("{cname} ({l})"),
                    now,
                )?;
                let Some(sid) = stem.get("id").cloned() else {
                    continue;
                };
                place_stem(tx, &sid, &item, clip, *part, now)?;
                ids.push(sid);
            }
        }
        if range.is_none() {
            set_track(tx, lane as usize, &obj![("mute", true)], now)?;
        } else {
            for (clip, part, _) in &here {
                silence_part(tx, clip, *part, now)?;
            }
        }
    }
    Ok(answer(Value::Arr(ids), relanes))
}

// ---- Bounces (bounce.js) ----

/// bounce.js bounceName: Live's "<name> (Bounce)"; an unnamed one "(Bounce)".
pub fn bounce_name(name: Option<&Value>) -> String {
    let n = match name {
        Some(v) if truthy(Some(v)) => crate::js::to_string(Some(v)),
        _ => String::new(),
    };
    let t = js_trim(&n);
    if t.is_empty() {
        "(Bounce)".into()
    } else {
        format!("{} (Bounce)", slice16(t, 60))
    }
}

/// lite.js frozenWarp's markers' seconds (as warpOf keeps them): where the beats of a render of
/// `seconds` from the song's start fall. None under one tempo.
fn frozen_marks(tm: &TempoMap, seconds: f64) -> Vec<f64> {
    let b0 = tm.beat_at(0.0);
    let end = tm.beat_at(max(0.0, seconds));
    let mut bs: Vec<f64> = vec![b0];
    let add = |b: f64, bs: &mut Vec<f64>| {
        if !bs.contains(&b) {
            bs.push(b);
        }
    };
    add(end, &mut bs);
    for (i, g) in tm.segs.iter().enumerate() {
        let next = tm.segs.get(i + 1).map_or(f64::INFINITY, |n| n.b);
        if g.b > b0 && g.b < end {
            add(g.b, &mut bs);
        }
        if g.k != 0.0 {
            let mut b = max(g.b, (b0 * 8.0).ceil() / 8.0);
            while b < min(next, end) {
                if b > b0 {
                    add(b, &mut bs);
                }
                b += 1.0 / 8.0;
            }
        }
    }
    bs.sort_by(|a, b| cmp(*a, *b));
    let markers: Vec<Value> = bs
        .iter()
        .map(|b| Value::Obj(obj![("s", max(0.0, tm.time_at(*b))), ("b", b - b0)]))
        .collect();
    let w = warp_of(Some(&Value::Obj(obj![(
        "warp",
        obj![
            ("on", true),
            ("bpm", bpm_at(tm, max(0.0, seconds))),
            ("markers", markers)
        ]
    )])));
    Warp::of(&w).markers.iter().map(|m| m.0).collect()
}

/// bounce.js spanWarp: the warp a bounce's recording keeps (played `seconds` from `start`):
/// (bpm, markers) or just the bpm under one tempo.
pub fn span_warp(room: &Obj, start: f64, seconds: f64) -> (f64, Option<Vec<Value>>) {
    let tm = TempoMap::of_room(room);
    if tm.segs.len() == 1 {
        return (tm.segs[0].bpm, None);
    }
    let end = start + max(0.0, seconds);
    let mut times: Vec<f64> = Vec::new();
    for t in [start, end].into_iter().chain(
        frozen_marks(&tm, end)
            .into_iter()
            .filter(|s| *s > start && *s < end),
    ) {
        if !times.contains(&t) {
            times.push(t);
        }
    }
    let b0 = tm.beat_at(start);
    times.sort_by(|a, b| cmp(*a, *b));
    let markers = times
        .iter()
        .map(|s| Value::Obj(obj![("s", s - start), ("b", tm.beat_at(*s) - b0)]))
        .collect();
    (bpm_at(&tm, end), Some(markers))
}

/// bounce.js placeSegments: a clip on `lane` of recording `media` (rendered from `start`) for
/// each segment ({at, end, name}, shifted by `shift`), warped as `warp`. Returns the items.
fn place_segments(
    tx: &mut Tx,
    lane: f64,
    media: &Value,
    mime: &Value,
    seconds: f64,
    start: f64,
    segments: &[Value],
    warp: &(f64, Option<Vec<Value>>),
    shift: f64,
    now: f64,
) -> Result<Vec<Value>, Error> {
    let mut out = Vec::new();
    for sg in segments {
        let at = to_number(sg.get("at"));
        let end = to_number(sg.get("end"));
        let mime = if truthy(Some(mime)) {
            mime.clone()
        } else {
            s("audio/wav")
        };
        let fields = obj![
            ("kind", "memo"),
            ("media", media.clone()),
            ("mime", mime),
            ("seconds", seconds),
            ("takeName", "Take 1"),
            ("text", bounce_name(sg.get("name"))),
            ("at", at + shift),
            ("lane", lane),
        ];
        let item = make_item(tx, &fields, now)?;
        let id = item.get("id").cloned().unwrap_or_default();
        let trim = obj![
            ("start", max(0.0, at - start)),
            ("end", min(seconds, end - start))
        ];
        update_item(tx, &id, &obj![("trim", trim)], &[], now)?;
        let mut w = obj![("on", true), ("mode", FROZEN_WARP_MODE), ("bpm", warp.0)];
        if let Some(m) = &warp.1 {
            w.insert("markers", m.clone());
        }
        set_warp(tx, &id, &w, now)?;
        let i = tx.find(&id).expect("the item just made");
        out.push(tx.item(i).clone());
    }
    Ok(out)
}

/// `bounceToNewTrack {sources: [{lane, media, mime?, seconds, start, segments: [{at, end,
/// name}]}]}` (bounce.js bounceToNewTrack's change): from the last track up, a new track below
/// each source (below a group's tracks) with the source's name "(Bounce)", colour, fader, pan,
/// sends, routing and their automation, holding the bounce's clips warped to the tempo map; the
/// source switched off. Returns `{ value: [the new lanes, ascending], relanes }`.
pub fn bounce_to_new_track(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let mut list: Vec<&Value> = arr(c.get("sources")).iter().collect();
    list.sort_by(|a, b| cmp(to_number(b.get("lane")), to_number(a.get("lane"))));
    let mut relanes = Vec::new();
    let mut lanes: Vec<f64> = Vec::new();
    for d in list {
        let src = num(d.get("lane"), -1.0);
        if !(src >= 0.0)
            || src.fract() != 0.0
            || src as usize >= crate::lite::track_count(tx.song())
        {
            continue;
        }
        let src = src as usize;
        let members = Lanes::of_song(tx.song()).group_members(src);
        let last = members.iter().copied().max().unwrap_or(src);
        let Some(at) = insert_below(tx, last, 1, &mut relanes, now)? else {
            continue;
        };
        let f = |k: &str, tx: &Tx| mixer_field(tx, src, k);
        let mut mix = obj![
            ("name", bounce_name(Some(&f("name", tx)))),
            ("color", f("color", tx)),
            ("gain", f("gain", tx)),
            ("pan", f("pan", tx)),
            ("sends", f("sends", tx)),
            ("sendsPre", f("sendsPre", tx)),
            ("input", f("input", tx)),
        ];
        let ext = f("extOut", tx);
        if truthy(Some(&ext)) {
            mix.insert("extOut", ext);
        }
        mix.insert("output", f("output", tx));
        let auto = {
            let here = Value::Num(src as f64);
            let saved = tx
                .room()
                .get("tracks")
                .and_then(Value::as_arr)
                .and_then(|l| l.iter().find(|t| t.get("lane") == Some(&here)))
                .and_then(|t| t.get("automation"))
                .cloned();
            crate::automation::automation_of(saved.as_ref())
        };
        set_track(tx, at, &mix, now)?;
        for (k, pts) in auto.iter() {
            let send = k
                .strip_prefix("send")
                .and_then(|r| r.chars().next())
                .is_some_and(|ch| ch.is_ascii_uppercase());
            if k == "gain" || k == "pan" || send {
                crate::automation::set_automation(
                    tx,
                    &Value::Num(at as f64),
                    &s(k),
                    Some(pts),
                    now,
                )?;
            }
        }
        let start = num(d.get("start"), 0.0);
        let seconds = num(d.get("seconds"), 0.0);
        let warp = span_warp(tx.room(), start, num(d.get("rendered"), seconds));
        let media = d.get("media").cloned().unwrap_or_default();
        let mime = d.get("mime").cloned().unwrap_or_default();
        place_segments(
            tx,
            at as f64,
            &media,
            &mime,
            seconds,
            start,
            arr(d.get("segments")),
            &warp,
            0.0,
            now,
        )?;
        set_track(tx, src, &obj![("active", false)], now)?;
        for l in lanes.iter_mut() {
            if *l >= at as f64 {
                *l += 1.0;
            }
        }
        lanes.push(at as f64);
    }
    lanes.sort_by(|a, b| cmp(*a, *b));
    Ok(answer(
        Value::Arr(lanes.into_iter().map(Value::Num).collect()),
        relanes,
    ))
}

/// `placeBounce {lane, media, mime?, seconds, start, segments, shift?, rendered?}` (bounce.js
/// pasteBounced onto a track): the bounce's clips on `lane`, moved by `shift`, warped to the
/// tempo map over what was rendered. Returns the items.
pub fn place_bounce(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let lane = num(c.get("lane"), f64::NAN);
    if !(0.0..MAX_TRACKS).contains(&lane) {
        return Ok(Value::Null);
    }
    let start = num(c.get("start"), 0.0);
    let seconds = num(c.get("seconds"), 0.0);
    let warp = span_warp(tx.room(), start, num(c.get("rendered"), seconds));
    let media = c.get("media").cloned().unwrap_or_default();
    let mime = c.get("mime").cloned().unwrap_or_default();
    let out = place_segments(
        tx,
        lane,
        &media,
        &mime,
        seconds,
        start,
        arr(c.get("segments")),
        &warp,
        num(c.get("shift"), 0.0),
        now,
    )?;
    Ok(Value::Arr(out))
}

/// `layoutBounce {id, from, seconds, segments}` (bounce.js bounceInPlace, after the flatten):
/// the one clip a flatten made (its recording starts at `from` on the time scale and is
/// `seconds` long) cut to the bounce's layout: one clip a segment, each named "<clip>
/// (Bounce)"; none left when there are no segments. Returns the items.
pub fn layout_bounce(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let id = c.get("id").cloned().unwrap_or_default();
    if tx.find(&id).is_none() {
        return Ok(Value::Null);
    }
    let from = num(c.get("from"), 0.0);
    let seconds = num(c.get("seconds"), 0.0);
    let segs = arr(c.get("segments"));
    let mut out = Vec::new();
    for (k, sg) in segs.iter().enumerate() {
        let mut item_id = id.clone();
        if k > 0 {
            let i = tx.find(&id).expect("the clip");
            let Value::Obj(mut copy) = tx.item(i).clone() else {
                continue;
            };
            item_id = Value::from(tx.new_id("i", now));
            copy.insert("id", item_id.clone());
            tx.push(List::Items, Value::Obj(copy))?;
        }
        let at = to_number(sg.get("at"));
        let end = to_number(sg.get("end"));
        let ch = obj![
            ("at", at),
            ("text", bounce_name(sg.get("name"))),
            (
                "trim",
                obj![("start", at - from), ("end", min(seconds, end - from))]
            ),
        ];
        out.push(update_item(tx, &item_id, &ch, &[], now)?);
    }
    if segs.is_empty() {
        remove_item(tx, &id, None, now)?;
    }
    Ok(Value::Arr(out))
}

/// `addBounceTake {group, media, mime?, seconds}` (bounce.js pasteBounced onto a take lane):
/// a new take on every segment of take group `group`, named "Take <n> (Bounce)". Returns it.
pub fn add_bounce_take(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let gid = c.get("group").cloned().unwrap_or_default();
    let groups = take_groups(tx);
    let Some(g) = groups.iter().find(|g| g.id == gid) else {
        return Ok(Value::Null);
    };
    let take = obj![
        ("id", tx.new_id("t", now)),
        ("media", c.get("media").cloned().unwrap_or_default()),
        ("mime", c.get("mime").cloned().unwrap_or_default()),
        ("seconds", c.get("seconds").cloned().unwrap_or_default()),
        (
            "name",
            bounce_name(Some(&Value::from(format!("Take {}", g.takes.len() + 1))))
        ),
        ("created", now),
    ];
    let ids: Vec<Value> = g.segments.iter().map(|sg| sg.id.clone()).collect();
    for id in ids {
        let Some(i) = tx.find(&id) else { continue };
        let n = arr(tx.item(i).get("takes")).len();
        tx.arr_ins(
            Root::Item(i),
            &[Seg::from("takes")],
            n,
            Value::Obj(take.clone()),
        )?;
        update_item(tx, &id, &Obj::new(), &[], now)?;
    }
    Ok(Value::Obj(take))
}

// ---- MIDI files (midifile.js importMidi, smf.js partClip) ----

/// lite.js barAt: (b0, beats) of the bar beat `b` is in.
pub(crate) fn bar_at(tm: &TempoMap, b: f64) -> (f64, f64) {
    let (mut lo, mut hi) = (0usize, tm.sigs.len() - 1);
    while lo < hi {
        let m = (lo + hi + 1) >> 1;
        if tm.sigs[m].b <= b {
            lo = m;
        } else {
            hi = m - 1;
        }
    }
    let m = tm.sigs[lo];
    let n = ((b - m.b) / m.beats + 1e-9).floor();
    (m.b + n * m.beats, m.beats)
}

/// smf.js partClip: a part ({first, last, notes, cc} in beats of the song) as a clip over whole
/// bars: (at, len) in seconds, its notes and controller lanes from the clip's start.
fn part_clip(part: &Value, tm: &TempoMap) -> (f64, f64, Vec<Value>, Obj) {
    let first = to_number(part.get("first"));
    let last = to_number(part.get("last"));
    let from = bar_at(tm, first).0;
    let (eb0, ebeats) = bar_at(tm, max(first, last - 1e-9));
    let to = max(eb0 + ebeats, from + 1.0);
    let at = tm.time_at(from);
    let mut cc = Obj::new();
    if let Some(Value::Obj(lanes)) = part.get("cc") {
        for (lane, list) in lanes.iter() {
            let pts: Vec<Value> = arr(Some(list))
                .iter()
                .map(|p| {
                    let a = p.as_arr();
                    let t = round6(to_number(a.and_then(|a| a.first())) - from);
                    Value::Arr(vec![
                        Value::Num(t),
                        a.and_then(|a| a.get(1)).cloned().unwrap_or_default(),
                    ])
                })
                .filter(|p| {
                    let t = to_number(p.as_arr().and_then(|a| a.first()));
                    t >= 0.0 && t <= to - from
                })
                .collect();
            if !pts.is_empty() {
                cc.insert(lane.clone(), pts);
            }
        }
    }
    let notes = arr(part.get("notes"))
        .iter()
        .map(|n| {
            Value::Obj(obj![
                ("p", n.get("p").cloned().unwrap_or_default()),
                ("t", round6(to_number(n.get("t")) - from)),
                ("d", n.get("d").cloned().unwrap_or_default()),
                ("v", n.get("v").cloned().unwrap_or_default()),
            ])
        })
        .collect();
    (at, tm.time_at(to) - at, notes, cc)
}

/// The lanes of lite.js clipsOf's clips, without working out their warps.
fn clip_lanes(tx: &Tx) -> Vec<f64> {
    tx.in_room()
        .into_iter()
        .map(|i| tx.item(i))
        .filter(|it| {
            !truthy(it.get("binned"))
                && it.get("kind") == Some(&s("memo"))
                && it.get("at").is_some_and(|a| !a.is_null())
        })
        .filter(|it| crate::cmd::clips::active_take(it).is_some_and(|t| truthy(t.get("media"))))
        .map(|it| max(0.0, round(num(it.get("lane"), 0.0))))
        .collect()
}

/// `importMidi {lane, tempo?, parts: [{name, first, last, notes, cc}]}` (midifile.js
/// importMidi's change, the file read by smf.js): the file's tempo map and time signatures
/// (setTempo), then each part on the next free track from `lane` on (no clips, not a group),
/// named after it, as a MIDI clip over its bars with its controllers. Returns `{ value:
/// { placed, lanes }, relanes: [] }`: the lanes used, which the page gives an instrument (a
/// track's own instrument isn't ported yet).
pub fn import_midi(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    if let Some(Value::Obj(t)) = c.get("tempo") {
        crate::time::set_tempo(tx, t, now)?;
    }
    let tm = TempoMap::of_room(tx.room());
    let parts = arr(c.get("parts")).to_vec();
    let mut used: Vec<f64> = clip_lanes(tx);
    used.extend(midi_clips_of(tx).iter().map(|c| to_number(c.get("lane"))));
    let routes = Lanes::of_song(tx.song());
    let mut lanes = Vec::new();
    let mut l = max(0.0, num(c.get("lane"), 0.0));
    while l < MAX_TRACKS && lanes.len() < parts.len() {
        let group = routes.t.get(l as usize).is_some_and(|t| t.group);
        if !used.contains(&l) && !group {
            lanes.push(l);
        }
        l += 1.0;
    }
    let mut placed = 0.0;
    let mut made = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let Some(&l) = lanes.get(i) else { continue };
        set_track(
            tx,
            l as usize,
            &obj![("name", part.get("name").cloned().unwrap_or_default())],
            now,
        )?;
        made.push(Value::Num(l));
        let (at, len, notes, cc) = part_clip(part, &tm);
        let f = obj![
            ("lane", l),
            ("at", at),
            ("len", len),
            ("name", part.get("name").cloned().unwrap_or_default()),
            ("notes", notes),
        ];
        let clip = add_midi_clip(tx, &f, now)?;
        if let Some(id) = clip.get("id").cloned() {
            if !cc.is_empty() {
                update_midi(tx, &id, &obj![("cc", cc)], now)?;
            }
            placed += 1.0;
        }
    }
    Ok(answer(
        Value::Obj(obj![("placed", placed), ("lanes", made)]),
        Vec::new(),
    ))
}

// ---- Convert to MIDI (convert.js) ----

/// convert.js noteInClip: a note heard at `t` seconds of clip `c`'s recording (for `d`), in
/// beats from the clip's start on the song's time scale; None when the clip doesn't play then.
pub fn note_in_clip(c: &Clip, tm: &TempoMap, n: &Value) -> Option<Value> {
    let (t, d) = (to_number(n.get("t")), to_number(n.get("d")));
    let o0 = c.offset_of(t);
    let o1 = c.offset_of(t + d);
    if o0 < c.offset - 1e-6 || o0 >= c.offset + c.len || o0.is_nan() {
        return None;
    }
    let b0 = tm.beat_at(c.at);
    let at = c.at + o0 - c.offset;
    let end = c.at + min(o1, c.offset + c.len) - c.offset;
    let bt = tm.beat_at(at) - b0;
    let bd = max(1.0 / 64.0, tm.beat_at(end) - tm.beat_at(at));
    Some(Value::Obj(obj![
        ("p", n.get("p").cloned().unwrap_or_default()),
        ("t", round(bt * 1e4) / 1e4),
        ("d", round(bd * 1e4) / 1e4),
        ("v", n.get("v").cloned().unwrap_or_default()),
    ]))
}

/// `convertToMidi {id, kind, notes}` (convert.js convertClip's change): a new MIDI track below
/// audio clip `id`'s, named "<clip> <kind>", with a MIDI clip over the same span holding
/// `notes` (heard at seconds of the clip's recording: {p, t, d, v}) in the song's beats through
/// the clip's warp and the tempo map. Returns `{ value: the MIDI clip, relanes }` (the page
/// loads the kind's instrument preset onto its track).
pub fn convert_to_midi(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let id = c.get("id").cloned().unwrap_or_default();
    let Some(clip) = clip_now(tx, &id) else {
        return Ok(answer(Value::Null, Vec::new()));
    };
    let tm = TempoMap::of_room(tx.room());
    let notes: Vec<Value> = arr(c.get("notes"))
        .iter()
        .filter_map(|n| note_in_clip(&clip, &tm, n))
        .collect();
    let i = tx.find(&id).expect("the clip");
    let name = clip_name(tx.item(i));
    let kind = crate::js::to_string(c.get("kind"));
    let mut relanes = Vec::new();
    let Some(lane) = insert_below(tx, clip.lane as usize, 1, &mut relanes, now)? else {
        return Ok(answer(Value::Null, relanes));
    };
    set_track(
        tx,
        lane,
        &obj![("name", slice16(&format!("{name} {kind}"), 40))],
        now,
    )?;
    let f = obj![
        ("lane", lane as f64),
        ("at", clip.at),
        ("len", clip.len),
        ("name", slice16(&format!("{name} ({kind})"), 60)),
        ("notes", notes),
    ];
    let made = add_midi_clip(tx, &f, now)?;
    Ok(answer(made, relanes))
}

// ---- Queries (Song::read with `ask`) ----

/// The questions of this family that need the song: `stemParts {ids, range?: {start, end,
/// lanes?}}` (stemrange.js stemPart and clipsInRange: the parts the clips would separate, by
/// clip: {id, lane, media, name, at, end, from, to}) and `warpDrag {id, s?, i?}` (app.js
/// startWarp: the clip's item as a drag of warp marker `i`, or of a new one on the recording's
/// second `s`, starts it, with that marker's index and the beats it may move between:
/// {i, lo, hi, item}). None: not one of them.
pub fn ask(song: &crate::Song, q: &Obj) -> Option<Result<Value, Error>> {
    let room = song.room().as_obj()?;
    let find = |id: &Value| song.items().iter().find(|i| i.get("id") == Some(id));
    Some(match q.get("ask").and_then(Value::as_str)? {
        "stemParts" => {
            let range = q.get("range").filter(|r| truthy(Some(r)));
            let span = range.map(|r| (to_number(r.get("start")), to_number(r.get("end"))));
            if span.is_some_and(|(a, b)| !(b > a)) {
                return Some(Ok(Value::Arr(Vec::new())));
            }
            let lanes: Option<Vec<f64>> = range
                .and_then(|r| r.get("lanes"))
                .and_then(Value::as_arr)
                .map(|a| a.iter().map(|x| to_number(Some(x))).collect());
            let mut out = Vec::new();
            for id in arr(q.get("ids")) {
                let Some(item) = find(id) else { continue };
                let Some(c) = clip_of(item, room) else {
                    continue;
                };
                if lanes.as_ref().is_some_and(|l| !l.contains(&c.lane)) {
                    continue;
                }
                let Some((at, end, from, to)) = stem_part(&c, span) else {
                    continue;
                };
                let media = crate::cmd::clips::active_take(item)
                    .and_then(|t| t.get("media"))
                    .cloned()
                    .unwrap_or_default();
                out.push(Value::Obj(obj![
                    ("id", c.id.clone()),
                    ("lane", c.lane),
                    ("media", media),
                    ("name", clip_name(item)),
                    ("at", at),
                    ("end", end),
                    ("from", from),
                    ("to", to),
                ]));
            }
            Ok(Value::Arr(out))
        }
        "warpDrag" => {
            let Some(item) = find(q.get("id").unwrap_or(&Value::Null)) else {
                return Some(Ok(Value::Null));
            };
            Ok(warp_drag(item, room, q))
        }
        "warpMove" => Ok(warp_move(
            q.get("item").unwrap_or(&Value::Null),
            num(q.get("i"), -1.0),
            q.get("b"),
        )),
        _ => return None,
    })
}

/// lite.js addWarpMarker on a copy of `item`: the copy and the marker's index.
fn with_marker(item: &Value, room: &Obj, sec: f64) -> (Value, f64) {
    let wo = warp_of(Some(item));
    let mut w = Warp::of(&wo);
    if !w.on {
        w.bpm = round(bpm_at(&TempoMap::of_room(room), num(item.get("at"), 0.0)) * 100.0) / 100.0;
    }
    let mut markers = w.markers.clone();
    if let Some(near) = markers.iter().position(|m| (m.0 - sec).abs() < 0.005) {
        return (item.clone(), near as f64);
    }
    if markers.is_empty() && sec > 0.005 {
        markers.push((0.0, r5(w.beat(0.0))));
    }
    markers.push((r5(max(0.0, sec)), r5(w.beat(sec))));
    markers.sort_by(|a, b| cmp(a.0, b.0));
    let list: Vec<Value> = markers
        .iter()
        .map(|m| Value::Obj(obj![("s", m.0), ("b", m.1)]))
        .collect();
    let mut next = wo.clone();
    next.insert("on", true);
    next.insert("bpm", w.bpm);
    next.insert("markers", list);
    let next = warp_of(Some(&Value::Obj(obj![("warp", next)])));
    let mut copy = item.as_obj().cloned().unwrap_or_default();
    copy.insert("warp", next);
    let i = markers
        .iter()
        .position(|m| (m.0 - sec).abs() < 1e-4)
        .map_or(-1.0, |p| p as f64);
    (Value::Obj(copy), i)
}

fn warp_drag(item: &Value, room: &Obj, q: &Obj) -> Value {
    let (pre, i) = match q.get("s").filter(|s| !s.is_null()) {
        Some(sv) => with_marker(item, room, to_number(Some(sv))),
        None => (item.clone(), num(q.get("i"), -1.0)),
    };
    let m = Warp::of(&warp_of(Some(&pre))).markers;
    if !(i >= 0.0) || i as usize >= m.len() {
        return Value::Null;
    }
    let k = i as usize;
    let gap = 1.0 / 64.0;
    let lo = if k > 0 {
        Value::Num(m[k - 1].1 + gap)
    } else {
        Value::Null
    };
    let hi = if k + 1 < m.len() {
        Value::Num(m[k + 1].1 - gap)
    } else {
        Value::Null
    };
    Value::Obj(obj![
        ("i", i),
        ("b", m[k].1),
        ("lo", lo),
        ("hi", hi),
        ("item", pre)
    ])
}

/// The item as moving its warp marker `i` to beat `b` makes it (lite.js rewarp of
/// movedMarkers): what the drag shows before it lets go.
fn warp_move(item: &Value, i: f64, b: Option<&Value>) -> Value {
    let Some(o) = item.as_obj() else {
        return Value::Null;
    };
    let ch = crate::cmd::clips::moved_marker_changes(item, i, b);
    let mut out = o.clone();
    for (k, v) in ch.iter() {
        out.insert(k.clone(), v.clone());
    }
    Value::Obj(out)
}

#[cfg(test)]
mod tests {
    use crate::json::parse;
    use crate::Song;

    const NOW: f64 = 1_765_000_000_000.0;

    fn run(s: &mut Song, c: &str) -> crate::Value {
        s.apply(&parse(c).unwrap()).unwrap()
    }

    /// Every command of the family, then undone and redone exactly (down to key order).
    #[test]
    fn each_command_undoes_and_redoes_exactly() {
        let mut s = Song::new_song("Place", NOW, 1);
        run(
            &mut s,
            r#"{"cmd":"setTempo","changes":{"bpm":100,"points":[{"b":8,"bpm":140,"ramp":true},{"b":16,"bpm":90}]}}"#,
        );
        for l in 0..6 {
            run(
                &mut s,
                &format!(r#"{{"cmd":"setTrack","lane":{l},"changes":{{"name":"T{l}"}}}}"#),
            );
        }
        for i in 0..6 {
            run(
                &mut s,
                &format!(
                    r#"{{"cmd":"addClip","lane":{},"at":{},"media":"m-{i}","seconds":6,"text":"A{i}","warp":{{"on":true,"bpm":120}}}}"#,
                    i % 3,
                    i
                ),
            );
        }
        run(
            &mut s,
            r#"{"cmd":"addMidiClip","lane":4,"at":0,"len":2,"notes":[{"p":60,"t":0.1,"d":0.3}]}"#,
        );
        run(
            &mut s,
            r#"{"cmd":"addTakeGroup","lane":5,"at":2,"takes":[{"media":"t1","seconds":4},{"media":"t2","seconds":4}]}"#,
        );
        let ids: Vec<String> = s
            .items()
            .iter()
            .map(|i| i.get("id").unwrap().as_str().unwrap().to_string())
            .collect();
        let midi = s.room().get("midi").unwrap().as_arr().unwrap()[0]
            .get("id")
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        let group = s
            .items()
            .iter()
            .find_map(|i| i.get("takeGroup"))
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        let a = &ids[0];
        let b = &ids[1];
        let cmds = [
            format!(r#"{{"cmd":"separateStems","rows":["Drums","Bass"],"parts":[{{"id":"{a}","stems":[{{"media":"s1","seconds":4}},{{"media":"s2","seconds":4}}]}}]}}"#),
            format!(r#"{{"cmd":"separateStems","rows":["Drums"],"range":{{"start":0.5,"end":2}},"parts":[{{"id":"{b}","stems":[{{"media":"s3","seconds":2}}]}}]}}"#),
            r#"{"cmd":"bounceToNewTrack","sources":[{"lane":1,"media":"b","seconds":9,"start":0,"segments":[{"at":0,"end":2,"name":"X"},{"at":3,"end":5,"name":""}]}]}"#.to_string(),
            r#"{"cmd":"placeBounce","lane":3,"media":"b","seconds":9,"start":0,"segments":[{"at":1,"end":2,"name":"X"}],"shift":2}"#.to_string(),
            format!(r#"{{"cmd":"layoutBounce","id":"{b}","from":0,"seconds":8,"segments":[{{"at":1,"end":2,"name":"Y"}},{{"at":3,"end":4,"name":"Y"}}]}}"#),
            format!(r#"{{"cmd":"addBounceTake","group":"{group}","media":"k","seconds":4}}"#),
            r#"{"cmd":"importMidi","lane":0,"tempo":{"bpm":111},"parts":[{"name":"P","first":1,"last":6,"notes":[{"p":40,"t":1,"d":1,"v":90}],"cc":{"cc1":[[1,3],[2,9]]}}]}"#.to_string(),
            format!(r#"{{"cmd":"convertToMidi","id":"{a}","kind":"Melody","notes":[{{"p":60,"t":0.5,"d":0.5,"v":100}}]}}"#),
            r#"{"cmd":"stepPress","lane":4,"t":0.5,"pitch":38,"step":2,"v":90}"#.to_string(),
            r#"{"cmd":"stepPress","lane":2,"t":30,"pitch":36,"step":0,"v":90}"#.to_string(),
            format!(r#"{{"cmd":"quantizeNotes","id":"{midi}","grid":0.25,"end":true}}"#),
        ];
        for c in &cmds {
            let before = s.snapshot();
            let out = run(&mut s, c);
            assert!(!out.is_null(), "{c} did something");
            let after = s.snapshot();
            assert_ne!(before, after, "{c} changed the song");
            s.undo();
            assert_eq!(s.snapshot(), before, "{c} undone");
            s.redo();
            assert_eq!(s.snapshot(), after, "{c} redone");
        }
    }

    #[test]
    fn bounce_names_and_span_warps() {
        assert_eq!(
            super::bounce_name(Some(&crate::Value::from("  Bass "))),
            "Bass (Bounce)"
        );
        assert_eq!(super::bounce_name(None), "(Bounce)");
        let room = crate::obj![("tempo", crate::obj![("bpm", 120.0)])];
        assert_eq!(super::span_warp(&room, 1.0, 4.0), (120.0, None));
    }
}
