//! Frozen tracks as the engine plays them, and the rules of freezing (N7b), from core/lite.js
//! frozenLanesOf, frozenAway, frozenClipOf, restingLanes, sendsOnly, frozenTrack, freezeHits,
//! frozenWarp, freezeSpan, freezeRefusal, groupFreezeBlock, sendsUsed, frozenSources and
//! frozenEdit, which stay the page's own copy (and the oracle: ripple-bridge's
//! `tests/oracle.rs` plays a frozen song as the page does, bit for bit).
//!
//! A frozen track plays its recording (`frozen.media`, from the song's start) in place of its
//! clips, with no instrument, MIDI effects, devices or plug-ins; a frozen group plays its bus's
//! recording and its tracks rest (a track frozen with it for its sends plays that recording
//! into its sends only). Its Session slots play their frozen recordings
//! (`cmd::freeze::frozen_slot_of`). An edit a frozen recording would not follow is refused
//! (`frozen_sources` before and after, `frozen_edit`).

use crate::cmd::clips::{clip_of, lerp_map, warp_time_map, Warp};
use crate::cmd::freeze::frozen_of;
use crate::js::{finite, max, round, truthy};
use crate::json::{Obj, Value};
use crate::lite::{lane_or_null, saved_tracks, warp_of, Lanes};
use crate::obj;
use crate::tempo::TempoMap;
use crate::Song;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// lite.js FROZEN_WARP_MODE: how a frozen recording is warped when the tempo changes.
pub const FROZEN_WARP_MODE: &str = "complex";
/// lite.js MAX_HITS.
const MAX_HITS: usize = 20000;

/// lite.js frozenLanesOf: the frozen tracks' recordings by lane (lite.js frozenOf of each saved
/// track's `frozen`), read straight from the saved tracks.
pub fn frozen_lanes_of(room: &Value) -> BTreeMap<usize, Obj> {
    saved_tracks(room)
        .into_iter()
        .filter_map(|(l, t)| frozen_of(t.get("frozen")).map(|f| (l, f)))
        .collect()
}

/// The saved tracks' outputs (lite.js laneOrNull of each `output`).
fn outputs(room: &Value) -> HashMap<usize, Option<usize>> {
    saved_tracks(room)
        .into_iter()
        .map(|(l, t)| (l, lane_or_null(t.get("output"))))
        .collect()
}

/// lite.js frozenAway: the lanes whose own clips don't play: the frozen tracks' (their
/// recording plays) and the tracks of frozen groups (the group's does).
pub fn frozen_away(room: &Value) -> BTreeSet<usize> {
    let frozen = frozen_lanes_of(room);
    let mut out: BTreeSet<usize> = frozen.keys().copied().collect();
    if frozen.is_empty() {
        return out;
    }
    let out_of = outputs(room);
    for &lane in out_of.keys() {
        let mut seen = BTreeSet::new();
        let mut g = out_of.get(&lane).copied().flatten();
        while let Some(x) = g {
            if !seen.insert(x) {
                break;
            }
            if frozen.contains_key(&x) {
                out.insert(lane);
                break;
            }
            g = out_of.get(&x).copied().flatten();
        }
    }
    out
}

/// lite.js sendsOnly of a saved track: a frozen group's track frozen with it because it sends
/// to returns (`frozen.sends` with a recording), heard only through its sends.
pub fn sends_only(saved: Option<&Value>) -> bool {
    let Some(t) = saved else { return false };
    t.get("sendsOnly") == Some(&Value::Bool(true))
        || frozen_of(t.get("frozen"))
            .is_some_and(|f| f.get("sends") == Some(&Value::Bool(true)) && f.has("media"))
}

/// lite.js sendsUsed of a saved track: a send turned up, or automated.
pub fn sends_used(saved: Option<&Value>) -> bool {
    let Some(t) = saved else { return false };
    let up = t
        .get("sends")
        .and_then(Value::as_arr)
        .is_some_and(|a| a.iter().any(|v| v.as_f64().is_some_and(|x| x > 0.0)));
    up || t
        .get("automation")
        .and_then(Value::as_obj)
        .is_some_and(|a| a.keys().any(|k| member_free_key(k)))
}

