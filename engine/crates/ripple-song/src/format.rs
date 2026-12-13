//! Reading and writing the .ripple file (ripple/2), as core/bundle.js `unpack`/`pack`,
//! core/tidy.js `tidyBundle` and core/model.js `mend` do, plus Workspace's normalising of its
//! MIDI clips (core/lite.js normMidi). Unlike the JS, nothing a newer app wrote is dropped: the
//! file's own unknown top-level fields, and unknown fields at every level, are kept to the save.

use crate::js::{finite, max, round, tidy as tidy_text, to_string, truthy, Ids};
use crate::json::{parse, Obj, Value};
use crate::lite::norm_midi_keep;
use crate::song::{Clock, Song};

/// The format a song is written as.
pub const FORMAT: &str = "ripple/2";
/// The formats read (bundle.js READS).
pub const READS: [&str; 3] = ["briktion/1", "briktion/2", "ripple/2"];
/// The apps that keep data of their own under `apps.<name>` (docs/song.md).
pub const APPS: [&str; 3] = ["flowstate", "workspace", "livestage"];

/// Why a file could not be opened, in words for people (the JS messages).
#[derive(Clone, Debug, PartialEq)]
pub enum OpenError {
    /// "This isn't a Ripple room file."
    NotRipple,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::NotRipple => f.write_str("This isn't a Ripple room file."),
        }
    }
}
impl std::error::Error for OpenError {}

const PPS: f64 = 24.0;

fn plain(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::Obj(_)))
}
fn plain_list(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Arr(a)) => a
            .iter()
            .filter(|x| matches!(x, Value::Obj(_)))
            .cloned()
            .collect(),
        _ => Vec::new(),
    }
}
fn list(v: Option<Value>) -> Vec<Value> {
    match v {
        Some(Value::Arr(a)) => a,
        _ => Vec::new(),
    }
}
/// `x && x.id` for an entry.
fn has_id(v: &Value) -> bool {
    truthy(v.get("id"))
}

impl Song {
    /// A new song as Workspace's New song makes it (model.js emptyWorld + makeRoom).
    pub fn new_song(title: &str, now: f64, seed: u32) -> Song {
        let mut s = Song::from_parts(
            Obj::new(),
            Value::Obj(Obj::new()),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Value::Obj(Obj::new()),
            Ids::new(seed),
            Clock::Fixed(now),
        );
        let room = crate::model::make_room(&mut s, title, now);
        s.room = room;
        s.clock = Clock::System;
        s
    }

    /// Opens a .ripple (or older .briktion) file's text, as Song.open does: unpack, tidy, mend,
    /// and Workspace's MIDI clips normalised. `now` is the time mending stamps on what it makes;
    /// `seed` seeds new ids.
    pub fn open(text: &str, now: f64, seed: u32) -> Result<Song, OpenError> {
        Song::open_with(text, now, Ids::new(seed))
    }

