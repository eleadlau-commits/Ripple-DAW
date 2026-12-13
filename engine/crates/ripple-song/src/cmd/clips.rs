//! Workspace's clip edits (M29 songclips), as core/lite.js and core/arrange.js make them: audio
//! clips (copy, split, resize, crossfade, warp markers, clip envelopes, crop, reverse,
//! consolidate), MIDI clips (copy, split, resize, crop, consolidate), take groups and comping.
//! Where a clip may land on a group track, lite.rs says where it goes (clip_lane, is_group).
//! The JS each stands for is the oracle of the differential test (core/tests/song-clips.test.js).

use crate::js::{clamp, finite, max, min, round, to_number, truthy};
use crate::json::{Obj, Value};
use crate::lite::{
    cc_lanes, clip_envelopes_of, clip_lane, env_loop, midi_index, norm_midi_keep, set_warp,
    update_midi, warp_of, MAX_TRACKS,
};
use crate::model::{add_take, choose_take, make_item, remove_item, s, update_item};
use crate::obj;
use crate::song::{err, Error, List, Root, Tx};
use crate::tempo::TempoMap;

pub const EPS: f64 = 1e-6;
/// lite.js COMP_FADE: the crossfade where two comp segments meet (s).
pub const COMP_FADE: f64 = 0.01;
const EDGE_FADE: f64 = 0.003;

pub(crate) fn num(v: Option<&Value>, d: f64) -> f64 {
    finite(v, d)
}
pub(crate) fn ms(t: f64) -> f64 {
    round(t * 1000.0) / 1000.0
}
fn ns(t: f64) -> f64 {
    round(t * 1e9) / 1e9
}
fn r5(x: f64) -> f64 {
    round(x * 1e5) / 1e5
}
fn present(v: Option<&Value>) -> Option<&Value> {
    v.filter(|v| !v.is_null())
}
fn cmp(a: f64, b: f64) -> std::cmp::Ordering {
    (a - b)
        .partial_cmp(&0.0)
        .unwrap_or(std::cmp::Ordering::Equal)
}
fn pair(a: f64, b: f64) -> Value {
    Value::Arr(vec![Value::Num(a), Value::Num(b)])
}

/// The undo step's name for a command of this family (None: not one of them).
pub fn label(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "copyClip" => "Copy clip",
        "splitClip" => "Split clip",
        "resizeClip" => "Trim clip",
        "setCrossfade" => "Crossfade",
        "addWarpMarker" => "Add warp marker",
        "moveWarpMarker" => "Move warp marker",
        "removeWarpMarker" => "Delete warp marker",
        "setClipEnvelope" => "Clip envelope",
        "setClipEnvLoop" => "Unlink envelopes",
        "cropMidi" | "cropAudio" => "Crop",
        "reverseAudio" => "Reverse",
        "consolidateMidi" | "placeConsolidated" => "Consolidate",
        "addTakeGroup" => "Record takes",
        "compRange" => "Comp",
        _ => return None,
    })
}

/// Runs a command of this family; None when `name` isn't one.
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Option<Result<Value, Error>> {
    let id = c.get("id").cloned().unwrap_or_default();
    let n = |k: &str| num(c.get(k), f64::NAN);
    Some(match name {
        "copyClip" => copy_clip(tx, &id, present(c.get("at")), present(c.get("lane")), now),
        "splitClip" => split_clip(tx, &id, n("t"), now),
        "resizeClip" => {
            let edge = c.get("edge").and_then(Value::as_str).unwrap_or("end");
            resize_clip(tx, &id, edge, n("t"), now)
        }
        "setCrossfade" => set_crossfade(tx, &id, n("seconds"), now),
        // With `b`: the new marker moved to that beat at once (a drag from a new marker).
        "addWarpMarker" => add_warp_marker(tx, &id, n("s"), now).and_then(|i| match c.get("b") {
            Some(b) if !b.is_null() => {
                move_warp_marker(tx, &id, num(Some(&i), -1.0), Some(b), now)?;
                Ok(i)
            }
            _ => Ok(i),
        }),
        "moveWarpMarker" => move_warp_marker(tx, &id, n("i"), c.get("b"), now),
        "removeWarpMarker" => remove_warp_marker(tx, &id, n("i"), now),
        "setClipEnvelope" => {
            let key = c.get("key").and_then(Value::as_str).unwrap_or("");
            set_clip_envelope(tx, &id, key, c.get("points"), now)
        }
        "setClipEnvLoop" => set_clip_env_loop(tx, &id, c.get("beats"), now),
        "cropMidi" => crop_midi(tx, &id, now),
        "cropAudio" => crop_audio(tx, &id, c, now),
        "reverseAudio" => reverse_audio(tx, &id, c, now),
        "consolidateMidi" => consolidate_midi(tx, &ids(c), n("a"), n("b"), now),
        "placeConsolidated" => place_consolidated(tx, &ids(c), c, now),
        "addTakeGroup" => add_take_group(tx, c, now),
        "compRange" => comp_range(
            tx,
            c.get("group").unwrap_or(&Value::Null),
            c.get("take").unwrap_or(&Value::Null),
            n("from"),
            n("to"),
            now,
        ),
        _ => return None,
    })
}

fn ids(c: &Obj) -> Vec<Value> {
    c.get("ids")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default()
}

// ---- Warp arithmetic (lite.js warpBeat, warpSecond, warpTimeMap) ----

/// A warp's numbers: on, bpm, markers (s, b), from lite.js warpOf.
#[derive(Clone, Debug, Default)]
pub struct Warp {
    pub on: bool,
    pub bpm: f64,
    pub markers: Vec<(f64, f64)>,
}

impl Warp {
    pub fn of(w: &Obj) -> Warp {
        let markers = w
            .get("markers")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .map(|m| (to_number(m.get("s")), to_number(m.get("b"))))
                    .collect()
            })
            .unwrap_or_default();
        Warp {
            on: truthy(w.get("on")),
            bpm: to_number(w.get("bpm")),
            markers,
        }
    }
    /// Beats from the recording's start at its second `sec`.
    pub fn beat(&self, sec: f64) -> f64 {
        let r = self.bpm / 60.0;
        let m = &self.markers;
        if m.is_empty() {
            return sec * r;
        }
        if sec <= m[0].0 {
            return m[0].1 + (sec - m[0].0) * r;
        }
        let last = m[m.len() - 1];
        if sec >= last.0 {
            return last.1 + (sec - last.0) * r;
        }
        let mut i = 0;
        while m[i + 1].0 <= sec {
            i += 1;
        }
        m[i].1 + ((sec - m[i].0) * (m[i + 1].1 - m[i].1)) / (m[i + 1].0 - m[i].0)
    }
    /// The recording's second at beat `b` of it.
    pub fn second(&self, b: f64) -> f64 {
        let r = self.bpm / 60.0;
        let m = &self.markers;
        if m.is_empty() {
            return b / r;
        }
        if b <= m[0].1 {
            return m[0].0 + (b - m[0].1) / r;
        }
        let last = m[m.len() - 1];
        if b >= last.1 {
            return last.0 + (b - last.1) / r;
        }
        let mut i = 0;
        while m[i + 1].1 <= b {
            i += 1;
        }
        m[i].0 + ((b - m[i].1) * (m[i + 1].0 - m[i].0)) / (m[i + 1].1 - m[i].1)
    }
}