/// lite.js isActive of a saved track.
fn active(saved: Option<&Value>) -> bool {
    saved.and_then(|t| t.get("active")) != Some(&Value::Bool(false))
}

/// lite.js restingLanes: the lanes the engine skips whole: deactivated tracks, the tracks of a
/// deactivated group, and the tracks of a frozen group (unless frozen with it for their sends).
/// `except`: a group being frozen, whose tracks play for it. One flag per lane of `lanes`.
pub fn resting_lanes(room: &Value, lanes: &Lanes, except: Option<usize>) -> Vec<bool> {
    let saved = saved_tracks(room);
    let frozen = frozen_lanes_of(room);
    (0..lanes.len())
        .map(|l| {
            let s = saved.get(&l).copied();
            if !active(s) {
                return true;
            }
            let plays = sends_only(s);
            lanes.groups_of(l).iter().any(|&g| {
                Some(g) != except
                    && (!active(saved.get(&g).copied()) || (frozen.contains_key(&g) && !plays))
            })
        })
        .collect()
}

/// A frozen track's recording as the clip the engine plays (lite.js frozenClipOf).
#[derive(Clone, Debug, PartialEq)]
pub struct FrozenClip {
    /// `frozen-<lane>`.
    pub id: String,
    pub lane: usize,
    pub media: String,
    /// Where it starts (seconds on the time scale).
    pub at: f64,
    /// How long it plays (seconds; warped: its length under the song's tempo now).
    pub len: f64,
    /// Where its attacks are (seconds into the recording), when known.
    pub hits: Option<Vec<f64>>,
    /// Played warped (the song's tempo isn't the one it was rendered at).
    pub warp: Option<FrozenWarp>,
}

/// A frozen clip's warp, as lite.js clipOf gives a warped clip's.
#[derive(Clone, Debug, PartialEq)]
pub struct FrozenWarp {
    /// `{on, bpm, mode: complex, markers?}`.
    pub w: Obj,
    pub map: Vec<[f64; 2]>,
    pub beat0: f64,
    /// The recording's own length (seconds).
    pub raw: f64,
    pub stretch: f64,
}

/// lite.js frozenClipOf: with a warp and the song's tempo no longer the one it was rendered at,
/// a warped clip (Complex, its phases starting afresh on its hits); at that tempo, the
/// recording as it is. None for a frozen track with Session slots only.
pub fn frozen_clip_of(lane: usize, f: &Obj, room: &Obj) -> Option<FrozenClip> {
    let media = f.get("media").and_then(Value::as_str)?.to_string();
    let at = finite(f.get("at"), 0.0);
    let len = finite(f.get("len"), 0.0);
    let hits = f
        .get("hits")
        .and_then(Value::as_arr)
        .map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<f64>>());
    let plain = FrozenClip {
        id: format!("frozen-{lane}"),
        lane,
        media,
        at,
        len,
        hits,
        warp: None,
    };
    let Some(fw) = f.get("warp").and_then(Value::as_obj) else {
        return Some(plain);
    };
    if len.is_nan() || len <= 0.0 {
        return Some(plain);
    }
    let mut w = obj![
        ("on", true),
        ("bpm", fw.get("bpm").cloned().unwrap_or_default()),
        ("mode", FROZEN_WARP_MODE)
    ];
    if let Some(m) = fw.get("markers") {
        w.insert("markers", m.clone());
    }
    let warp = Warp::of(&w);
    let tm = TempoMap::of_room(room);
    let beat0 = tm.beat_at(at) - warp.beat(0.0);
    let map = warp_time_map(&warp, len, &tm, beat0);
    // Within a sample or two of one to one (markers are kept to 10 µs): plays as rendered.
    if map.iter().all(|[o, s]| (o - s).abs() < 5e-5) {
        return Some(plain);
    }
    let length = lerp_map(&map, len, 1, 0);
    Some(FrozenClip {
        len: length,
        warp: Some(FrozenWarp {
            w,
            map,
            beat0,
            raw: len,
            stretch: length / len,
        }),
        ..plain
    })
}