    /// [`Song::open`] with the ids' generator given (its counter too: tests in step with model.js).
    pub fn open_with(text: &str, now: f64, mut ids: Ids) -> Result<Song, OpenError> {
        let data = parse(text).map_err(|_| OpenError::NotRipple)?;
        let Value::Obj(mut data) = data else {
            return Err(OpenError::NotRipple);
        };
        let format = data
            .get("format")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !READS.contains(&format.as_str())
            || !matches!(data.get("room"), Some(Value::Obj(r)) if truthy(r.get("id")))
        {
            return Err(OpenError::NotRipple);
        }
        let room = data.remove("room").map(|x| x.1).unwrap_or_default();
        let items = list(data.remove("items").map(|x| x.1));
        let links = list(data.remove("links").map(|x| x.1));
        let comments = list(data.remove("comments").map(|x| x.1));
        let files = match data.remove("files").map(|x| x.1) {
            Some(Value::Obj(o)) => Value::Obj(o),
            _ => Value::Obj(Obj::new()),
        };
        // tidyBundle: what mend takes for granted made true.
        let mut room = room.as_obj().cloned().unwrap_or_default();
        if !plain(room.get("ruler")) {
            room.remove("ruler");
        }
        for k in ["tags", "markers", "layers", "sections"] {
            if room.get(k).is_some_and(|v| !v.is_null()) {
                let l = plain_list(room.get(k));
                room.insert(k, Value::Arr(l));
            }
        }
        if room
            .get("finished")
            .is_some_and(|v| !v.is_null() && !matches!(v, Value::Obj(_)))
        {
            room.insert("finished", Value::Null);
        }
        let items: Vec<Obj> = items
            .into_iter()
            .filter_map(|i| match i {
                Value::Obj(mut o) => {
                    for k in ["takes", "versions"] {
                        if o.get(k).is_some_and(|v| !v.is_null()) {
                            let l = plain_list(o.get(k));
                            o.insert(k, Value::Arr(l));
                        }
                    }
                    if o.get("anchor")
                        .is_some_and(|v| !v.is_null() && !matches!(v, Value::Obj(_)))
                    {
                        o.insert("anchor", Value::Null);
                    }
                    Some(o)
                }
                _ => None,
            })
            .collect();
        let links: Vec<Value> = links
            .into_iter()
            .filter(|x| matches!(x, Value::Obj(_)))
            .collect();
        let comments: Vec<Value> = comments
            .into_iter()
            .filter(|x| matches!(x, Value::Obj(_)))
            .collect();

        let v1 = format == "briktion/1";
        let (room, items, links, comments) = mend(room, items, links, comments, v1, now, &mut ids);
        let mut song = Song::from_parts(
            data,
            Value::Obj(room),
            items,
            links,
            comments,
            files,
            ids,
            Clock::System,
        );
        normalise_midi(&mut song);
        Ok(song)
    }

    /// The song as a .ripple file (bundle.js pack): format, saved, room, items, links,
    /// comments, files, then any top-level fields a newer app wrote.
    pub fn save(&self, saved: f64) -> String {
        let mut o = Obj::new();
        o.insert("format", Value::from(FORMAT));
        o.insert("saved", Value::Num(saved));
        o.insert("room", self.room.clone());
        o.insert("items", Value::Arr(self.items.clone()));
        o.insert("links", Value::Arr(self.links.clone()));
        o.insert("comments", Value::Arr(self.comments.clone()));
        o.insert("files", self.files.clone());
        for (k, v) in self.head.iter() {
            if k != "format" && k != "saved" {
                o.insert(k.clone(), v.clone());
            }
        }
        Value::Obj(o).to_json()
    }

    /// [`Song::save`] with the files given as JSON text (the page keeps the song's files
    /// itself: [`Song::take_files`]), written in their place as they are.
    pub fn save_with_files(&self, saved: f64, files_json: &str) -> String {
        let mut o = Obj::new();
        o.insert("format", Value::from(FORMAT));
        o.insert("saved", Value::Num(saved));
        o.insert("room", self.room.clone());
        o.insert("items", Value::Arr(self.items.clone()));
        o.insert("links", Value::Arr(self.links.clone()));
        o.insert("comments", Value::Arr(self.comments.clone()));
        let mut out = Value::Obj(o).to_json();
        out.pop(); // the closing brace
        out.push_str(",\"files\":");
        out.push_str(files_json);
        for (k, v) in self.head.iter() {
            if k != "format" && k != "saved" && k != "files" {
                out.push(',');
                out.push_str(&Value::from(k.as_str()).to_json());
                out.push(':');
                out.push_str(&v.to_json());
            }
        }
        out.push('}');
        out
    }

    /// `{ room, items, links, comments }` as JSON (what undo compares; the tests' snapshot).
    pub fn snapshot(&self) -> String {
        let mut o = Obj::new();
        o.insert("room", self.room.clone());
        o.insert("items", Value::Arr(self.items.clone()));
        o.insert("links", Value::Arr(self.links.clone()));
        o.insert("comments", Value::Arr(self.comments.clone()));
        Value::Obj(o).to_json()
    }
}

/// Workspace's MIDI clips made valid once, as they are read (lite.js midiClipsOf: clips without
/// an id dropped, each through normMidi; fields it doesn't know are kept). Every MIDI command
/// then normalises only the clip it changes.
fn normalise_midi(song: &mut Song) {
    let Some(room) = song.room.as_obj_mut() else {
        return;
    };
    let Some(Value::Arr(list)) = room.get("midi") else {
        return;
    };
    let out: Vec<Value> = list
        .iter()
        .filter(|c| truthy(c.get("id")))
        .map(|c| Value::Obj(norm_midi_keep(c)))
        .collect();
    room.insert("midi", Value::Arr(out));
}