/// lite.js warpTimeMap: [(seconds into the rendered audio, seconds of the recording)].
pub fn warp_time_map(w: &Warp, raw: f64, map: &TempoMap, beat0: f64) -> Vec<[f64; 2]> {
    let mut bs: Vec<f64> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |b: f64| {
        let b = if b == 0.0 { 0.0 } else { b };
        if seen.insert(b.to_bits()) {
            bs.push(b);
        }
    };
    let end = beat0 + w.beat(raw);
    add(beat0);
    add(end);
    for m in &w.markers {
        if m.0 > 0.0 && m.0 < raw {
            add(beat0 + m.1);
        }
    }
    for (i, g) in map.segs.iter().enumerate() {
        let next = map.segs.get(i + 1).map_or(f64::INFINITY, |n| n.b);
        if g.b > beat0 && g.b < end {
            add(g.b);
        }
        if g.k != 0.0 {
            let mut b = max(g.b, (beat0 * 8.0).ceil() / 8.0);
            while b < min(next, end) {
                if b > beat0 + 1e-9 {
                    add(b);
                }
                b += 1.0 / 8.0;
            }
        }
    }
    bs.sort_by(|a, b| cmp(*a, *b));
    let t0 = map.time_at(beat0);
    bs.iter()
        .map(|&b| [map.time_at(b) - t0, w.second(b - beat0)])
        .collect()
}

/// lite.js lerpMap.
pub fn lerp_map(pts: &[[f64; 2]], x: f64, from: usize, to: usize) -> f64 {
    if pts.len() < 2 {
        return x;
    }
    let (mut i, mut hi) = (0usize, pts.len() - 2);
    while i < hi {
        let m = (i + hi + 1) >> 1;
        if pts[m][from] <= x {
            i = m;
        } else {
            hi = m - 1;
        }
    }
    let (a, b) = (pts[i], pts[i + 1]);
    a[to] + ((x - a[from]) * (b[to] - a[to])) / (b[from] - a[from])
}

/// lite.js bpmAt.
pub fn bpm_at(map: &TempoMap, t: f64) -> f64 {
    let (mut lo, mut hi) = (0usize, map.segs.len() - 1);
    while lo < hi {
        let m = (lo + hi + 1) >> 1;
        if map.segs[m].t <= t {
            lo = m;
        } else {
            hi = m - 1;
        }
    }
    let s = map.segs[lo];
    if t <= s.t {
        s.bpm
    } else {
        s.bpm + s.k * crate::tempo::ramp_beats(s.bpm, s.k, t - s.t)
    }
}

// ---- A recording on the time scale (lite.js clipOf) ----

/// model.js activeTake.
pub fn active_take(item: &Value) -> Option<&Value> {
    let takes = item.get("takes")?.as_arr()?;
    let active = item.get("active");
    takes
        .iter()
        .find(|t| t.get("id") == active)
        .or_else(|| takes.last())
}

/// What lite.js clipOf works out that the edits need (times on the time scale).
#[derive(Clone, Debug)]
pub struct Clip {
    pub id: Value,
    pub lane: f64,
    pub at: f64,
    pub length: f64,
    pub offset: f64,
    pub len: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    pub raw: f64,
    pub stretch: f64,
    /// The take it plays (its id).
    pub take: Value,
    pub warp: Warp,
    pub map: Vec<[f64; 2]>,
}

impl Clip {
    /// The recording's second at `o` seconds into the clip's rendered audio (clipSource).
    pub fn source(&self, o: f64) -> f64 {
        lerp_map(&self.map, o, 0, 1)
    }
    /// And back (clipOffset).
    pub fn offset_of(&self, sec: f64) -> f64 {
        lerp_map(&self.map, sec, 1, 0)
    }
}

/// lite.js clipOf (`room`: the song's room).
pub fn clip_of(item: &Value, room: &Obj) -> Option<Clip> {
    if item.get("kind") != Some(&s("memo")) || present(item.get("at")).is_none() {
        return None;
    }
    let take = active_take(item)?;
    if !truthy(take.get("media")) {
        return None;
    }
    let raw = clamp(
        num(take.get("seconds"), num(item.get("seconds"), 0.0)),
        0.0,
        86_400.0,
    );
    let w = Warp::of(&warp_of(Some(item)));
    let at = max(0.0, num(item.get("at"), 0.0));
    let trim = item.get("trim");
    let g = |k: &str| trim.and_then(|t| t.get(k));
    let trim_start = clamp(num(g("start"), 0.0), 0.0, raw);
    let trim_end = clamp(num(g("end"), raw), trim_start, raw);
    let r1 = if raw == 0.0 { 1.0 } else { raw };
    let mut map = vec![[0.0, 0.0], [r1, r1]];
    if w.on {
        let tm = TempoMap::of_room(room);
        let beat0 = tm.beat_at(at) - w.beat(trim_start);
        map = warp_time_map(&w, raw, &tm, beat0);
    }
    let length = lerp_map(&map, raw, 1, 0);
    let start = lerp_map(&map, trim_start, 1, 0);
    let len = max(0.0, lerp_map(&map, trim_end, 1, 0) - start);
    let f = |k: &str| item.get("fade").and_then(|x| x.get(k));
    Some(Clip {
        id: item.get("id").cloned().unwrap_or_default(),
        lane: max(0.0, round(num(item.get("lane"), 0.0))),
        at,
        length,
        offset: start,
        len,
        fade_in: clamp(num(f("in"), 0.0), 0.0, len),
        fade_out: clamp(num(f("out"), 0.0), 0.0, len),
        raw,
        stretch: if raw > 0.0 { length / raw } else { 1.0 },
        take: take.get("id").cloned().unwrap_or_default(),
        warp: w,
        map,
    })
}

/// The clip of item `i`.
fn clip_at(tx: &Tx, i: usize) -> Option<Clip> {
    clip_of(tx.item(i), tx.room())
}

/// lite.js clipsOf: the room's recordings on the time scale (not binned), in item order.
pub fn clips_of(tx: &Tx) -> Vec<Clip> {
    tx.in_room()
        .into_iter()
        .filter(|&i| !truthy(tx.item(i).get("binned")))
        .filter_map(|i| clip_at(tx, i))
        .collect()
}