/// The recordings the engine plays for frozen tracks (song.js playedAudioClips' frozen part),
/// lane by lane.
pub fn frozen_clips(room: &Value) -> Vec<FrozenClip> {
    let empty = Obj::new();
    let r = room.as_obj().unwrap_or(&empty);
    frozen_lanes_of(room)
        .iter()
        .filter_map(|(l, f)| frozen_clip_of(*l, f, r))
        .collect()
}

/// The hits of a frozen recording `media` (seconds), when a frozen track keeps them (song.js
/// transients: they are known exactly).
pub fn frozen_hits(room: &Value, media: &str) -> Option<Vec<f64>> {
    frozen_lanes_of(room).into_values().find_map(|f| {
        (f.get("media").and_then(Value::as_str) == Some(media))
            .then(|| f.get("hits").and_then(Value::as_arr).cloned())
            .flatten()
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
    })
}

/// lite.js frozenTrack's question: whether the engine bypasses this track's instrument, MIDI
/// effects, devices and plug-ins (it is frozen).
pub fn is_frozen(saved: Option<&Value>) -> bool {
    saved.is_some_and(|t| frozen_of(t.get("frozen")).is_some())
}

/// lite.js hitsOf.
fn hits_of(x: &[f64], len: f64) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    for &s in x {
        if s.is_finite() && s >= 0.0 && s <= len {
            let r = round(s * 1e5) / 1e5;
            if !out.contains(&r) {
                out.push(r);
            }
        }
    }
    out.sort_by(|a, b| a.total_cmp(b));
    out.truncate(MAX_HITS);
    out
}

/// lite.js freezeHits: where a freeze's recording has its attacks (seconds from the song's
/// start): each note of the frozen lanes' MIDI clips and each of their audio clips' starts,
/// exactly, and the hits found in the render (`found`) no nearer than `near` to one of those.
pub fn freeze_hits(
    song: &Song,
    lanes: &[usize],
    found: &[f64],
    seconds: f64,
    near: f64,
) -> Vec<f64> {
    let room = song.room();
    let empty = Obj::new();
    let r = room.as_obj().unwrap_or(&empty);
    let tm = TempoMap::of_room(r);
    let mut exact: Vec<f64> = Vec::new();
    for c in room
        .get("midi")
        .and_then(Value::as_arr)
        .into_iter()
        .flatten()
    {
        if !truthy(c.get("id")) {
            continue;
        }
        let c = crate::lite::norm_midi(c);
        let lane = finite(c.get("lane"), 0.0);
        if !lanes.iter().any(|&l| l as f64 == lane) {
            continue;
        }
        let at = finite(c.get("at"), 0.0);
        let len = finite(c.get("len"), 0.0);
        let offset = finite(c.get("offset"), 0.0);
        let b0 = tm.beat_at(at) - offset;
        for n in c.get("notes").and_then(Value::as_arr).into_iter().flatten() {
            let nt = finite(n.get("t"), 0.0);
            if nt < offset {
                continue;
            }
            let t = tm.time_at(b0 + nt) - at;
            if t >= 0.0 && t < len {
                exact.push(at + t);
            }
        }
    }
    let rid = song.room_id();
    for it in song.items() {
        if it.get("room") != Some(&rid) || truthy(it.get("binned")) {
            continue;
        }
        if let Some(c) = clip_of(it, r) {
            if lanes.iter().any(|&l| l as f64 == c.lane) {
                exact.push(c.at);
            }
        }
    }
    exact.sort_by(|a, b| a.total_cmp(b));
    let far = |s: f64| {
        let lo = exact.partition_point(|&x| x < s);
        let a = exact.get(lo).copied().unwrap_or(f64::INFINITY);
        let b = if lo > 0 {
            exact[lo - 1]
        } else {
            f64::NEG_INFINITY
        };
        !((a - s).abs() < near || (b - s).abs() < near)
    };
    let mut all = exact.clone();
    all.extend(found.iter().copied().filter(|s| far(*s)));
    hits_of(&all, seconds)
}

