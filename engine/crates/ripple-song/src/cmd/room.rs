//! The song's own settings that the page last edited in JS (M31 songlast), as commands:
//!
//! - `setDraft {media, mime?, seconds?, name?}` (Make the draft: lite.js setDraft, the room's
//!   `finished` that Flowstate's pane plays on Home);
//! - `setRenderMatrix {matrix}` (the Export dialog's render matrix, lite.js setRenderMatrix;
//!   the page runs it quietly: no undo step, as before);
//! - `setAraArchives {list}` (the ARA documents' archives, lite.js setAraArchives; quiet, before
//!   saving, as a plug-in's settings);
//! - `restoreVersion {room, items?, links?, comments?}` (Restore version: a saved version put in
//!   place of the song, by `replace`'s fewest edits);
//! - `addSurfaceLayout {name?, pads?}`, `updateSurfaceLayout {id, changes}`,
//!   `removeSurfaceLayout {id}` (the control surface's Custom Layouts, core/surface.js).
//!
//! The song's title is model.js `updateRoom {changes: {title}}` (model.rs). The JS stays only as
//! the oracle of `core/tests/song-last.test.js`. Fields of a layout no app here knows are kept
//! after its own (surface.js drops them).

use crate::js::{clamp, finite, is_space, round, slice16, to_number, to_string, truthy};
use crate::json::{Obj, Value};
use crate::obj;
use crate::song::{err, Error, Root, Tx};

/// The commands this module runs.
pub const NAMES: &[&str] = &[
    "setDraft",
    "setRenderMatrix",
    "setAraArchives",
    "restoreVersion",
    "addSurfaceLayout",
    "updateSurfaceLayout",
    "removeSurfaceLayout",
];

/// The undo step's name a command gets when it names none (the page's).
pub fn label(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "setDraft" => "Make the draft",
        "setRenderMatrix" => "Render matrix",
        "setAraArchives" => "ARA",
        "restoreVersion" => "Restore version",
        "addSurfaceLayout" => "New Custom Layout",
        "updateSurfaceLayout" => "Custom Layout",
        "removeSurfaceLayout" => "Delete Custom Layout",
        _ => return None,
    })
}

fn trimmed_empty(s: &str) -> bool {
    s.trim_matches(is_space).is_empty()
}

// ---- The draft ----

/// lite.js draftOf.
fn draft_of(room: &Obj) -> Value {
    match room.get("finished") {
        Some(f) if truthy(f.get("media")) => f.clone(),
        _ => Value::Null,
    }
}

/// lite.js setDraft.
pub fn set_draft(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let media = c.get("media");
    if !truthy(media) {
        return Ok(Value::Null);
    }
    let mime = match c.get("mime") {
        m if truthy(m) => m.cloned().unwrap_or_default(),
        _ => Value::from("audio/wav"),
    };
    let name = match c.get("name") {
        n if truthy(n) => to_string(n),
        _ => "Draft".to_string(),
    };
    let f = obj![
        ("media", media.cloned().unwrap_or_default()),
        ("mime", mime),
        (
            "seconds",
            crate::js::max(0.0, finite(c.get("seconds"), 0.0))
        ),
        ("name", slice16(&name, 120))
    ];
    tx.room_put("finished", f)?;
    tx.touch(now)?;
    Ok(draft_of(tx.room()))
}

// ---- The render matrix ----

fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}
fn matrix_range(s: &str) -> bool {
    matches!(s, "song" | "loop" | "selection")
        || s.strip_prefix("section:")
            .is_some_and(|r| (1..=80).contains(&r.len()) && r.bytes().all(word))
}
fn matrix_source(s: &str) -> bool {
    matches!(s, "master" | "stems")
        || s.strip_prefix("track:")
            .is_some_and(|r| (1..=5).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_digit()))
}

/// lite.js renderMatrixOf for a saved matrix.
pub fn render_matrix_of(m: Option<&Value>) -> Obj {
    let empty = Obj::new();
    let m = match m {
        Some(Value::Obj(o)) => o,
        _ => &empty,
    };
    let list = |v: Option<&Value>, ok: fn(&str) -> bool| {
        let mut out: Vec<Value> = Vec::new();
        for x in v.and_then(Value::as_arr).map(Vec::as_slice).unwrap_or(&[]) {
            if let Value::Str(s) = x {
                if ok(s) && !out.contains(x) {
                    out.push(x.clone());
                }
            }
        }
        out.truncate(256);
        Value::Arr(out)
    };
    let ranges = if truthy(m.get("ranges")) {
        list(m.get("ranges"), matrix_range)
    } else {
        Value::Arr(vec![Value::from("song")])
    };
    let sources = if truthy(m.get("sources")) {
        list(m.get("sources"), matrix_source)
    } else {
        Value::Arr(vec![Value::from("master")])
    };
    let pattern = match m.get("pattern") {
        Some(Value::Str(p)) if !trimmed_empty(p) => slice16(p, 200),
        _ => "{song} {range} {track}".to_string(),
    };
    obj![
        ("on", truthy(m.get("on"))),
        ("ranges", ranges),
        ("sources", sources),
        ("pattern", pattern)
    ]
}