/// lite.js midiClipsOf: the room's MIDI clips, normalised.
pub fn midi_clips_of(tx: &Tx) -> Vec<Obj> {
    match tx.room().get("midi") {
        Some(Value::Arr(a)) => a
            .iter()
            .filter(|c| truthy(c.get("id")))
            .map(norm_midi_keep)
            .collect(),
        _ => Vec::new(),
    }
}

/// The MIDI clip `id`, normalised.
fn midi_clip(tx: &Tx, id: &Value) -> Option<Obj> {
    let j = midi_index(tx, id)?;
    let c = tx.room().get("midi")?.as_arr()?.get(j)?;
    Some(norm_midi_keep(c))
}

fn f(o: &Obj, k: &str) -> f64 {
    to_number(o.get(k))
}

/// Where a clip aimed at lane value `l` goes (lite.js clipLane; a value that isn't a number
/// stays as it is).
fn lane_for(tx: &Tx, l: &Value) -> Option<Value> {
    match l {
        Value::Num(x) => clip_lane(tx, *x).map(Value::Num),
        v => Some(v.clone()),
    }
}

// ---- Copy, split, resize ----

/// lite.js copyClip: a copy of a clip at `at` on `lane` (both optional). Returns it.
pub fn copy_clip(
    tx: &mut Tx,
    id: &Value,
    at: Option<&Value>,
    lane: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    if let Some(orig) = midi_clip(tx, id) {
        let mut c = orig.clone();
        c.insert("id", tx.new_id("x", now));
        if let Some(a) = at {
            let (a, l) = TempoMap::of_room(tx.room()).grid_span(Some(a), c.get("len"));
            c.insert("at", a);
            c.insert("len", l);
        }
        if let Some(l) = lane {
            c.insert("lane", l.clone());
        }
        let l = c.get("lane").cloned().unwrap_or_default();
        let to = lane_for(tx, &l).unwrap_or_else(|| orig.get("lane").cloned().unwrap_or_default());
        c.insert("lane", to);
        let clip = Value::Obj(norm_midi_keep(&Value::Obj(c)));
        let n = tx
            .room()
            .get("midi")
            .and_then(Value::as_arr)
            .map_or(0, Vec::len);
        tx.arr_ins(Root::Room, &["midi".into()], n, clip.clone())?;
        tx.touch(now)?;
        return Ok(clip);
    }
    let Some(i) = tx.find(id) else {
        return Ok(Value::Null);
    };
    let src = tx.item(i).clone();
    let Value::Obj(mut copy) = src.clone() else {
        return Ok(Value::Null);
    };
    copy.insert("id", tx.new_id("i", now));
    copy.insert("created", now);
    copy.insert("updated", now);
    copy.insert("x", num(src.get("x"), 200.0) + 24.0);
    copy.insert("y", num(src.get("y"), 160.0) + 24.0);
    if let Some(a) = at {
        copy.insert("at", TempoMap::of_room(tx.room()).grid_time(Some(a)));
    }
    if let Some(l) = lane {
        copy.insert(
            "lane",
            clamp(round(num(Some(l), 0.0)), 0.0, MAX_TRACKS - 1.0),
        );
    }
    if let Some(l) = present(copy.get("lane")).cloned() {
        let to = lane_for(tx, &l).unwrap_or_else(|| src.get("lane").cloned().unwrap_or_default());
        copy.insert("lane", to);
    }
    let v = Value::Obj(copy);
    tx.push(List::Items, v.clone())?;
    Ok(v)
}

/// lite.js splitClip: the left part keeps the item, the right part is a new one (returned);
/// null when `t` isn't inside the clip.
pub fn split_clip(tx: &mut Tx, id: &Value, t: f64, now: f64) -> Result<Value, Error> {
    if let Some(c) = midi_clip(tx, id) {
        let (at, len, offset) = (f(&c, "at"), f(&c, "len"), f(&c, "offset"));
        if t <= at + 0.001 || t >= at + len - 0.001 || t.is_nan() {
            return Ok(Value::Null);
        }
        let tm = TempoMap::of_room(tx.room());
        let beats = tm.beat_at(t) - tm.beat_at(at);
        let right = copy_clip(tx, id, Some(&Value::Num(t)), None, now)?;
        let rid = right.get("id").cloned().unwrap_or_default();
        update_midi(
            tx,
            &rid,
            &obj![("len", at + len - t), ("offset", offset + beats)],
            now,
        )?;
        update_midi(tx, id, &obj![("len", t - at)], now)?;
        return Ok(midi_clip(tx, &rid).map(Value::Obj).unwrap_or_default());
    }
    let Some(i) = tx.find(id) else {
        return Ok(Value::Null);
    };
    let Some(c) = clip_at(tx, i) else {
        return Ok(Value::Null);
    };
    if t <= c.at + 0.001 || t >= c.at + c.len - 0.001 || t.is_nan() {
        return Ok(Value::Null);
    }
    let src = |o: f64| ns(c.source(o));
    let cut = c.offset + (t - c.at);
    let right = copy_clip(tx, id, Some(&Value::Num(t)), None, now)?;
    let rid = right.get("id").cloned().unwrap_or_default();
    let ri = tx.find(&rid).expect("the copy just made");
    tx.put(
        Root::Item(ri),
        &[],
        "trim",
        Value::Obj(obj![("start", src(cut)), ("end", src(c.offset + c.len))]),
    )?;
    tx.put(
        Root::Item(ri),
        &[],
        "fade",
        Value::Obj(obj![("in", 0.0), ("out", c.fade_out)]),
    )?;
    let changes = obj![
        ("trim", obj![("start", src(c.offset)), ("end", src(cut))]),
        ("fade", obj![("in", c.fade_in), ("out", 0.0)]),
    ];
    update_item(tx, id, &changes, &[], now)?;
    let ri = tx.find(&rid).expect("the copy");
    Ok(tx.item(ri).clone())
}

/// lite.js resizeClip: one edge of a clip dragged to time `t` (`edge`: "start" or "end").
pub fn resize_clip(tx: &mut Tx, id: &Value, edge: &str, t: f64, now: f64) -> Result<Value, Error> {
    if let Some(c) = midi_clip(tx, id) {
        let (cat, clen, coff) = (f(&c, "at"), f(&c, "len"), f(&c, "offset"));
        const MIN: f64 = 0.05;
        if edge == "start" {
            let tm = TempoMap::of_room(tx.room());
            let b0 = tm.beat_at(cat) - coff;
            let at = clamp(t, max(0.0, tm.time_at(b0)), cat + clen - MIN);
            let ch = obj![
                ("at", at),
                ("len", cat + clen - at),
                ("offset", max(0.0, tm.beat_at(at) - b0)),
            ];
            return update_midi(tx, id, &ch, now);
        }
        return update_midi(tx, id, &obj![("len", max(MIN, t - cat))], now);
    }
    let Some(i) = tx.find(id) else {
        return Ok(Value::Null);
    };
    let Some(c) = clip_at(tx, i) else {
        return Ok(Value::Null);
    };
    const MIN: f64 = 0.01;
    let src = |o: f64| ns(clamp(c.source(o), 0.0, c.raw));
    if edge == "start" {
        let at = clamp(t, c.at - c.offset, c.at + c.len - MIN);
        let start = c.offset + (at - c.at);
        let g = TempoMap::of_room(tx.room()).grid_time(Some(&Value::Num(at)));
        let ch = obj![
            ("at", g),
            (
                "trim",
                obj![("start", src(start)), ("end", src(c.offset + c.len))]
            ),
        ];
        return update_item(tx, id, &ch, &[], now);
    }
    let end = clamp(c.offset + (t - c.at), c.offset + MIN, c.length);
    let ch = obj![("trim", obj![("start", src(c.offset)), ("end", src(end))])];
    update_item(tx, id, &ch, &[], now)
}