/// lite.js frozenWarp: the warp a freeze rendered under the song's tempo keeps, for `seconds`
/// of recording from the song's start: `{bpm}` under one tempo, else `{bpm, markers}`.
pub fn frozen_warp(room: &Obj, seconds: f64) -> Obj {
    let tm = TempoMap::of_room(room);
    if tm.segs.len() == 1 {
        return obj![("bpm", tm.segs[0].bpm)];
    }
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
            let mut b = g.b.max((b0 * 8.0).ceil() / 8.0);
            while b < next.min(end) {
                if b > b0 {
                    add(b, &mut bs);
                }
                b += 1.0 / 8.0;
            }
        }
    }
    bs.sort_by(|a, b| a.total_cmp(b));
    let markers: Vec<Value> = bs
        .iter()
        .map(|b| Value::Obj(obj![("s", max(0.0, tm.time_at(*b))), ("b", b - b0)]))
        .collect();
    let bpm = crate::cmd::clips::bpm_at(&tm, max(0.0, seconds));
    // As lite.js frozenWarpOf keeps it (warpOf's markers).
    let n = warp_of(Some(&Value::Obj(obj![(
        "warp",
        obj![("on", true), ("bpm", bpm), ("markers", markers)]
    )])));
    let mut out = obj![("bpm", n.get("bpm").cloned().unwrap_or_default())];
    if let Some(m) = n.get("markers") {
        out.insert("markers", m.clone());
    }
    out
}

/// lite.js freezeSpan: from the song's start to the end of the last clip on `lanes`, plus
/// `tail` seconds. None with nothing to freeze.
pub fn freeze_span(song: &Song, lanes: &[usize], tail: f64) -> Option<(f64, f64)> {
    let room = song.room();
    let empty = Obj::new();
    let r = room.as_obj().unwrap_or(&empty);
    let on = |l: f64| lanes.iter().any(|&x| x as f64 == l);
    let mut end: Option<f64> = None;
    let rid = song.room_id();
    for it in song.items() {
        if it.get("room") != Some(&rid) || truthy(it.get("binned")) {
            continue;
        }
        if let Some(c) = clip_of(it, r) {
            if on(c.lane) {
                end = Some(end.map_or(c.at + c.len, |e: f64| e.max(c.at + c.len)));
            }
        }
    }
    for c in room
        .get("midi")
        .and_then(Value::as_arr)
        .into_iter()
        .flatten()
    {
        if !truthy(c.get("id")) {
            continue;
        }
        let c = crate::lite::norm_midi(c);
        if on(finite(c.get("lane"), 0.0)) {
            let e = finite(c.get("at"), 0.0) + finite(c.get("len"), 0.0);
            end = Some(end.map_or(e, |x: f64| x.max(e)));
        }
    }
    end.map(|e| (0.0, e + tail))
}

/// The name a track is called by in a message.
fn name_of(saved: Option<&Value>, lane: usize) -> String {
    saved
        .and_then(|t| t.get("name"))
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("Track {}", lane + 1))
}

/// lite.js freezeRefusal (the desktop's: hardware is rendered there): why track `lane` can't be
/// frozen, or None.
pub fn freeze_refusal(song: &Song, lane: usize) -> Option<String> {
    let lanes = Lanes::of_song(song);
    if lane >= lanes.len() {
        return Some("There is no track to freeze".into());
    }
    let saved = saved_tracks(song.room());
    let s = saved.get(&lane).copied();
    if is_frozen(s) {
        return Some(format!("{} is frozen already", name_of(s, lane)));
    }
    if let Some(g) = frozen_group_above(song, &lanes, lane) {
        return Some(format!(
            "{} is inside {}, which is frozen",
            name_of(s, lane),
            name_of(saved.get(&g).copied(), g)
        ));
    }
    None
}