/// model.js normRuler.
pub(crate) fn norm_ruler(r: Option<&Obj>) -> Value {
    let g = |k: &str| r.and_then(|o| o.get(k));
    let angle = ((finite(g("angle"), 0.0) % 360.0) + 540.0) % 360.0 - 180.0;
    let mut out = crate::obj![
        ("x", finite(g("x"), 120.0)),
        ("y", finite(g("y"), 420.0)),
        ("angle", angle),
        (
            "seconds",
            crate::js::clamp(finite(g("seconds"), 120.0), 10.0, 3600.0)
        ),
        ("pps", crate::js::clamp(finite(g("pps"), PPS), 4.0, 200.0)),
    ];
    // Unlike model.js, a ruler's other fields stay.
    for (k, v) in r.into_iter().flat_map(Obj::iter) {
        if !out.has(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Obj(out)
}

type Mended = (Obj, Vec<Value>, Vec<Value>, Vec<Value>);

/// model.js mend for one room (format 1 or 2).
fn mend(
    r: Obj,
    items: Vec<Obj>,
    links: Vec<Value>,
    comments: Vec<Value>,
    v1: bool,
    now: f64,
    ids: &mut Ids,
) -> Mended {
    let mut room = mend_room(r, v1);
    let room_id = room.get("id").cloned().unwrap_or_default();
    let items: Vec<Obj> = items
        .into_iter()
        .filter(|i| truthy(i.get("id")) && i.get("room") == Some(&room_id))
        .collect();
    let mut out: Vec<Obj> = Vec::with_capacity(items.len());
    for (n, i) in items.into_iter().enumerate() {
        out.push(mend_item(i, v1, n, &room, now, ids));
    }
    let item_ids: std::collections::HashSet<String> = out
        .iter()
        .filter_map(|i| i.get("id"))
        .map(crate::song::id_key)
        .collect();
    let has_item =
        |v: Option<&Value>| v.is_some_and(|v| item_ids.contains(&crate::song::id_key(v)));
    for i in out.iter_mut() {
        let drop = match i.get("anchor") {
            Some(a) if truthy(Some(a)) => {
                a.get("to") != Some(&Value::from("ruler")) && !has_item(a.get("to"))
            }
            _ => false,
        };
        if drop {
            i.insert("anchor", Value::Null);
        }
    }
    let links: Vec<Value> = links
        .into_iter()
        .filter(|l| has_item(l.get("from")) && has_item(l.get("to")))
        .collect();
    let mut comments: Vec<Value> = comments
        .into_iter()
        .filter(|c| {
            if !has_id(c) || c.get("room") != Some(&room_id) {
                return false;
            }
            let t = c.get("target");
            has_item(t)
                || t == Some(&Value::from("room"))
                || t == Some(&Value::from("ruler"))
                || to_string(t).starts_with("marker:")
        })
        .collect();
    for c in comments.iter_mut() {
        let layers = room
            .get("layers")
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default();
        let layer = c.get("layer").cloned();
        if !layers.iter().any(|l| l.get("id").cloned() == layer) {
            let id = match layers.first() {
                Some(l) => l.get("id").cloned(),
                None => {
                    let created = match c.get("created") {
                        Some(v) if truthy(Some(v)) => v.clone(),
                        _ => Value::Num(now),
                    };
                    let id = Value::from(ids.next("y", now));
                    let l =
                        crate::obj![("id", id.clone()), ("name", "Pass 1"), ("created", created)];
                    if let Some(Value::Arr(a)) = room.get_mut("layers") {
                        a.push(Value::Obj(l));
                    }
                    Some(id)
                }
            };
            if let Some(o) = c.as_obj_mut() {
                match id {
                    Some(id) => {
                        o.insert("layer", id);
                    }
                    None => {
                        o.remove("layer");
                    }
                }
            }
        }
    }
    (
        room,
        out.into_iter().map(Value::Obj).collect(),
        links,
        comments,
    )
}

fn mend_room(r: Obj, v1: bool) -> Obj {
    let mut room = r.clone();
    let kind = if r.get("kind") == Some(&Value::from("unsorted")) {
        "unsorted"
    } else {
        "song"
    };
    room.insert("kind", Value::from(kind));
    let title = tidy_text(r.get("title"), 120);
    room.insert(
        "title",
        Value::from(if title.is_empty() {
            "Untitled".to_string()
        } else {
            title
        }),
    );
    room.insert(
        "color",
        if truthy(r.get("color")) {
            r.get("color").cloned().unwrap_or_default()
        } else {
            Value::Null
        },
    );
    let ids_only = |k: &str| match r.get(k) {
        Some(Value::Arr(a)) => Value::Arr(
            a.iter()
                .filter(|t| truthy(Some(t)) && has_id(t))
                .cloned()
                .collect(),
        ),
        _ => Value::Arr(Vec::new()),
    };
    room.insert("tags", ids_only("tags"));
    room.insert("ruler", norm_ruler(r.get("ruler").and_then(Value::as_obj)));
    room.insert("layers", ids_only("layers"));
    let finished = match r.get("finished") {
        Some(f) if truthy(f.get("media")) => f.clone(),
        _ => Value::Null,
    };
    room.insert("finished", finished);
    let mut markers: Vec<Value> = match (r.get("markers"), r.get("sections")) {
        (Some(Value::Arr(a)), _) => a
            .iter()
            .filter(|m| truthy(Some(m)) && has_id(m))
            .map(|m| {
                let mut m = m.as_obj().cloned().unwrap_or_default();
                let t = max(0.0, finite(m.get("t"), 0.0));
                m.insert("t", Value::Num(t));
                Value::Obj(m)
            })
            .collect(),
        (_, Some(Value::Arr(s))) if v1 => s
            .iter()
            .filter(|s| truthy(Some(s)) && has_id(s))
            .enumerate()
            .map(|(i, s)| {
                let mut m = crate::obj![
                    ("id", s.get("id").cloned().unwrap_or_default()),
                    ("t", i as f64 * 30.0)
                ];
                if let Some(n) = s.get("name") {
                    m.insert("name", n.clone());
                }
                Value::Obj(m)
            })
            .collect(),
        _ => Vec::new(),
    };
    sort_by_t(&mut markers);
    room.insert("markers", Value::Arr(markers));
    room
}

/// `list.sort((a, b) => a.t - b.t)` (stable; NaN compares as equal).
pub(crate) fn sort_by_t(list: &mut [Value]) {
    list.sort_by(|a, b| {
        let d = finite_or_nan(a.get("t")) - finite_or_nan(b.get("t"));
        if d < 0.0 {
            std::cmp::Ordering::Less
        } else if d > 0.0 {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
}
fn finite_or_nan(v: Option<&Value>) -> f64 {
    crate::js::to_number(v)
}

fn mend_item(i: Obj, v1: bool, n: usize, room: &Obj, now: f64, ids: &mut Ids) -> Obj {
    let mut item = i.clone();
    let nf = n as f64;
    item.insert(
        "x",
        Value::Num(finite(i.get("x"), 120.0 + (nf % 5.0) * 230.0)),
    );
    item.insert(
        "y",
        Value::Num(finite(i.get("y"), 80.0 + (nf / 5.0).floor() * 170.0)),
    );
    item.insert("angle", Value::Num(finite(i.get("angle"), 0.0)));
    let tags = match i.get("tags") {
        Some(t @ Value::Arr(_)) => t.clone(),
        _ => Value::Arr(Vec::new()),
    };
    item.insert("tags", tags);
    let kind = item
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let created_or_now = |i: &Obj| match i.get("created") {
        Some(v) if truthy(Some(v)) => v.clone(),
        _ => Value::Num(now),
    };
    let marker_of = |sec: Option<&Value>| -> Option<Value> {
        if !v1 || !truthy(sec) {
            return None;
        }
        room.get("markers")?
            .as_arr()?
            .iter()
            .find(|m| m.get("id") == sec)
            .cloned()
    };
    if kind == "words" || kind == "lyrics" {
        let versions = match item.get("versions") {
            Some(Value::Arr(a)) if !a.is_empty() => a.clone(),
            _ => {
                let text = if truthy(i.get("text")) {
                    to_string(i.get("text"))
                } else {
                    String::new()
                };
                vec![Value::Obj(crate::obj![
                    ("id", ids.next("v", now)),
                    ("text", text),
                    ("created", created_or_now(&i))
                ])]
            }
        };
        item.insert("versions", Value::Arr(versions.clone()));
        let active = item.get("active").cloned();
        if !versions.iter().any(|v| v.get("id").cloned() == active) {
            match versions.last().and_then(|v| v.get("id")).cloned() {
                Some(id) => item.insert("active", id),
                None => item.remove("active").map(|x| x.1),
            };
        }
        let active = item.get("active").cloned();
        match versions
            .iter()
            .find(|v| v.get("id").cloned() == active)
            .and_then(|v| v.get("text"))
            .cloned()
        {
            Some(t) => {
                item.insert("text", t);
            }
            None => {
                item.remove("text");
            }
        }
        let anchor = match item.get("anchor") {
            Some(a @ Value::Obj(_)) if truthy(a.get("to")) => {
                let mut out = crate::obj![
                    ("to", a.get("to").cloned().unwrap_or_default()),
                    ("t", max(0.0, finite(a.get("t"), 0.0))),
                    ("dx", finite(a.get("dx"), 0.0)),
                    ("dy", finite(a.get("dy"), -90.0)),
                ];
                // Unlike model.js, the anchor's other fields (level, and any a newer app adds) stay.
                for (k, v) in a.as_obj().into_iter().flat_map(Obj::iter) {
                    if !out.has(k) {
                        out.insert(k.clone(), v.clone());
                    }
                }
                Value::Obj(out)
            }
            _ => Value::Null,
        };
        item.insert("anchor", anchor);
        if let Some(m) = marker_of(i.get("section")) {
            let order = if truthy(i.get("order")) {
                crate::js::to_number(i.get("order"))
            } else {
                0.0
            };
            item.insert(
                "anchor",
                Value::Obj(crate::obj![
                    ("to", "ruler"),
                    ("t", m.get("t").cloned().unwrap_or_default()),
                    ("dx", order * 30.0),
                    ("dy", -110.0)
                ]),
            );
        }
    } else if kind == "memo" {
        if !matches!(item.get("takes"), Some(Value::Arr(_))) {
            let takes = if truthy(i.get("media")) {
                let mime = if truthy(i.get("mime")) {
                    i.get("mime").cloned().unwrap_or_default()
                } else {
                    Value::from("")
                };
                vec![Value::Obj(crate::obj![
                    ("id", ids.next("t", now)),
                    ("media", i.get("media").cloned().unwrap_or_default()),
                    ("mime", mime),
                    ("seconds", finite(i.get("seconds"), 0.0)),
                    ("name", "Take 1"),
                    ("created", created_or_now(&i)),
                ])]
            } else {
                Vec::new()
            };
            item.insert("takes", Value::Arr(takes));
        }
        let takes = item
            .get("takes")
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default();
        let active = item.get("active").cloned();
        if !takes.iter().any(|t| t.get("id").cloned() == active) {
            let id = takes
                .last()
                .and_then(|t| t.get("id"))
                .filter(|v| truthy(Some(v)))
                .cloned()
                .unwrap_or(Value::Null);
            item.insert("active", id);
        }
        let active = item.get("active").cloned();
        if let Some(t) = takes.iter().find(|t| t.get("id").cloned() == active) {
            for k in ["media", "mime", "seconds"] {
                match t.get(k) {
                    Some(v) => {
                        item.insert(k, v.clone());
                    }
                    None => {
                        item.remove(k);
                    }
                }
            }
        }
        item.insert(
            "lane",
            Value::Num(max(0.0, round(finite(item.get("lane"), 0.0)))),
        );
        let at = match item.get("at") {
            None | Some(Value::Null) => Value::Null,
            a => Value::Num(max(0.0, finite(a, 0.0))),
        };
        item.insert("at", at);
        if let Some(m) = marker_of(i.get("section")) {
            item.insert("at", m.get("t").cloned().unwrap_or_default());
            let lane = if truthy(i.get("order")) {
                i.get("order").cloned().unwrap_or_default()
            } else {
                Value::Num(0.0)
            };
            item.insert("lane", lane);
        }
    }
    if v1 {
        item.remove("section");
        item.remove("order");
    }
    item
}