/// arrange.js setCrossfade.
pub fn set_crossfade(tx: &mut Tx, id: &Value, seconds: f64, now: f64) -> Result<Value, Error> {
    let x = max(0.0, round(seconds * 1000.0) / 1000.0);
    if x > 0.0 {
        update_item(tx, id, &obj![("xfade", x)], &[], now)
    } else {
        update_item(tx, id, &Obj::new(), &["xfade".into()], now)
    }
}

// ---- Warp markers ----

/// lite.js addWarpMarker: a marker on the recording's second `sec` where it plays now (the
/// first brings one on the recording's start). Returns its index (or one within 5 ms).
pub fn add_warp_marker(tx: &mut Tx, id: &Value, sec: f64, now: f64) -> Result<Value, Error> {
    let Some(i) = tx.find(id) else {
        return Ok(Value::Null);
    };
    let item = tx.item(i).clone();
    let wo = warp_of(Some(&item));
    let mut w = Warp::of(&wo);
    if !w.on {
        let map = TempoMap::of_room(tx.room());
        w.bpm = round(bpm_at(&map, num(item.get("at"), 0.0)) * 100.0) / 100.0;
    }
    let mut markers = w.markers.clone();
    if let Some(near) = markers.iter().position(|m| (m.0 - sec).abs() < 0.005) {
        return Ok(Value::Num(near as f64));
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
    set_warp(
        tx,
        id,
        &obj![("on", true), ("bpm", w.bpm), ("markers", list)],
        now,
    )?;
    Ok(markers
        .iter()
        .position(|m| (m.0 - sec).abs() < 1e-4)
        .map_or(Value::Num(-1.0), |p| Value::Num(p as f64)))
}

/// lite.js rewarp: the changes for an item whose warp markers become `markers`.
fn rewarp(item: &Value, markers: Option<Vec<Value>>) -> Obj {
    let was_o = warp_of(Some(item));
    let was = Warp::of(&was_o);
    let mut nw = was_o.clone();
    match markers {
        Some(m) => {
            nw.insert("markers", m);
        }
        None => {
            nw.remove("markers");
        }
    }
    let next_o = warp_of(Some(&Value::Obj(obj![("warp", nw)])));
    let next = Warp::of(&next_o);
    let mut changes = obj![("warp", next_o)];
    let Some(trim) = item.get("trim").filter(|t| truthy(Some(t))) else {
        return changes;
    };
    if !was.on {
        return changes;
    }
    let keep = |x: f64| ms(max(0.0, next.second(was.beat(x))));
    let mut t = obj![("start", keep(num(trim.get("start"), 0.0)))];
    match trim.get("end") {
        None => {}
        Some(Value::Null) => {
            t.insert("end", Value::Null);
        }
        e => {
            t.insert("end", keep(num(e, 0.0)));
        }
    }
    changes.insert("trim", t);
    changes
}

fn markers_of(item: &Value) -> Vec<(f64, f64)> {
    Warp::of(&warp_of(Some(item))).markers
}

fn marker_values(m: &[(f64, f64)]) -> Vec<Value> {
    m.iter()
        .map(|m| Value::Obj(obj![("s", m.0), ("b", m.1)]))
        .collect()
}

/// lite.js moveWarpMarker: marker `i` to beat `b` of the recording, between its neighbours.
pub fn move_warp_marker(
    tx: &mut Tx,
    id: &Value,
    i: f64,
    b: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let Some(k) = tx.find(id) else {
        return Ok(Value::Null);
    };
    let item = tx.item(k).clone();
    if !(i >= 0.0 && i.fract() == 0.0 && (i as usize) < markers_of(&item).len()) {
        return Ok(Value::Null);
    }
    let ch = moved_marker_changes(&item, i, b);
    update_item(tx, id, &ch, &[], now)
}

/// lite.js rewarp of movedMarkers: the changes that move warp marker `i` of `item` to beat `b`
/// of the recording, between its neighbours (also the warp drag's preview: cmd/place.rs).
pub(crate) fn moved_marker_changes(item: &Value, i: f64, b: Option<&Value>) -> Obj {
    let mut m = markers_of(item);
    if !(i >= 0.0 && i.fract() == 0.0 && (i as usize) < m.len()) {
        return rewarp(item, (!m.is_empty()).then(|| marker_values(&m)));
    }
    let i = i as usize;
    let gap = 1.0 / 64.0;
    let lo = if i > 0 {
        m[i - 1].1 + gap
    } else {
        f64::NEG_INFINITY
    };
    let hi = if i + 1 < m.len() {
        m[i + 1].1 - gap
    } else {
        f64::INFINITY
    };
    m[i].1 = r5(clamp(num(b, m[i].1), lo, hi));
    rewarp(item, Some(marker_values(&m)))
}

/// lite.js removeWarpMarker.
pub fn remove_warp_marker(tx: &mut Tx, id: &Value, i: f64, now: f64) -> Result<Value, Error> {
    let Some(k) = tx.find(id) else {
        return Ok(Value::Null);
    };
    let item = tx.item(k).clone();
    let mut m = markers_of(&item);
    if !(i >= 0.0 && i.fract() == 0.0 && (i as usize) < m.len()) {
        return Ok(Value::Null);
    }
    m.remove(i as usize);
    let ch = rewarp(&item, (!m.is_empty()).then(|| marker_values(&m)));
    update_item(tx, id, &ch, &[], now)
}

// ---- Clip envelopes ----

/// arrange.js setClipEnvelope: points at seconds of the recording (audio) or beats of the
/// clip (MIDI); none removes it.
pub fn set_clip_envelope(
    tx: &mut Tx,
    id: &Value,
    key: &str,
    points: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let has = points
        .and_then(Value::as_arr)
        .is_some_and(|a| !a.is_empty())
        || points
            .and_then(Value::as_str)
            .is_some_and(|t| !t.is_empty());
    if let Some(c) = midi_clip(tx, id) {
        let mut env = c
            .get("envelopes")
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default();
        if has {
            env.insert(key, points.cloned().unwrap_or_default());
        } else {
            env.remove(key);
        }
        return update_midi(tx, id, &obj![("envelopes", env)], now);
    }
    let Some(i) = tx.find(id) else {
        return Ok(Value::Null);
    };
    let mut env = clip_envelopes_of(tx.item(i).get("envelopes"));
    if has {
        let one = clip_envelopes_of(Some(&Value::Obj(obj![(
            key,
            points.cloned().unwrap_or_default()
        )])));
        env.insert(key, one.get(key).cloned().unwrap_or(Value::Arr(Vec::new())));
    } else {
        env.remove(key);
    }
    if env.is_empty() {
        update_item(tx, id, &Obj::new(), &["envelopes".into()], now)
    } else {
        update_item(tx, id, &obj![("envelopes", env)], &[], now)
    }
}

/// arrange.js setClipEnvLoop: a clip's unlinked envelope length in beats (0 or null: linked).
pub fn set_clip_env_loop(
    tx: &mut Tx,
    id: &Value,
    beats: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let lp = env_loop(beats);
    if midi_index(tx, id).is_some() {
        return update_midi(tx, id, &obj![("envLoop", lp.unwrap_or(0.0))], now);
    }
    match lp {
        Some(l) => update_item(tx, id, &obj![("envLoop", l)], &[], now),
        None => update_item(tx, id, &Obj::new(), &["envLoop".into()], now),
    }
}

// ---- Controller lanes (lite.js lanesIn, mergeLanes, laneValueAt) ----

fn pts(v: &Value) -> Vec<(f64, f64)> {
    v.as_arr()
        .map(|a| {
            a.iter()
                .map(|p| {
                    let p = p.as_arr();
                    (
                        to_number(p.and_then(|p| p.first())),
                        to_number(p.and_then(|p| p.get(1))),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn lane_value_at(p: &[(f64, f64)], t: f64) -> f64 {
    if t < p[0].0 {
        return p[0].1;
    }
    let mut i = 0;
    while i + 1 < p.len() && p[i + 1].0 <= t {
        i += 1;
    }
    let (ta, va) = p[i];
    match p.get(i + 1) {
        None => va,
        Some(n) => va + ((n.1 - va) * (t - ta)) / (n.0 - ta),
    }
}

/// lite.js lanesIn.
pub fn lanes_in(cc: Option<&Value>, from: f64, to: f64, by: f64) -> Obj {
    let mut out = Obj::new();
    for (key, points) in cc_lanes(cc).iter() {
        let p = pts(points);
        let inside: Vec<(f64, f64)> = p
            .iter()
            .copied()
            .filter(|x| x.0 >= from && x.0 < to)
            .collect();
        if inside.is_empty() && !(p[0].0 < from && p[p.len() - 1].0 >= from) {
            continue;
        }
        let mut list = Vec::new();
        if inside.is_empty() || inside[0].0 > from {
            list.push((from, lane_value_at(&p, from)));
        }
        list.extend(inside);
        out.insert(
            key.clone(),
            list.iter().map(|x| pair(x.0 + by, x.1)).collect::<Vec<_>>(),
        );
    }
    out
}

/// lite.js mergeLanes.
pub fn merge_lanes(cc: &Obj, add: &Obj) -> Obj {
    let mut out = cc_lanes(Some(&Value::Obj(cc.clone())));
    for (key, list) in cc_lanes(Some(&Value::Obj(add.clone()))).iter() {
        let l = pts(list);
        let (lo, hi) = (l[0].0, l[l.len() - 1].0);
        let mut all: Vec<Value> = out
            .get(key)
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .filter(|p| {
                        let t = to_number(p.as_arr().and_then(|p| p.first()));
                        t < lo || t > hi
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        all.extend(list.as_arr().cloned().unwrap_or_default());
        let one = cc_lanes(Some(&Value::Obj(obj![(key.as_str(), all)])));
        out.insert(
            key.clone(),
            one.get(key).cloned().unwrap_or(Value::Arr(Vec::new())),
        );
    }
    out
}

// ---- Consolidate, crop, reverse (arrange.js) ----

fn notes_of(c: &Obj) -> Vec<Value> {
    c.get("notes")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default()
}

/// arrange.js cropMidi: a MIDI clip keeps only the notes and lanes it shows, from beat 0.
pub fn crop_midi(tx: &mut Tx, id: &Value, now: f64) -> Result<Value, Error> {
    let Some(j) = midi_index(tx, id) else {
        return Ok(Value::Null);
    };
    let c = midi_clip(tx, id).unwrap_or_default();
    let map = TempoMap::of_room(tx.room());
    let (cat, clen) = (f(&c, "at"), f(&c, "len"));
    let len = map.beat_at(cat + clen) - map.beat_at(cat);
    let lo = f(&c, "offset");
    let hi = lo + len;
    let notes: Vec<Value> = notes_of(&c)
        .into_iter()
        .filter(|n| {
            let t = to_number(n.get("t"));
            t >= lo - EPS && t < hi - EPS
        })
        .map(|n| {
            let mut o = n.as_obj().cloned().unwrap_or_default();
            let t = f(&o, "t");
            let d = f(&o, "d");
            o.insert("t", t - lo);
            o.insert("d", min(d, hi - t));
            Value::Obj(o)
        })
        .collect();
    let cc = truthy(c.get("cc")).then(|| lanes_in(c.get("cc"), lo, hi, -lo));
    let env = truthy(c.get("envelopes")).then(|| {
        let mut out = Obj::new();
        if let Some(Value::Obj(e)) = c.get("envelopes") {
            for (k, ps) in e.iter() {
                let kept: Vec<Value> = ps
                    .as_arr()
                    .map(|a| {
                        a.iter()
                            .filter_map(|p| {
                                let p = p.as_arr()?;
                                let t = to_number(p.first());
                                if !(t >= lo && t <= hi) {
                                    return None;
                                }
                                let mut q = vec![Value::Num(t - lo)];
                                q.extend(p[1..].iter().cloned());
                                Some(Value::Arr(q))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if !kept.is_empty() {
                    out.insert(k.clone(), kept);
                }
            }
        }
        out
    });
    // The saved clip with these fields (unknown ones kept).
    let raw = tx
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map(|a| a[j].clone());
    let mut x = raw.and_then(|v| v.as_obj().cloned()).unwrap_or_default();
    x.insert("notes", notes);
    x.insert("offset", 0.0);
    match cc {
        Some(cc) => {
            x.insert("cc", cc);
        }
        None => {
            x.remove("cc");
        }
    }
    match env {
        Some(e) => {
            x.insert("envelopes", e);
        }
        None => {
            x.remove("envelopes");
        }
    }
    // Normalised now (the JS leaves that to the clip's next edit).
    tx.arr_set(
        Root::Room,
        &["midi".into()],
        j,
        Value::Obj(norm_midi_keep(&Value::Obj(x))),
    )?;
    tx.touch(now)?;
    Ok(midi_clip(tx, id).map(Value::Obj).unwrap_or_default())
}

fn media_fields(c: &Obj, name: &str) -> Obj {
    let mut o = obj![
        ("media", c.get("media").cloned().unwrap_or_default()),
        (
            "mime",
            c.get("mime").cloned().unwrap_or_else(|| s("audio/wav"))
        ),
    ];
    if let Some(v) = c.get("seconds") {
        o.insert("seconds", v.clone());
    }
    o.insert("name", name);
    o
}

/// The clip's envelopes (normalised) with each list made by `f`.
fn map_envelopes(item: &Value, f: impl Fn(&[Value]) -> Vec<Value>) -> Obj {
    clip_envelopes_of(item.get("envelopes"))
        .iter()
        .map(|(k, ps)| {
            (
                k.clone(),
                Value::Arr(f(ps.as_arr().map(Vec::as_slice).unwrap_or(&[]))),
            )
        })
        .collect()
}

fn raw_markers(item: &Value) -> Option<&Vec<Value>> {
    item.get("warp")
        .and_then(|w| w.get("markers"))
        .and_then(Value::as_arr)
        .filter(|m| !m.is_empty())
}

/// arrange.js cropAudio: the clip plays a new recording of just what it showed (`media`,
/// `seconds`), as a new take; its envelopes and warp markers move with the audio.
pub fn crop_audio(tx: &mut Tx, id: &Value, a: &Obj, now: f64) -> Result<Value, Error> {
    let Some(i) = tx.find(id) else {
        return Ok(Value::Null);
    };
    let item = tx.item(i).clone();
    let Some(c) = clip_of(&item, tx.room()) else {
        return Ok(Value::Null);
    };
    let s0 = c.source(c.offset);
    let secs = to_number(a.get("seconds"));
    add_take(tx, id, &media_fields(a, "Cropped"), now)?;
    let mut ch = obj![(
        "trim",
        obj![
            ("start", 0.0),
            ("end", a.get("seconds").cloned().unwrap_or_default())
        ]
    )];
    if truthy(item.get("envelopes")) {
        let env = map_envelopes(&item, |ps| {
            ps.iter()
                .filter_map(|p| {
                    let p = p.as_arr()?;
                    let t = to_number(p.first());
                    if !(t >= s0 - EPS && t <= s0 + secs + EPS) {
                        return None;
                    }
                    let mut q = vec![Value::Num(ms(t - s0))];
                    q.extend(p[1..].iter().cloned());
                    Some(Value::Arr(q))
                })
                .collect()
        });
        ch.insert("envelopes", env);
    }
    if let Some(ms_) = raw_markers(&item) {
        let b0 = c.warp.beat(s0);
        let mut w = item
            .get("warp")
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default();
        let kept: Vec<Value> = ms_
            .iter()
            .filter(|m| {
                let sv = to_number(m.get("s"));
                sv > s0 && sv < s0 + secs
            })
            .map(|m| {
                Value::Obj(obj![
                    ("s", ms(to_number(m.get("s")) - s0)),
                    ("b", to_number(m.get("b")) - b0)
                ])
            })
            .collect();
        w.insert("markers", kept);
        ch.insert("warp", w);
    }
    update_item(tx, id, &ch, &[], now)
}

/// arrange.js reverseAudio: the clip plays its recording backwards (`media`: the whole take
/// reversed) as a new take; trim, fades and envelopes mirror; warp markers go.
pub fn reverse_audio(tx: &mut Tx, id: &Value, a: &Obj, now: f64) -> Result<Value, Error> {
    let Some(i) = tx.find(id) else {
        return Ok(Value::Null);
    };
    let item = tx.item(i).clone();
    let Some(c) = clip_of(&item, tx.room()) else {
        return Ok(Value::Null);
    };
    let raw = c.raw;
    let tr = |k: &str| item.get("trim").and_then(|t| t.get(k));
    let fd = |k: &str| item.get("fade").and_then(|t| t.get(k));
    let (ts, te) = (num(tr("start"), 0.0), num(tr("end"), raw));
    add_take(tx, id, &media_fields(a, "Reversed"), now)?;
    let mut ch = obj![
        (
            "trim",
            obj![
                ("start", ms(max(0.0, raw - te))),
                ("end", ms(max(0.0, raw - ts)))
            ]
        ),
        (
            "fade",
            obj![("in", num(fd("out"), 0.0)), ("out", num(fd("in"), 0.0))]
        ),
    ];
    let unset: Vec<String> = if truthy(item.get("reversed")) {
        vec!["reversed".into()]
    } else {
        ch.insert("reversed", true);
        Vec::new()
    };
    if truthy(item.get("envelopes")) {
        let env = map_envelopes(&item, |ps| {
            let mut out: Vec<(f64, Value)> = ps
                .iter()
                .map(|p| {
                    let p = p.as_arr().cloned().unwrap_or_default();
                    let t = ms(raw - to_number(p.first()));
                    let mut q = vec![Value::Num(t)];
                    q.extend(p.iter().skip(1).cloned());
                    (t, Value::Arr(q))
                })
                .collect();
            out.sort_by(|x, y| cmp(x.0, y.0));
            out.into_iter().map(|x| x.1).collect()
        });
        ch.insert("envelopes", env);
    }
    if raw_markers(&item).is_some() {
        let mut w = item
            .get("warp")
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default();
        w.insert("markers", Vec::<Value>::new());
        ch.insert("warp", w);
    }
    update_item(tx, id, &ch, &unset, now)
}

/// arrange.js consolidateMidi: MIDI clips on one track merged into one over a..b (their notes
/// and lanes inside it). The originals go. Returns the new clip.
pub fn consolidate_midi(
    tx: &mut Tx,
    ids: &[Value],
    a: f64,
    b: f64,
    now: f64,
) -> Result<Value, Error> {
    let map = TempoMap::of_room(tx.room());
    let clips: Vec<Obj> = midi_clips_of(tx)
        .into_iter()
        .filter(|c| c.get("id").is_some_and(|id| ids.contains(id)))
        .collect();
    if clips.is_empty() {
        return Ok(Value::Null);
    }
    let (ba, bb) = (map.beat_at(a), map.beat_at(b));
    let mut notes: Vec<Value> = Vec::new();
    let mut cc = Obj::new();
    for c in &clips {
        let (cat, clen, coff) = (f(c, "at"), f(c, "len"), f(c, "offset"));
        let b0 = map.beat_at(cat) - coff;
        let lo = max(coff, ba - b0);
        let hi = min(coff + (map.beat_at(cat + clen) - map.beat_at(cat)), bb - b0);
        for nt in notes_of(c) {
            let t = to_number(nt.get("t"));
            if t < lo - EPS || t >= hi - EPS {
                continue;
            }
            let mut o = nt.as_obj().cloned().unwrap_or_default();
            let d = f(&o, "d");
            o.insert("t", b0 + t - ba);
            o.insert("d", min(d, hi - t));
            notes.push(Value::Obj(o));
        }
        if truthy(c.get("cc")) {
            cc = merge_lanes(&cc, &lanes_in(c.get("cc"), lo, hi, b0 - ba));
        }
    }
    for c in &clips {
        let id = c.get("id").cloned().unwrap_or_default();
        crate::lite::remove_clip(tx, &id, now)?;
    }
    let f0 = &clips[0];
    let args = obj![
        ("lane", f0.get("lane").cloned().unwrap_or_default()),
        ("at", a),
        ("len", b - a),
        ("name", f0.get("name").cloned().unwrap_or_default()),
        ("notes", notes),
    ];
    let clip = crate::lite::add_midi_clip(tx, &args, now)?;
    if !clip.is_null() && !cc.is_empty() {
        let id = clip.get("id").cloned().unwrap_or_default();
        update_midi(tx, &id, &obj![("cc", cc)], now)?;
    }
    Ok(clip)
}

/// arrange.js placeConsolidated: a new recording (already kept with the song) in place of
/// audio clips on one track; the originals go to the bin. Returns the new clip's item.
pub fn place_consolidated(tx: &mut Tx, ids: &[Value], c: &Obj, now: f64) -> Result<Value, Error> {
    for id in ids {
        crate::lite::remove_clip(tx, id, now)?;
    }
    let at = TempoMap::of_room(tx.room()).grid_time(c.get("at"));
    let mut fields = obj![("kind", "memo")];
    fields.insert("media", c.get("media").cloned().unwrap_or_default());
    fields.insert(
        "mime",
        c.get("mime").cloned().unwrap_or_else(|| s("audio/wav")),
    );
    fields.insert("seconds", ms(to_number(c.get("seconds"))));
    fields.insert("takeName", "Take 1");
    fields.insert(
        "text",
        c.get("name").cloned().unwrap_or_else(|| s("Consolidated")),
    );
    fields.insert("at", at);
    fields.insert("lane", c.get("lane").cloned().unwrap_or_default());
    make_item(tx, &fields, now)
}

// ---- Take lanes and comping (lite.js) ----

/// lite.js addTakeGroup: a loop recording's passes as one recording with a take each (the
/// last chosen). `takes`: [{ media, mime, seconds, name? }]; `bpm`: warped at that tempo.
pub fn add_take_group(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let takes = c
        .get("takes")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    let Some(first) = takes.first() else {
        return Ok(Value::Null);
    };
    let g = |t: &Value, k: &str| t.get(k).cloned();
    let mut fields = obj![("kind", "memo")];
    for k in ["media", "mime", "seconds"] {
        if let Some(v) = g(first, k) {
            fields.insert(k, v);
        }
    }
    fields.insert(
        "takeName",
        g(first, "name")
            .filter(|n| truthy(Some(n)))
            .unwrap_or_else(|| s("Take 1")),
    );
    fields.insert(
        "text",
        c.get("text").cloned().unwrap_or_else(|| s("Recording")),
    );
    for k in ["at", "lane"] {
        if let Some(v) = c.get(k) {
            fields.insert(k, v.clone());
        }
    }
    let item = make_item(tx, &fields, now)?;
    let id = item.get("id").cloned().unwrap_or_default();
    for (i, t) in takes.iter().enumerate().skip(1) {
        let mut tf = Obj::new();
        for k in ["media", "mime", "seconds"] {
            if let Some(v) = g(t, k) {
                tf.insert(k, v);
            }
        }
        tf.insert(
            "name",
            g(t, "name")
                .filter(|n| truthy(Some(n)))
                .unwrap_or_else(|| Value::from(format!("Take {}", i + 1))),
        );
        add_take(tx, &id, &tf, now)?;
    }
    let i = tx.find(&id).expect("the item just made");
    tx.item_put(i, "takeGroup", id.clone())?;
    if truthy(c.get("bpm")) {
        set_warp(
            tx,
            &id,
            &obj![
                ("on", true),
                ("bpm", c.get("bpm").cloned().unwrap_or_default())
            ],
            now,
        )?;
    }
    let i = tx.find(&id).expect("the item");
    Ok(tx.item(i).clone())
}

#[derive(Clone, Debug)]
struct Range {
    from: f64,
    to: f64,
    take: Value,
    src: Value,
    made: bool,
}

pub(crate) struct Group {
    pub(crate) id: Value,
    ref_id: Value,
    pub(crate) lane: f64,
    pub(crate) origin: f64,
    pub(crate) length: f64,
    pub(crate) stretch: f64,
    pub(crate) takes: Vec<Value>,
    pub(crate) segments: Vec<Clip>,
    ranges: Vec<Range>,
}

fn ranges_of(segs: &[Clip]) -> Vec<Range> {
    segs.iter()
        .enumerate()
        .map(|(i, sg)| {
            let end = sg.at + sg.len;
            let from = match i.checked_sub(1).map(|p| &segs[p]) {
                Some(p) if p.at + p.len > sg.at + EPS => (sg.at + p.at + p.len) / 2.0,
                _ => sg.at,
            };
            let to = match segs.get(i + 1) {
                Some(n) if n.at < end - EPS => (n.at + end) / 2.0,
                _ => end,
            };
            Range {
                from,
                to,
                take: sg.take.clone(),
                src: sg.id.clone(),
                made: false,
            }
        })
        .collect()
}

/// lite.js takeGroupsOf (all lanes), as the comp needs them.
pub(crate) fn take_groups(tx: &Tx) -> Vec<Group> {
    let mut by: Vec<(Value, Vec<usize>)> = Vec::new();
    for i in tx.in_room() {
        let it = tx.item(i);
        let Some(g) = it.get("takeGroup").filter(|g| truthy(Some(g))) else {
            continue;
        };
        if it.get("kind") != Some(&s("memo"))
            || present(it.get("at")).is_none()
            || truthy(it.get("binned"))
        {
            continue;
        }
        match by.iter_mut().find(|(k, _)| k == g) {
            Some((_, l)) => l.push(i),
            None => by.push((g.clone(), vec![i])),
        }
    }
    let mut out = Vec::new();
    for (id, items) in by {
        let r = items
            .iter()
            .copied()
            .find(|&i| tx.item(i).get("id") == Some(&id))
            .unwrap_or(items[0]);
        let Some(rc) = clip_at(tx, r) else {
            continue;
        };
        let origin = rc.at - rc.offset;
        let mut segments: Vec<Clip> = items
            .iter()
            .filter_map(|&i| clip_at(tx, i))
            .filter(|c| c.lane == rc.lane && (c.at - c.offset - origin).abs() < 1e-4)
            .collect();
        segments.sort_by(|a, b| cmp(a.at, b.at).then(cmp(a.len, b.len)));
        let ranges = ranges_of(&segments);
        let takes = tx
            .item(r)
            .get("takes")
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default();
        out.push(Group {
            id,
            ref_id: tx.item(r).get("id").cloned().unwrap_or_default(),
            lane: rc.lane,
            origin,
            length: rc.length,
            stretch: rc.stretch,
            takes,
            segments,
            ranges,
        });
    }
    out.sort_by(|a, b| cmp(a.lane, b.lane).then(cmp(a.origin, b.origin)));
    out
}

/// lite.js takeGroupOf's parts the recording commands need (M30 songrec, additive): the
/// group's origin (s), stretch, its takes' ids and its segments' ids.
pub(crate) fn take_group_parts(tx: &Tx, id: &Value) -> Option<(f64, f64, Vec<Value>, Vec<Value>)> {
    let g = take_groups(tx).into_iter().find(|g| &g.id == id)?;
    let takes = g
        .takes
        .iter()
        .map(|t| t.get("id").cloned().unwrap_or_default())
        .collect();
    let segs = g.segments.iter().map(|c| c.id.clone()).collect();
    Some((g.origin, g.stretch, takes, segs))
}

/// lite.js compRange: from..to (s) of take group `group` plays take `take` in the main lane.
/// Returns the segment that now plays the range, or null when nothing changed.
pub fn comp_range(
    tx: &mut Tx,
    group: &Value,
    take: &Value,
    from: f64,
    to: f64,
    now: f64,
) -> Result<Value, Error> {
    let Some(g) = take_groups(tx).into_iter().find(|g| &g.id == group) else {
        return Ok(Value::Null);
    };
    if !g.takes.iter().any(|t| t.get("id") == Some(take)) {
        return Ok(Value::Null);
    }
    let a = max(from, g.origin);
    let b = min(to, g.origin + g.length);
    if b - a < 0.005 || b.is_nan() || a.is_nan() {
        return Ok(Value::Null);
    }
    let under = g
        .ranges
        .iter()
        .find(|r| r.from <= a + EPS && r.to > a)
        .or(g.ranges.first())
        .cloned();
    let mut next: Vec<Range> = Vec::new();
    for r in &g.ranges {
        if r.to <= a + EPS || r.from >= b - EPS {
            next.push(r.clone());
            continue;
        }
        if r.from < a - EPS {
            next.push(Range { to: a, ..r.clone() });
        }
        if r.to > b + EPS {
            next.push(Range {
                from: b,
                ..r.clone()
            });
        }
    }
    let src = under
        .map(|u| u.src)
        .or_else(|| g.segments.first().map(|s| s.id.clone()))
        .unwrap_or_else(|| g.ref_id.clone());
    next.push(Range {
        from: a,
        to: b,
        take: take.clone(),
        src,
        made: true,
    });
    next.sort_by(|x, y| cmp(x.from, y.from));
    let mut joined: Vec<Range> = Vec::new();
    for r in next {
        if let Some(last) = joined.last_mut() {
            if last.take == r.take && (last.to - r.from).abs() < EPS {
                last.to = r.to;
                last.made |= r.made;
                continue;
            }
        }
        joined.push(r);
    }
    let segs = write_comp(tx, &g, &joined, now)?;
    let made = joined.iter().position(|r| r.made).and_then(|k| segs.get(k));
    Ok(match made.and_then(|id| tx.find(id)) {
        Some(i) => tx.item(i).clone(),
        None => Value::Null,
    })
}

/// lite.js writeComp: the ranges as the group's segments; each reuses the item it came from
/// when it can, else is a copy of it. Returns their ids.
fn write_comp(tx: &mut Tx, g: &Group, ranges: &[Range], now: f64) -> Result<Vec<Value>, Error> {
    let end = g.origin + g.length;
    let h = COMP_FADE / 2.0;
    let mut used: Vec<Value> = Vec::new();
    let mut out = Vec::new();
    for (i, r) in ranges.iter().enumerate() {
        let left = i > 0 && (ranges[i - 1].to - r.from).abs() < EPS;
        let right = i + 1 < ranges.len() && (ranges[i + 1].from - r.to).abs() < EPS;
        let at = if left {
            max(g.origin, r.from - h)
        } else {
            r.from
        };
        let stop = if right { min(end, r.to + h) } else { r.to };
        let src = g
            .segments
            .iter()
            .find(|sg| sg.id == r.src)
            .or(g.segments.first());
        let fade_in = if left {
            r.from + h - at
        } else if let Some(sg) = src.filter(|sg| (sg.at - r.from).abs() < EPS) {
            sg.fade_in
        } else if r.from > g.origin + EPS {
            EDGE_FADE
        } else {
            0.0
        };
        let fade_out = if right {
            stop - (r.to - h)
        } else if let Some(sg) = src.filter(|sg| (sg.at + sg.len - r.to).abs() < EPS) {
            sg.fade_out
        } else if r.to < end - EPS {
            EDGE_FADE
        } else {
            0.0
        };
        let reuse = src
            .filter(|sg| !used.contains(&sg.id))
            .map(|sg| sg.id.clone());
        let id = match reuse.and_then(|id| tx.find(&id).map(|_| id)) {
            Some(id) => {
                used.push(id.clone());
                id
            }
            None => {
                let from = src
                    .map(|sg| sg.id.clone())
                    .unwrap_or_else(|| g.ref_id.clone());
                let k = tx
                    .find(&from)
                    .ok_or_else(|| Error("no such segment".into()))?;
                let Value::Obj(mut copy) = tx.item(k).clone() else {
                    return err("an item is an object");
                };
                let nid = Value::from(tx.new_id("i", now));
                copy.insert("id", nid.clone());
                copy.insert("created", now);
                tx.push(List::Items, Value::Obj(copy))?;
                nid
            }
        };
        choose_take(tx, &id, &r.take)?;
        let f = if g.stretch != 0.0 && !g.stretch.is_nan() {
            g.stretch
        } else {
            1.0
        };
        let ch = obj![
            ("at", max(0.0, at)),
            ("lane", g.lane),
            ("takeGroup", g.id.clone()),
            (
                "trim",
                obj![
                    ("start", (at - g.origin) / f),
                    ("end", (stop - g.origin) / f)
                ]
            ),
            (
                "fade",
                obj![
                    ("in", min(fade_in, stop - at)),
                    ("out", min(fade_out, stop - at))
                ]
            ),
        ];
        update_item(tx, &id, &ch, &[], now)?;
        out.push(id);
    }
    for sg in &g.segments {
        if !used.contains(&sg.id) {
            remove_item(tx, &sg.id, None, now)?;
        }
    }
    Ok(out)
}