/// lite.js frozenGroupAbove with frozen read as frozenOf does.
pub fn frozen_group_above(song: &Song, lanes: &Lanes, lane: usize) -> Option<usize> {
    let frozen = frozen_lanes_of(song.room());
    lanes
        .groups_of(lane)
        .into_iter()
        .rfind(|g| frozen.contains_key(g))
}

/// lite.js groupFreezeBlock: why a group can't be frozen yet (one of its tracks has Session
/// clips), or None.
pub fn group_freeze_block(song: &Song, lane: usize) -> Option<String> {
    let lanes = Lanes::of_song(song);
    if !lanes.t.get(lane).is_some_and(|t| t.group) {
        return None;
    }
    let busy: BTreeSet<usize> = crate::lite::session_lanes(song.room())
        .into_iter()
        .collect();
    let saved = saved_tracks(song.room());
    lanes
        .group_members(lane)
        .into_iter()
        .find(|l| busy.contains(l))
        .map(|l| {
            format!(
                "{} has Session clips: freeze the group's tracks one by one",
                name_of(saved.get(&l).copied(), l)
            )
        })
}

// ---- What a frozen recording was made from (lite.js frozenSources, frozenEdit) ----

/// lite.js AFTER_FADER.
const AFTER_FADER: [&str; 20] = [
    "lane",
    "name",
    "color",
    "gain",
    "pan",
    "mute",
    "solo",
    "active",
    "sends",
    "sendsPre",
    "folded",
    "output",
    "input",
    "midiFrom",
    "midiTo",
    "xfade",
    "monitor",
    "frozen",
    "takeLanes",
    "arm",
];
/// lite.js MEMBER_FREE.
const MEMBER_FREE: [&str; 14] = [
    "lane",
    "name",
    "color",
    "solo",
    "sends",
    "sendsPre",
    "folded",
    "takeLanes",
    "arm",
    "monitor",
    "input",
    "xfade",
    "extOut",
    "frozen",
];

fn after_fader_key(k: &str) -> bool {
    matches!(k, "gain" | "pan" | "mute") || member_free_key(k)
}
fn member_free_key(k: &str) -> bool {
    let b = k.as_bytes();
    k.starts_with("send") && b.len() > 4 && b[4].is_ascii_uppercase()
}

/// What a frozen track's recording was made from, as it stands (lite.js frozenSources): its
/// own settings, its clips, MIDI clips and slots (and a frozen group's tracks'), positions in
/// beats.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    frozen: Obj,
    text: Value,
    pos: Vec<f64>,
}