// ---- ARA archives ----

/// lite.js araArchivesOf for a saved list.
pub fn ara_archives_of(list: Option<&Value>) -> Vec<Value> {
    let s = |v: Option<&Value>, n: usize| match v {
        Some(Value::Str(x)) => slice16(x, n),
        _ => String::new(),
    };
    let mut out: Vec<Value> = Vec::new();
    for a in list
        .and_then(Value::as_arr)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let factory = s(a.get("factory"), 200);
        let file = s(a.get("file"), 200);
        let climbs = file.contains('/') || file.contains('\\') || file == "." || file == "..";
        if factory.is_empty()
            || file.is_empty()
            || climbs
            || out
                .iter()
                .any(|x| x.get("factory").and_then(Value::as_str) == Some(factory.as_str()))
        {
            continue;
        }
        let name = s(a.get("name"), 80);
        out.push(Value::Obj(obj![
            ("factory", factory.clone()),
            ("name", if name.is_empty() { factory } else { name }),
            ("archive", s(a.get("archive"), 200)),
            ("file", file)
        ]));
    }
    out
}

/// lite.js setAraArchives: null when nothing changes.
pub fn set_ara_archives(tx: &mut Tx, list: Option<&Value>, now: f64) -> Result<Value, Error> {
    let next = ara_archives_of(list);
    if next == ara_archives_of(tx.room().get("ara")) {
        return Ok(Value::Null);
    }
    if next.is_empty() {
        tx.del(Root::Room, &[], "ara")?;
    } else {
        tx.room_put("ara", Value::Arr(next.clone()))?;
    }
    tx.touch(now)?;
    Ok(Value::Arr(next))
}

// ---- Custom Layouts (core/surface.js) ----

const SURFACE_PADS: usize = 64;
const SURFACE_LAYOUTS_MAX: usize = 16;
const LAYOUT_KEYS: [&str; 3] = ["id", "name", "pads"];

/// surface.js padOf.
fn pad_of(v: Option<&Value>) -> Value {
    match v {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Str(s)) if s.is_empty() => Value::Null,
        v => {
            let n = to_number(v);
            if n.is_finite() {
                Value::Num(clamp(round(n), 0.0, 127.0))
            } else {
                Value::Null
            }
        }
    }
}

/// surface.js surfaceLayoutOf (fields it doesn't know kept after its own).
pub fn surface_layout_of(x: &Value) -> Option<Obj> {
    let empty = Obj::new();
    let o = match x {
        Value::Obj(o) => o,
        Value::Arr(_) => &empty,
        _ => return None,
    };
    let saved = o.get("pads").and_then(Value::as_arr);
    let pads: Vec<Value> = (0..SURFACE_PADS)
        .map(|i| pad_of(saved.and_then(|p| p.get(i))))
        .collect();
    let id = match o.get("id") {
        Some(Value::Str(s)) if !s.is_empty() => s.clone(),
        _ => "sl".into(),
    };
    let name = match o.get("name") {
        Some(Value::Str(s)) if !trimmed_empty(s) => slice16(s, 40),
        _ => "Custom".into(),
    };
    let mut out = obj![("id", id), ("name", name), ("pads", Value::Arr(pads))];
    for (k, v) in o.iter() {
        if !LAYOUT_KEYS.contains(&k.as_str()) {
            out.insert(k.clone(), v.clone());
        }
    }
    Some(out)
}

/// surface.js surfaceLayoutsOf.
pub fn surface_layouts_of(room: &Obj) -> Vec<Obj> {
    match room.get("surfaceLayouts") {
        Some(Value::Arr(a)) => a
            .iter()
            .filter_map(surface_layout_of)
            .take(SURFACE_LAYOUTS_MAX)
            .collect(),
        _ => Vec::new(),
    }
}