/// lite.js frozenSources: lane → what its frozen recording was made from, for the frozen lanes.
pub fn frozen_sources(song: &Song) -> BTreeMap<usize, Source> {
    let mut out = BTreeMap::new();
    let room = song.room();
    let frozen = frozen_lanes_of(room);
    if frozen.is_empty() {
        return out;
    }
    let empty = Obj::new();
    let r = room.as_obj().unwrap_or(&empty);
    let tm = TempoMap::of_room(r);
    let saved = saved_tracks(room);
    let out_of = outputs(room);
    let ses = room
        .get("session")
        .is_some()
        .then(|| crate::session::session_of(r));
    let rid = song.room_id();
    let items: Vec<&Value> = song
        .items()
        .iter()
        .filter(|i| {
            i.get("room") == Some(&rid)
                && i.get("kind").and_then(Value::as_str) == Some("memo")
                && i.get("at").is_some_and(|a| !a.is_null())
                && !truthy(i.get("binned"))
        })
        .collect();
    let members_of = |g: usize| -> Vec<usize> {
        let mut m: Vec<usize> = saved
            .keys()
            .copied()
            .filter(|&l| {
                let mut seen = BTreeSet::new();
                let mut o = out_of.get(&l).copied().flatten();
                while let Some(x) = o {
                    if x == g {
                        return true;
                    }
                    if !seen.insert(x) {
                        break;
                    }
                    o = out_of.get(&x).copied().flatten();
                }
                false
            })
            .collect();
        m.sort_unstable();
        m
    };
    for (&lane, f) in &frozen {
        let mut pos: Vec<f64> = Vec::new();
        let settings = |t: Option<&Value>,
                        free: &dyn Fn(&str) -> bool,
                        free_key: &dyn Fn(&str) -> bool,
                        pos: &mut Vec<f64>|
         -> Value {
            let t = t.and_then(Value::as_obj).cloned().unwrap_or_default();
            let mut keys: Vec<&String> = t.keys().filter(|k| !free(k)).collect();
            keys.sort();
            let own: Vec<Value> = keys
                .iter()
                .map(|k| {
                    Value::Arr(vec![
                        Value::from(k.as_str()),
                        t.get(k).cloned().unwrap_or_default(),
                    ])
                })
                .collect();
            let auto = t
                .get("automation")
                .and_then(Value::as_obj)
                .cloned()
                .unwrap_or_default();
            let mut ak: Vec<&String> = auto.keys().filter(|k| !free_key(k)).collect();
            ak.sort();
            let autos: Vec<Value> = ak
                .iter()
                .map(|k| {
                    let v = auto.get(k).cloned().unwrap_or_default();
                    let v = match v {
                        Value::Arr(ps) => Value::Arr(
                            ps.iter()
                                .map(|p| {
                                    let at = |i: usize| p.as_arr().and_then(|a| a.get(i));
                                    pos.push(tm.beat_at(finite(at(0), 0.0)));
                                    let c = at(2).filter(|c| truthy(Some(c)));
                                    Value::Arr(vec![
                                        Value::Num(0.0),
                                        at(1).cloned().unwrap_or_default(),
                                        c.cloned().unwrap_or(Value::Num(0.0)),
                                    ])
                                })
                                .collect(),
                        ),
                        v => v,
                    };
                    Value::Arr(vec![Value::from(k.as_str()), v])
                })
                .collect();
            Value::Arr(vec![Value::Arr(own), Value::Arr(autos)])
        };
        let t = saved.get(&lane).copied();
        let own = settings(
            t,
            &|k| AFTER_FADER.contains(&k) || k == "automation",
            &after_fader_key,
            &mut pos,
        );
        let group = t.is_some_and(|t| truthy(t.get("group")));
        let members = if group { members_of(lane) } else { Vec::new() };
        let mut lanes: BTreeSet<usize> = members.iter().copied().collect();
        lanes.insert(lane);
        let inner: Vec<Value> = members
            .iter()
            .map(|&l| {
                let m = saved.get(&l).copied();
                let sends = m
                    .and_then(|m| frozen_of(m.get("frozen")))
                    .is_some_and(|f| f.get("sends") == Some(&Value::Bool(true)));
                let s = if sends {
                    settings(m, &|k| MEMBER_FREE.contains(&k), &member_free_key, &mut pos)
                } else {
                    settings(
                        m,
                        &|k| MEMBER_FREE.contains(&k) && k != "sends" && k != "sendsPre",
                        &|_| false,
                        &mut pos,
                    )
                };
                Value::Arr(vec![Value::Num(l as f64), s])
            })
            .collect();
        let lane_of = |i: &Value| max(0.0, round(finite(i.get("lane"), 0.0))) as usize;
        let mut mine: Vec<&&Value> = items
            .iter()
            .filter(|i| lanes.contains(&lane_of(i)))
            .collect();
        mine.sort_by(|a, b| {
            crate::js::to_string(a.get("id")).cmp(&crate::js::to_string(b.get("id")))
        });
        let clips: Vec<Value> = mine
            .iter()
            .map(|i| {
                let mut o = i.as_obj().cloned().unwrap_or_default();
                let at = finite(o.get("at"), 0.0);
                o.remove("at");
                o.remove("updated");
                if truthy(warp_of(Some(i)).get("on")) {
                    pos.push(tm.beat_at(at));
                } else {
                    pos.push(at);
                }
                Value::Obj(o)
            })
            .collect();
        let midi: Vec<Value> = room
            .get("midi")
            .and_then(Value::as_arr)
            .into_iter()
            .flatten()
            .filter(|c| {
                c.get("lane")
                    .and_then(Value::as_f64)
                    .is_some_and(|l| l >= 0.0 && lanes.contains(&(l as usize)) && l.fract() == 0.0)
            })
            .map(|c| {
                let mut o = c.as_obj().cloned().unwrap_or_default();
                let at = finite(o.get("at"), 0.0);
                let len = finite(o.get("len"), 0.0);
                o.remove("at");
                o.remove("len");
                pos.push(tm.beat_at(at));
                pos.push(tm.beat_at(at + len));
                Value::Obj(o)
            })
            .collect();
        let slots: Vec<Value> = lanes
            .iter()
            .map(|l| {
                let row = ses
                    .as_ref()
                    .and_then(|s| s.get("slots"))
                    .and_then(|s| s.get(&l.to_string()))
                    .and_then(Value::as_obj)
                    .cloned()
                    .unwrap_or_default();
                let mut ids: Vec<(&String, &Value)> = row.iter().collect();
                ids.sort_by(|a, b| a.0.cmp(b.0));
                Value::Arr(
                    ids.into_iter()
                        .map(|(id, s)| {
                            let key = s
                                .as_obj()
                                .map(crate::cmd::freeze::frozen_slot_key)
                                .unwrap_or_default();
                            Value::Arr(vec![Value::from(id.as_str()), Value::from(key)])
                        })
                        .collect(),
                )
            })
            .collect();
        out.insert(
            lane,
            Source {
                frozen: f.clone(),
                text: Value::Arr(vec![
                    own,
                    Value::Arr(clips),
                    Value::Arr(midi),
                    Value::Arr(slots),
                    Value::Arr(inner),
                ]),
                pos,
            },
        );
    }
    out
}

/// lite.js frozenEdit: the first lane frozen both before and after a change, with the same
/// recording, whose sources the change touched; None when the change is one a frozen
/// recording follows.
pub fn frozen_edit(
    before: &BTreeMap<usize, Source>,
    after: &BTreeMap<usize, Source>,
) -> Option<usize> {
    for (&lane, a) in before {
        let Some(b) = after.get(&lane) else { continue };
        if a.frozen != b.frozen {
            continue;
        }
        if a.text != b.text
            || a.pos.len() != b.pos.len()
            || a.pos.iter().zip(&b.pos).any(|(x, y)| (x - y).abs() > 1e-3)
        {
            return Some(lane);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn base() -> Song {
        Song::new_song("T", 1_765_000_000_000.0, 1)
    }

    fn apply(s: &mut Song, c: &str) -> Value {
        s.apply(&parse(c).unwrap()).unwrap()
    }

    #[test]
    fn frozen_lanes_and_away_follow_groups() {
        let mut s = base();
        apply(&mut s, r#"{"cmd":"groupTracks","lanes":[1,2]}"#);
        let lanes = Lanes::of_song(&s);
        let g = (0..lanes.len()).find(|&l| lanes.t[l].group).unwrap();
        apply(
            &mut s,
            &format!(
                r#"{{"cmd":"setFrozen","lane":{g},"frozen":{{"media":"m-1","at":0,"len":4}}}}"#
            ),
        );
        let f = frozen_lanes_of(s.room());
        assert_eq!(f.keys().copied().collect::<Vec<_>>(), vec![g]);
        let away = frozen_away(s.room());
        assert!(away.contains(&g));
        for m in Lanes::of_song(&s).group_members(g) {
            assert!(away.contains(&m));
        }
        let rest = resting_lanes(s.room(), &Lanes::of_song(&s), None);
        for m in Lanes::of_song(&s).group_members(g) {
            assert!(rest[m]);
        }
        assert!(!rest[g]);
        // Being frozen, its tracks play for it.
        let rest = resting_lanes(s.room(), &Lanes::of_song(&s), Some(g));
        assert!(!rest.iter().any(|x| *x));
        assert!(freeze_refusal(&s, g).unwrap().contains("frozen already"));
        let m = Lanes::of_song(&s).group_members(g)[0];
        assert!(freeze_refusal(&s, m).unwrap().contains("which is frozen"));
    }

    #[test]
    fn a_frozen_clip_plays_as_rendered_at_its_tempo_and_warped_at_another() {
        let mut s = base();
        apply(
            &mut s,
            r#"{"cmd":"setFrozen","lane":0,"frozen":{"media":"m-1","at":0,"len":8,"warp":{"bpm":120},"hits":[0,0.5,1]}}"#,
        );
        let c = frozen_clips(s.room());
        assert_eq!(c.len(), 1);
        assert!(c[0].warp.is_none());
        assert_eq!(c[0].hits.as_deref(), Some(&[0.0, 0.5, 1.0][..]));
        apply(&mut s, r#"{"cmd":"setTempo","changes":{"bpm":60}}"#);
        let c = frozen_clips(s.room());
        let w = c[0].warp.as_ref().unwrap();
        assert!((c[0].len - 16.0).abs() < 1e-9, "{}", c[0].len);
        assert!((w.stretch - 2.0).abs() < 1e-9);
        assert_eq!(w.w.get("mode").and_then(Value::as_str), Some("complex"));
        assert_eq!(frozen_hits(s.room(), "m-1"), Some(vec![0.0, 0.5, 1.0]));
    }

    #[test]
    fn hits_are_the_notes_and_clips_and_far_finds() {
        let mut s = base();
        apply(
            &mut s,
            r#"{"cmd":"addMidiClip","lane":1,"at":2,"len":2,"notes":[{"t":0,"d":1,"p":60,"v":100},{"t":1,"d":1,"p":62,"v":100}]}"#,
        );
        apply(
            &mut s,
            r#"{"cmd":"addClip","lane":1,"at":5,"media":"m-1","seconds":1}"#,
        );
        let h = freeze_hits(&s, &[1], &[2.01, 3.0, 4.2], 10.0, 0.02);
        // 120 bpm: notes at 2 and 2.5 s, the clip at 5, and the finds not near them.
        assert_eq!(h, vec![2.0, 2.5, 3.0, 4.2, 5.0]);
        assert_eq!(freeze_span(&s, &[1], 4.0), Some((0.0, 10.0)));
        assert_eq!(freeze_span(&s, &[2], 4.0), None);
    }

    #[test]
    fn an_edit_of_what_was_frozen_is_found() {
        let mut s = base();
        let c = apply(
            &mut s,
            r#"{"cmd":"addClip","lane":0,"at":1,"media":"m-1","seconds":2}"#,
        );
        apply(
            &mut s,
            r#"{"cmd":"setFrozen","lane":0,"frozen":{"media":"m-2","at":0,"len":4}}"#,
        );
        let before = frozen_sources(&s);
        apply(
            &mut s,
            r#"{"cmd":"setTrack","lane":0,"changes":{"gain":0.5,"name":"X"}}"#,
        );
        assert_eq!(frozen_edit(&before, &frozen_sources(&s)), None);
        let id = c.get("id").unwrap().to_json();
        apply(&mut s, &format!(r#"{{"cmd":"moveClip","id":{id},"at":2}}"#));
        assert_eq!(frozen_edit(&before, &frozen_sources(&s)), Some(0));
    }

    #[test]
    fn frozen_warp_is_the_tempo_or_its_markers() {
        let mut s = base();
        let r = s.room().as_obj().unwrap().clone();
        assert_eq!(
            Value::Obj(frozen_warp(&r, 10.0)).to_json(),
            r#"{"bpm":120}"#
        );
        apply(&mut s, r#"{"cmd":"addTempoPoint","b":4,"bpm":60}"#);
        let w = frozen_warp(s.room().as_obj().unwrap(), 10.0);
        assert_eq!(w.get("bpm"), Some(&Value::Num(60.0)));
        assert!(w
            .get("markers")
            .and_then(Value::as_arr)
            .is_some_and(|m| m.len() >= 2));
    }
}