fn write_layouts(tx: &mut Tx, list: Vec<Obj>, now: f64) -> Result<(), Error> {
    if list.is_empty() {
        tx.del(Root::Room, &[], "surfaceLayouts")?;
    } else {
        tx.room_put(
            "surfaceLayouts",
            Value::Arr(list.into_iter().map(Value::Obj).collect()),
        )?;
    }
    tx.touch(now)
}

/// surface.js addSurfaceLayout.
pub fn add_layout(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let mut list = surface_layouts_of(tx.room());
    if list.len() >= SURFACE_LAYOUTS_MAX {
        return Ok(Value::Null);
    }
    let id = tx.new_id("sl", now);
    let name = c.get("name").cloned().unwrap_or(Value::from("Custom"));
    let pads = c.get("pads").cloned().unwrap_or(Value::Arr(Vec::new()));
    let Some(made) = surface_layout_of(&Value::Obj(obj![
        ("id", id),
        ("name", name),
        ("pads", pads)
    ])) else {
        return Ok(Value::Null);
    };
    list.push(made.clone());
    write_layouts(tx, list, now)?;
    Ok(Value::Obj(made))
}

/// surface.js updateSurfaceLayout: its name, all its pads, or one pad (`{pad, note}`).
pub fn update_layout(
    tx: &mut Tx,
    id: Option<&Value>,
    changes: &Obj,
    now: f64,
) -> Result<Value, Error> {
    let mut list = surface_layouts_of(tx.room());
    let Some(i) = list.iter().position(|l| l.get("id") == id) else {
        return Ok(Value::Null);
    };
    let mut l = list[i].clone();
    if !matches!(changes.get("name"), None | Some(Value::Null)) {
        l.insert("name", changes.get("name").cloned().unwrap_or_default());
    }
    if let Some(p @ Value::Arr(_)) = changes.get("pads") {
        l.insert("pads", p.clone());
    }
    if let Some(Value::Num(p)) = changes.get("pad") {
        if p.fract() == 0.0 && *p >= 0.0 && (*p as usize) < SURFACE_PADS {
            let p = *p as usize;
            let mut pads = l
                .get("pads")
                .and_then(Value::as_arr)
                .cloned()
                .unwrap_or_default();
            while pads.len() <= p {
                pads.push(Value::Null);
            }
            pads[p] = pad_of(changes.get("note"));
            l.insert("pads", Value::Arr(pads));
        }
    }
    let Some(made) = surface_layout_of(&Value::Obj(l)) else {
        return Ok(Value::Null);
    };
    list[i] = made.clone();
    write_layouts(tx, list, now)?;
    Ok(Value::Obj(made))
}

/// surface.js removeSurfaceLayout.
pub fn remove_layout(tx: &mut Tx, id: Option<&Value>, now: f64) -> Result<Value, Error> {
    let list = surface_layouts_of(tx.room());
    let n = list.len();
    let kept: Vec<Obj> = list.into_iter().filter(|l| l.get("id") != id).collect();
    if kept.len() == n {
        return Ok(Value::Bool(false));
    }
    write_layouts(tx, kept, now)?;
    Ok(Value::Bool(true))
}

/// Runs one of [`NAMES`].
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Value, Error> {
    match name {
        "setDraft" => set_draft(tx, c, now),
        "setRenderMatrix" => {
            let m = render_matrix_of(c.get("matrix"));
            tx.room_put("renderMatrix", m)?;
            tx.touch(now)?;
            Ok(Value::Obj(render_matrix_of(tx.room().get("renderMatrix"))))
        }
        "setAraArchives" => set_ara_archives(tx, c.get("list"), now),
        "restoreVersion" => {
            let Some(Value::Obj(room)) = c.get("room") else {
                return err("restoreVersion: the version's room");
            };
            if room.get("id") != tx.room().get("id") {
                return Ok(Value::Null);
            }
            let mut r = Obj::new();
            r.insert("cmd", "replace");
            for k in ["room", "items", "links", "comments"] {
                let v = match c.get(k) {
                    Some(v) => v.clone(),
                    None if k == "room" => continue,
                    None => Value::Arr(Vec::new()),
                };
                r.insert(k, v);
            }
            crate::command::exec(tx, &r)?;
            Ok(Value::Obj(tx.room().clone()))
        }
        "addSurfaceLayout" => add_layout(tx, c, now),
        "updateSurfaceLayout" => {
            let changes = c
                .get("changes")
                .and_then(Value::as_obj)
                .cloned()
                .unwrap_or_default();
            update_layout(tx, c.get("id"), &changes, now)
        }
        "removeSurfaceLayout" => remove_layout(tx, c.get("id"), now),
        _ => err(format!("unknown command {name:?}")),
    }
}
