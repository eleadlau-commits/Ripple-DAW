//! The song's own edits, as core/model.js (Flowstate's rules) makes them, for one room: items,
//! takes, versions, anchors, lineage, sections, comments in layers. Each takes a [`Tx`] (so it
//! is undoable) and returns what the JS function returns, as JSON (null for null).

use crate::format::{norm_ruler, sort_by_t};
use crate::js::{clamp, finite, is_space, max, round, slice16, tidy, to_number, to_string, truthy};
use crate::json::{Obj, Value};
use crate::obj;
use crate::song::{Error, List, Root, Seg, Song, Tx};

pub const KINDS: [&str; 4] = ["words", "lyrics", "memo", "picture"];
pub const TAG_COLORS: [&str; 8] = [
    "#ff6b6b", "#ffb547", "#f5e663", "#5ee3a1", "#46d1e0", "#6f8cff", "#b77dff", "#ff7ac6",
];

pub(crate) fn s(x: &str) -> Value {
    Value::from(x)
}
fn arr(v: Option<&Value>) -> Vec<Value> {
    v.and_then(Value::as_arr).cloned().unwrap_or_default()
}
fn trim(s: &str) -> String {
    s.trim_matches(is_space).to_string()
}
/// `{ ...x }` of a truthy value: an object's copy, an array's or a string's entries by index.
fn spread(v: &Value) -> Obj {
    match v {
        Value::Obj(o) => o.clone(),
        Value::Arr(a) => a
            .iter()
            .enumerate()
            .map(|(i, x)| (i.to_string(), x.clone()))
            .collect(),
        Value::Str(t) => t
            .chars()
            .enumerate()
            .map(|(i, c)| (i.to_string(), Value::from(c.to_string())))
            .collect(),
        _ => Obj::new(),
    }
}

/// model.js makeRoom (a song, its first sections).
pub(crate) fn make_room(song: &mut Song, title: &str, now: f64) -> Value {
    let id = song.new_id("r", now);
    let t = tidy(Some(&s(title)), 120);
    let markers: Vec<Value> = ["Intro", "Verse", "Chorus"]
        .iter()
        .enumerate()
        .map(|(i, n)| {
            Value::Obj(obj![
                ("id", song.new_id("k", now)),
                ("t", i as f64 * 30.0),
                ("name", *n)
            ])
        })
        .collect();
    Value::Obj(obj![
        ("id", id),
        ("kind", "song"),
        (
            "title",
            if t.is_empty() {
                "Untitled".to_string()
            } else {
                t
            }
        ),
        ("method", "seed-to-song"),
        ("color", Value::Null),
        ("tags", Vec::<Value>::new()),
        (
            "ruler",
            obj![
                ("x", 120.0),
                ("y", 420.0),
                ("angle", 0.0),
                ("seconds", 120.0),
                ("pps", 14.0)
            ]
        ),
        ("markers", markers),
        ("layers", Vec::<Value>::new()),
        ("finished", Value::Null),
        ("created", now),
        ("updated", now),
    ])
}

impl Tx<'_> {
    pub(crate) fn room(&self) -> &Obj {
        self.song.room_obj()
    }
    pub(crate) fn find(&mut self, id: &Value) -> Option<usize> {
        self.song.item_pos(id)
    }
    pub(crate) fn item(&self, i: usize) -> &Value {
        &self.song.items[i]
    }
    /// The items of this room (itemsIn): their positions.
    pub(crate) fn in_room(&self) -> Vec<usize> {
        let id = self.song.room_id();
        (0..self.song.items.len())
            .filter(|&i| self.song.items[i].get("room") == Some(&id))
            .collect()
    }
    /// model.js touch.
    pub(crate) fn touch(&mut self, now: f64) -> Result<(), Error> {
        self.room_put("updated", now)
    }
}

// ---- Rooms ----

/// model.js updateRoom: `changes`' fields set (title tidied, ruler merged and normalised);
/// `unset`'s deleted (JavaScript's undefined).
pub fn update_room(tx: &mut Tx, changes: &Obj, unset: &[String], now: f64) -> Result<Value, Error> {
    for (k, v) in changes.iter() {
        match k.as_str() {
            "id" | "kind" => {}
            "title" => {
                let t = tidy(Some(v), 120);
                if !t.is_empty() {
                    tx.room_put("title", t)?;
                }
            }
            "ruler" => {
                let mut r = tx.room().get("ruler").map(spread).unwrap_or_default();
                for (a, b) in spread(v).iter() {
                    r.insert(a.clone(), b.clone());
                }
                tx.room_put("ruler", norm_ruler(Some(&r)))?;
            }
            _ => tx.room_put(k, v.clone())?,
        }
    }
    for k in unset {
        if k != "id" && k != "kind" {
            tx.del(Root::Room, &[], k)?;
        }
    }
    tx.touch(now)?;
    Ok(tx.song.room.clone())
}

// ---- Tags ----

pub fn add_tag(
    tx: &mut Tx,
    name: Option<&Value>,
    color: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let n = tidy(name, 40);
    if n.is_empty() {
        return Ok(Value::Null);
    }
    let tags = arr(tx.room().get("tags"));
    let low = n.to_lowercase();
    if let Some(t) = tags
        .iter()
        .find(|t| to_string(t.get("name")).to_lowercase() == low)
    {
        return Ok(t.clone());
    }
    let color = if truthy(color) {
        color.cloned().unwrap_or_default()
    } else {
        s(TAG_COLORS[tags.len() % TAG_COLORS.len()])
    };
    let tag = Value::Obj(obj![
        ("id", tx.new_id("g", now)),
        ("name", n),
        ("color", color)
    ]);
    tx.arr_ins(Root::Room, &["tags".into()], tags.len(), tag.clone())?;
    tx.touch(now)?;
    Ok(tag)
}

pub fn remove_tag(tx: &mut Tx, tag: &Value, now: f64) -> Result<Value, Error> {
    let tags: Vec<Value> = arr(tx.room().get("tags"))
        .into_iter()
        .filter(|t| t.get("id") != Some(tag))
        .collect();
    tx.room_put("tags", tags)?;
    for i in tx.in_room() {
        let kept: Vec<Value> = arr(tx.item(i).get("tags"))
            .into_iter()
            .filter(|t| t != tag)
            .collect();
        tx.item_put(i, "tags", kept)?;
    }
    tx.touch(now)?;
    Ok(Value::Null)
}

// ---- Items ----

/// model.js makeItem. Returns the item.
pub fn make_item(tx: &mut Tx, fields: &Obj, now: f64) -> Result<Value, Error> {
    let kind = fields
        .get("kind")
        .and_then(Value::as_str)
        .filter(|k| KINDS.contains(k))
        .unwrap_or("words")
        .to_string();
    let id = match fields.get("id") {
        Some(v) if truthy(Some(v)) => v.clone(),
        _ => Value::from(tx.new_id("i", now)),
    };
    let mut item = obj![
        ("id", id),
        ("room", tx.song.room_id()),
        ("kind", kind.as_str()),
        ("x", finite(fields.get("x"), 200.0)),
        ("y", finite(fields.get("y"), 160.0)),
        ("angle", finite(fields.get("angle"), 0.0)),
        ("tags", Vec::<Value>::new()),
        ("created", now),
        ("updated", now),
    ];
    for k in ["color", "size", "w"] {
        if let Some(v) = fields.get(k).filter(|v| !v.is_null()) {
            item.insert(k, v.clone());
        }
    }
    let text = if truthy(fields.get("text")) {
        to_string(fields.get("text"))
    } else {
        String::new()
    };
    if kind == "words" || kind == "lyrics" {
        let v = obj![
            ("id", tx.new_id("v", now)),
            ("text", text.as_str()),
            ("created", now)
        ];
        item.insert("versions", vec![Value::Obj(v.clone())]);
        item.insert("active", v.get("id").cloned().unwrap_or_default());
        item.insert("text", text);
        let anchor = match fields.get("anchor") {
            Some(a) if truthy(Some(a)) => Value::Obj(spread(a)),
            _ => Value::Null,
        };
        item.insert("anchor", anchor);
    } else if kind == "memo" {
        item.insert("text", text);
        item.insert("takes", Vec::<Value>::new());
        item.insert("active", Value::Null);
        item.insert("at", fields.get("at").cloned().unwrap_or(Value::Null));
        item.insert("lane", max(0.0, round(finite(fields.get("lane"), 0.0))));
        if truthy(fields.get("media")) {
            let mut it = Value::Obj(item);
            new_take(
                tx,
                &mut it,
                fields.get("media"),
                fields.get("mime"),
                fields.get("seconds"),
                fields.get("takeName"),
                now,
            );
            item = it.as_obj().cloned().unwrap_or_default();
        }
    } else {
        item.insert("text", text);
        if truthy(fields.get("media")) {
            item.insert("media", fields.get("media").cloned().unwrap_or_default());
            let mime = if truthy(fields.get("mime")) {
                fields.get("mime").cloned().unwrap_or_default()
            } else {
                s("")
            };
            item.insert("mime", mime);
        }
    }
    let item = Value::Obj(item);
    tx.push(List::Items, item.clone())?;
    tx.touch(now)?;
    Ok(item)
}

/// addTake on an item not yet in the song (makeItem's first take).
fn new_take(
    tx: &mut Tx,
    item: &mut Value,
    media: Option<&Value>,
    mime: Option<&Value>,
    seconds: Option<&Value>,
    name: Option<&Value>,
    now: f64,
) {
    let Some(o) = item.as_obj_mut() else { return };
    let n = arr(o.get("takes")).len();
    let take = take_of(tx, n, media, mime, seconds, name, now);
    if let Some(Value::Arr(a)) = o.get_mut("takes") {
        a.push(take.clone());
    }
    for (k, v) in choose_fields(&take) {
        o.insert(k, v);
    }
    o.insert("updated", now);
}

fn take_of(
    tx: &mut Tx,
    n: usize,
    media: Option<&Value>,
    mime: Option<&Value>,
    seconds: Option<&Value>,
    name: Option<&Value>,
    now: f64,
) -> Value {
    let name = tidy(name, 60);
    let mime = if truthy(mime) {
        mime.cloned().unwrap_or_default()
    } else {
        s("")
    };
    Value::Obj(obj![
        ("id", tx.new_id("t", now)),
        ("media", media.cloned().unwrap_or_default()),
        ("mime", mime),
        ("seconds", max(0.0, finite(seconds, 0.0))),
        (
            "name",
            if name.is_empty() {
                format!("Take {}", n + 1)
            } else {
                name
            }
        ),
        ("created", now),
    ])
}

/// chooseTake's fields: active, media, mime, seconds.
fn choose_fields(take: &Value) -> Vec<(String, Value)> {
    let g = |k: &str| take.get(k).cloned().unwrap_or_default();
    vec![
        ("active".into(), g("id")),
        ("media".into(), g("media")),
        ("mime".into(), g("mime")),
        ("seconds".into(), g("seconds")),
    ]
}

const PROTECTED: [&str; 6] = ["id", "room", "kind", "versions", "takes", "active"];

/// model.js updateItem: `changes` set (text goes to the chosen version), `unset` deleted.
pub fn update_item(
    tx: &mut Tx,
    id: &Value,
    changes: &Obj,
    unset: &[String],
    now: f64,
) -> Result<Value, Error> {
    let Some(i) = tx.find(id) else {
        return Ok(Value::Null);
    };
    for (k, v) in changes.iter() {
        if PROTECTED.contains(&k.as_str()) {
            continue;
        }
        if k == "text" && truthy(tx.item(i).get("versions")) {
            let active = tx.item(i).get("active").cloned();
            version_text(tx, i, active.as_ref(), Some(v))?;
            continue;
        }
        tx.item_put(i, k, v.clone())?;
    }
    for k in unset {
        if !PROTECTED.contains(&k.as_str()) {
            tx.item_del(i, k)?;
        }
    }
    tx.item_put(i, "updated", now)?;
    tx.touch(now)?;
    Ok(tx.item(i).clone())
}

/// setVersionText on the item at `i`.
fn version_text(
    tx: &mut Tx,
    i: usize,
    version: Option<&Value>,
    text: Option<&Value>,
) -> Result<Option<Value>, Error> {
    let vs = arr(tx.item(i).get("versions"));
    let Some(j) = vs
        .iter()
        .position(|x| x.get("id").cloned().as_ref() == version)
    else {
        return Ok(None);
    };
    let t = match text {
        None | Some(Value::Null) => String::new(),
        t => to_string(t),
    };
    tx.put(
        Root::Item(i),
        &["versions".into(), Seg::Idx(j)],
        "text",
        s(&t),
    )?;
    if tx.item(i).get("active") == vs[j].get("id") && tx.item(i).get("active").is_some() {
        tx.item_put(i, "text", t)?;
    }
    Ok(Some(
        tx.item(i)
            .get("versions")
            .and_then(|v| v.as_arr())
            .map(|a| a[j].clone())
            .unwrap_or_default(),
    ))
}

/// model.js removeItem. `places`: { [itemId]: { x, y } } where boxes hung on it stand now.
/// Returns the media ids it held.
pub fn remove_item(
    tx: &mut Tx,
    id: &Value,
    places: Option<&Obj>,
    now: f64,
) -> Result<Value, Error> {
    let Some(i) = tx.find(id) else {
        return Ok(Value::Arr(Vec::new()));
    };
    let item = tx.item(i).clone();
    let grew = |l: &Value| l.get("kind") == Some(&s("grew"));
    let parents: Vec<Value> = tx
        .song
        .links
        .iter()
        .filter(|l| grew(l) && l.get("to") == Some(id))
        .map(|l| l.get("from").cloned().unwrap_or_default())
        .collect();
    let children: Vec<Value> = tx
        .song
        .links
        .iter()
        .filter(|l| grew(l) && l.get("from") == Some(id))
        .map(|l| l.get("to").cloned().unwrap_or_default())
        .collect();
    tx.retain(List::Links, |l| {
        l.get("from") != Some(id) && l.get("to") != Some(id)
    })?;
    for p in &parents {
        for c in &children {
            link(tx, p, c, "grew", now)?;
        }
    }
    let memo_at = if item.get("kind") == Some(&s("memo")) {
        item.get("at").filter(|a| !a.is_null()).cloned()
    } else {
        None
    };
    for o in tx.in_room() {
        let Some(a) = tx.item(o).get("anchor").and_then(Value::as_obj).cloned() else {
            continue;
        };
        if a.get("to") != Some(id) {
            continue;
        }
        if let Some(at) = &memo_at {
            let mut na = a.clone();
            na.insert("to", s("ruler"));
            na.insert("t", js_add(at, a.get("t")));
            tx.item_put(o, "anchor", na)?;
        } else {
            let oid = tx
                .item(o)
                .get("id")
                .map(|v| to_string(Some(v)))
                .unwrap_or_default();
            let p = places
                .and_then(|p| p.get(&oid))
                .filter(|p| truthy(Some(p)))
                .cloned();
            tx.item_put(o, "anchor", Value::Null)?;
            if let Some(p) = p {
                tx.set(Root::Item(o), &[], "x", p.get("x").cloned())?;
                tx.set(Root::Item(o), &[], "y", p.get("y").cloned())?;
            }
        }
        tx.item_put(o, "updated", now)?;
    }
    tx.retain(List::Comments, |c| c.get("target") != Some(id))?;
    let i = tx.find(id).unwrap_or(i);
    tx.list_del(List::Items, i)?;
    tx.touch(now)?;
    let mut media: Vec<Value> = Vec::new();
    media.push(item.get("media").cloned().unwrap_or_default());
    for t in arr(item.get("takes")) {
        media.push(t.get("media").cloned().unwrap_or_default());
    }
    Ok(Value::Arr(
        media.into_iter().filter(|m| truthy(Some(m))).collect(),
    ))
}

/// `a + b` for two numbers (JavaScript's +; anything else as numbers).
fn js_add(a: &Value, b: Option<&Value>) -> Value {
    Value::Num(to_number(Some(a)) + to_number(b))
}

// ---- Takes ----

pub fn add_take(tx: &mut Tx, item_id: &Value, f: &Obj, now: f64) -> Result<Value, Error> {
    let Some(i) = tx.find(item_id) else {
        return Ok(Value::Null);
    };
    if tx.item(i).get("kind") != Some(&s("memo")) || !truthy(f.get("media")) {
        return Ok(Value::Null);
    }
    let n = arr(tx.item(i).get("takes")).len();
    let take = take_of(
        tx,
        n,
        f.get("media"),
        f.get("mime"),
        f.get("seconds"),
        f.get("name"),
        now,
    );
    tx.arr_ins(Root::Item(i), &["takes".into()], n, take.clone())?;
    for (k, v) in choose_fields(&take) {
        tx.item_put(i, &k, v)?;
    }
    tx.item_put(i, "updated", now)?;
    Ok(take)
}

pub fn choose_take(tx: &mut Tx, item_id: &Value, take: &Value) -> Result<Value, Error> {
    let Some(i) = tx.find(item_id) else {
        return Ok(Value::Null);
    };
    let Some(t) = arr(tx.item(i).get("takes"))
        .into_iter()
        .find(|t| t.get("id") == Some(take))
    else {
        return Ok(Value::Null);
    };
    for (k, v) in choose_fields(&t) {
        tx.item_put(i, &k, v)?;
    }
    Ok(t)
}

pub fn remove_take(tx: &mut Tx, item_id: &Value, take: &Value, now: f64) -> Result<Value, Error> {
    let Some(i) = tx.find(item_id) else {
        return Ok(Value::Null);
    };
    let takes = arr(tx.item(i).get("takes"));
    let Some(j) = takes.iter().position(|t| t.get("id") == Some(take)) else {
        return Ok(Value::Null);
    };
    tx.arr_del(Root::Item(i), &["takes".into()], j)?;
    tx.retain(List::Comments, |c| {
        !(c.get("target") == Some(item_id) && c.get("at").and_then(|a| a.get("take")) == Some(take))
    })?;
    if tx.item(i).get("active") == Some(take) {
        match arr(tx.item(i).get("takes")).last().cloned() {
            Some(next) => {
                for (k, v) in choose_fields(&next) {
                    tx.item_put(i, &k, v)?;
                }
            }
            None => {
                tx.item_put(i, "active", Value::Null)?;
                tx.item_del(i, "media")?;
                tx.item_del(i, "mime")?;
                tx.item_put(i, "seconds", 0.0)?;
            }
        }
    }
    tx.item_put(i, "updated", now)?;
    tx.touch(now)?;
    Ok(takes[j].get("media").cloned().unwrap_or_default())
}

// ---- Versions ----

pub fn set_version_text(
    tx: &mut Tx,
    item_id: &Value,
    version: &Value,
    text: Option<&Value>,
) -> Result<Value, Error> {
    let Some(i) = tx.find(item_id) else {
        return Ok(Value::Null);
    };
    Ok(version_text(tx, i, Some(version), text)?.unwrap_or_default())
}

pub fn add_version(
    tx: &mut Tx,
    item_id: &Value,
    text: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let Some(i) = tx.find(item_id) else {
        return Ok(Value::Null);
    };
    if !truthy(tx.item(i).get("versions")) {
        return Ok(Value::Null);
    }
    let id = tx.new_id("v", now);
    let mut v = obj![("id", id.as_str())];
    match text {
        None | Some(Value::Null) => {
            if let Some(t) = tx.item(i).get("text") {
                v.insert("text", t.clone());
            }
        }
        t => {
            v.insert("text", to_string(t));
        }
    }
    v.insert("created", now);
    let n = arr(tx.item(i).get("versions")).len();
    tx.arr_ins(
        Root::Item(i),
        &["versions".into()],
        n,
        Value::Obj(v.clone()),
    )?;
    choose_version_at(tx, i, &s(&id))?;
    tx.item_put(i, "updated", now)?;
    tx.touch(now)?;
    Ok(Value::Obj(v))
}

fn choose_version_at(tx: &mut Tx, i: usize, version: &Value) -> Result<Value, Error> {
    let Some(v) = arr(tx.item(i).get("versions"))
        .into_iter()
        .find(|x| x.get("id") == Some(version))
    else {
        return Ok(Value::Null);
    };
    tx.item_put(i, "active", version.clone())?;
    tx.set(Root::Item(i), &[], "text", v.get("text").cloned())?;
    Ok(v)
}

pub fn choose_version(tx: &mut Tx, item_id: &Value, version: &Value) -> Result<Value, Error> {
    let Some(i) = tx.find(item_id) else {
        return Ok(Value::Null);
    };
    choose_version_at(tx, i, version)
}

pub fn remove_version(
    tx: &mut Tx,
    item_id: &Value,
    version: &Value,
    now: f64,
) -> Result<Value, Error> {
    let Some(i) = tx.find(item_id) else {
        return Ok(Value::Bool(false));
    };
    let vs = arr(tx.item(i).get("versions"));
    if !truthy(tx.item(i).get("versions")) || vs.len() < 2 {
        return Ok(Value::Bool(false));
    }
    let Some(j) = vs.iter().position(|v| v.get("id") == Some(version)) else {
        return Ok(Value::Bool(false));
    };
    tx.arr_del(Root::Item(i), &["versions".into()], j)?;
    tx.retain(List::Comments, |c| {
        !(c.get("target") == Some(item_id)
            && c.get("at").and_then(|a| a.get("version")) == Some(version))
    })?;
    if tx.item(i).get("active") == Some(version) {
        let to = arr(tx.item(i).get("versions"))[j.saturating_sub(1)]
            .get("id")
            .cloned()
            .unwrap_or_default();
        choose_version_at(tx, i, &to)?;
    }
    tx.item_put(i, "updated", now)?;
    tx.touch(now)?;
    Ok(Value::Bool(true))
}

// ---- Anchors ----

/// model.js setAnchor: hangs a box on the ruler or a recording (null: frees it).
pub fn set_anchor(
    tx: &mut Tx,
    item_id: &Value,
    anchor: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let Some(i) = tx.find(item_id) else {
        return Ok(Value::Null);
    };
    if !tx.item(i).as_obj().is_some_and(|o| o.has("anchor")) {
        return Ok(Value::Null);
    }
    match anchor.filter(|a| truthy(Some(a))) {
        Some(a) => {
            let to = a.get("to").cloned().unwrap_or_default();
            if to != s("ruler") {
                let room = tx.item(i).get("room").cloned();
                let ok = tx.find(&to).map(|r| tx.item(r).clone()).is_some_and(|r| {
                    r.get("kind") == Some(&s("memo")) && r.get("room").cloned() == room
                });
                if !ok {
                    return Ok(Value::Null);
                }
            }
            let level = match a.get("level") {
                Some(l) => truthy(Some(l)),
                None => truthy(tx.item(i).get("anchor").and_then(|x| x.get("level"))),
            };
            let mut na = obj![
                ("to", to),
                ("t", max(0.0, finite(a.get("t"), 0.0))),
                ("dx", finite(a.get("dx"), 0.0)),
                ("dy", finite(a.get("dy"), -90.0)),
            ];
            if level {
                na.insert("level", true);
            }
            tx.item_put(i, "anchor", na)?;
        }
        None => tx.item_put(i, "anchor", Value::Null)?,
    }
    tx.item_put(i, "updated", now)?;
    tx.touch(now)?;
    Ok(tx.item(i).clone())
}

/// model.js shiftAfter. Returns how many moved.
pub fn shift_after(
    tx: &mut Tx,
    from: Option<&Value>,
    by: Option<&Value>,
    anchors: bool,
    markers: bool,
    recordings: bool,
    now: f64,
) -> Result<Value, Error> {
    let (Some(Value::Num(from)), Some(Value::Num(by))) = (from, by) else {
        return Ok(Value::Num(0.0));
    };
    let (from, by) = (*from, *by);
    if !from.is_finite() || !by.is_finite() || by == 0.0 {
        return Ok(Value::Num(0.0));
    }
    let mv = |t: f64| max(0.0, round((t + by) * 100.0) / 100.0);
    let mut n = 0;
    for i in tx.in_room() {
        let it = tx.item(i).clone();
        if anchors && it.get("anchor").and_then(|a| a.get("to")) == Some(&s("ruler")) {
            let t = to_number(it.get("anchor").and_then(|a| a.get("t")));
            if t >= from - 1e-6 {
                tx.put(Root::Item(i), &["anchor".into()], "t", Value::Num(mv(t)))?;
                n += 1;
            }
        }
        if recordings
            && it.get("kind") == Some(&s("memo"))
            && it.get("at").is_some_and(|a| !a.is_null())
        {
            let at = to_number(it.get("at"));
            if at >= from - 1e-6 {
                tx.item_put(i, "at", mv(at))?;
                n += 1;
            }
        }
    }
    if markers {
        let mut ms = arr(tx.room().get("markers"));
        for m in ms.iter_mut() {
            let t = to_number(m.get("t"));
            if t >= from - 1e-6 && t > 0.0 {
                if let Some(o) = m.as_obj_mut() {
                    o.insert("t", mv(t));
                }
                n += 1;
            }
        }
        sort_by_t(&mut ms);
        tx.room_put("markers", ms)?;
    }
    if n > 0 {
        tx.touch(now)?;
    }
    Ok(Value::Num(n as f64))
}

/// model.js snapToSections. `ids`: only these items. Returns how many moved.
pub fn snap_to_sections(
    tx: &mut Tx,
    ids: Option<&[Value]>,
    reach: f64,
    now: f64,
) -> Result<Value, Error> {
    let ms = arr(tx.room().get("markers"));
    if ms.is_empty() {
        return Ok(Value::Num(0.0));
    }
    let mut n = 0;
    for i in tx.in_room() {
        let it = tx.item(i).clone();
        if it.get("anchor").and_then(|a| a.get("to")) != Some(&s("ruler")) {
            continue;
        }
        if let Some(ids) = ids {
            if !it.get("id").is_some_and(|id| ids.contains(id)) {
                continue;
            }
        }
        let t = to_number(it.get("anchor").and_then(|a| a.get("t")));
        let mut near = &ms[0];
        for m in &ms[1..] {
            if (to_number(m.get("t")) - t).abs() < (to_number(near.get("t")) - t).abs() {
                near = m;
            }
        }
        let nt = to_number(near.get("t"));
        if (nt - t).abs() <= reach && nt != t {
            tx.put(
                Root::Item(i),
                &["anchor".into()],
                "t",
                near.get("t").cloned().unwrap_or_default(),
            )?;
            n += 1;
        }
    }
    if n > 0 {
        tx.touch(now)?;
    }
    Ok(Value::Num(n as f64))
}

// ---- Lineage ----

fn parents_of(song: &Song, id: &Value) -> Vec<Value> {
    song.links
        .iter()
        .filter(|l| l.get("kind") == Some(&s("grew")) && l.get("to") == Some(id))
        .map(|l| l.get("from").cloned().unwrap_or_default())
        .collect()
}

/// model.js ancestors (ids, by their keys).
fn ancestors(song: &Song, id: &Value) -> Vec<Value> {
    let mut seen: Vec<Value> = Vec::new();
    let mut stack = vec![id.clone()];
    while let Some(x) = stack.pop() {
        for p in parents_of(song, &x) {
            if !seen.contains(&p) {
                seen.push(p.clone());
                stack.push(p);
            }
        }
    }
    seen
}

/// model.js link: `to` grew out of `from`. The new link, or null.
pub fn link(tx: &mut Tx, from: &Value, to: &Value, kind: &str, now: f64) -> Result<Value, Error> {
    if from == to {
        return Ok(Value::Null);
    }
    if tx.song.links.iter().any(|l| {
        l.get("from") == Some(from) && l.get("to") == Some(to) && l.get("kind") == Some(&s(kind))
    }) {
        return Ok(Value::Null);
    }
    if kind == "grew" && ancestors(tx.song, from).contains(to) {
        return Ok(Value::Null);
    }
    let row = Value::Obj(obj![
        ("id", tx.new_id("l", now)),
        ("room", tx.song.room_id()),
        ("from", from.clone()),
        ("to", to.clone()),
        ("kind", kind)
    ]);
    tx.push(List::Links, row.clone())?;
    Ok(row)
}

/// model.js grow: a new item from `from`, linked as grown out of it.
pub fn grow(tx: &mut Tx, from: &Value, fields: &Obj, now: f64) -> Result<Value, Error> {
    let Some(i) = tx.find(from) else {
        return Ok(Value::Null);
    };
    let f = tx.item(i).clone();
    let at = |k: &str, d: f64| match f.get(k) {
        None | Some(Value::Null) => d,
        v => to_number(v),
    };
    let mut all = obj![("x", at("x", 200.0) + 40.0), ("y", at("y", 160.0) + 140.0)];
    for (k, v) in fields.iter() {
        all.insert(k.clone(), v.clone());
    }
    let item = make_item(tx, &all, now)?;
    let fid = f.get("id").cloned().unwrap_or_default();
    link(
        tx,
        &fid,
        item.get("id").unwrap_or(&Value::Null),
        "grew",
        now,
    )?;
    Ok(item)
}

// ---- Sections ----

pub fn add_marker(
    tx: &mut Tx,
    t: Option<&Value>,
    name: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let seconds = to_number(tx.room().get("ruler").and_then(|r| r.get("seconds")));
    let n = tidy(name, 40);
    let m = Value::Obj(obj![
        ("id", tx.new_id("k", now)),
        ("t", clamp(finite(t, 0.0), 0.0, seconds)),
        (
            "name",
            if n.is_empty() {
                "Section".to_string()
            } else {
                n
            }
        )
    ]);
    let mut ms = arr(tx.room().get("markers"));
    ms.push(m.clone());
    sort_by_t(&mut ms);
    tx.room_put("markers", ms)?;
    tx.touch(now)?;
    Ok(m)
}

pub fn update_marker(tx: &mut Tx, id: &Value, changes: &Obj, now: f64) -> Result<Value, Error> {
    let seconds = to_number(tx.room().get("ruler").and_then(|r| r.get("seconds")));
    let mut ms = arr(tx.room().get("markers"));
    let Some(j) = ms.iter().position(|m| m.get("id") == Some(id)) else {
        return Ok(Value::Null);
    };
    let Some(m) = ms[j].as_obj_mut() else {
        return Ok(Value::Null);
    };
    if changes.get("t").is_some_and(|v| !v.is_null()) {
        let t = clamp(
            finite(changes.get("t"), to_number(m.get("t"))),
            0.0,
            seconds,
        );
        m.insert("t", t);
    }
    if changes.get("name").is_some_and(|v| !v.is_null()) {
        let n = tidy(changes.get("name"), 40);
        if !n.is_empty() {
            m.insert("name", n);
        }
    }
    let out = Value::Obj(m.clone());
    sort_by_t(&mut ms);
    tx.room_put("markers", ms)?;
    tx.touch(now)?;
    Ok(out)
}

pub fn remove_marker(tx: &mut Tx, id: &Value, now: f64) -> Result<Value, Error> {
    let ms: Vec<Value> = arr(tx.room().get("markers"))
        .into_iter()
        .filter(|m| m.get("id") != Some(id))
        .collect();
    tx.room_put("markers", ms)?;
    let target = s(&format!("marker:{}", to_string(Some(id))));
    tx.retain(List::Comments, |c| c.get("target") != Some(&target))?;
    tx.touch(now)?;
    Ok(Value::Null)
}

// ---- Comments in layers ----

pub fn add_layer(tx: &mut Tx, name: Option<&Value>, now: f64) -> Result<Value, Error> {
    let n = arr(tx.room().get("layers")).len() + 1;
    let t = tidy(name, 40);
    let layer = Value::Obj(obj![
        ("id", tx.new_id("y", now)),
        ("name", if t.is_empty() { format!("Pass {n}") } else { t }),
        ("created", now)
    ]);
    tx.arr_ins(Root::Room, &["layers".into()], n - 1, layer.clone())?;
    tx.touch(now)?;
    Ok(layer)
}

/// model.js currentLayer.
fn current_layer(room: &Obj) -> Option<Value> {
    let layers = arr(room.get("layers"));
    let active = room.get("activeLayer");
    layers
        .iter()
        .find(|l| l.get("id") == active && active.is_some())
        .or(layers.last())
        .cloned()
}

pub fn set_active_layer(tx: &mut Tx, layer: &Value) -> Result<Value, Error> {
    if !arr(tx.room().get("layers"))
        .iter()
        .any(|l| l.get("id") == Some(layer))
    {
        return Ok(Value::Null);
    }
    tx.room_put("activeLayer", layer.clone())?;
    Ok(tx.song.room.clone())
}

pub fn rename_layer(
    tx: &mut Tx,
    layer: &Value,
    name: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let layers = arr(tx.room().get("layers"));
    let n = tidy(name, 40);
    let Some(j) = layers.iter().position(|l| l.get("id") == Some(layer)) else {
        return Ok(Value::Null);
    };
    if n.is_empty() {
        return Ok(Value::Null);
    }
    tx.put(Root::Room, &["layers".into(), Seg::Idx(j)], "name", s(&n))?;
    tx.touch(now)?;
    Ok(arr(tx.room().get("layers"))[j].clone())
}

fn valid_target(tx: &Tx, target: &Value) -> bool {
    if *target == s("room") || *target == s("ruler") {
        return true;
    }
    let ts = to_string(Some(target));
    if ts.starts_with("marker:")
        && arr(tx.room().get("markers"))
            .iter()
            .any(|m| s(&format!("marker:{}", to_string(m.get("id")))) == *target)
    {
        return true;
    }
    let room = tx.song.room_id();
    tx.song
        .items
        .iter()
        .any(|i| i.get("id") == Some(target) && i.get("room") == Some(&room))
}

fn finite_num(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Num(x)) if x.is_finite() => Some(*x),
        _ => None,
    }
}

/// model.js addComment: { target, at, text, by, x, y }. The comment, or null.
pub fn add_comment(tx: &mut Tx, f: &Obj, now: f64) -> Result<Value, Error> {
    let body = if truthy(f.get("text")) {
        trim(&to_string(f.get("text")))
    } else {
        String::new()
    };
    if body.is_empty() || !truthy(f.get("target")) {
        return Ok(Value::Null);
    }
    let layer = match current_layer(tx.room()) {
        Some(l) => l,
        None => add_layer(tx, None, now)?,
    };
    let at = match f.get("at") {
        Some(a) if truthy(Some(a)) => Value::Obj(spread(a)),
        _ => Value::Null,
    };
    let mut c = obj![
        ("id", tx.new_id("c", now)),
        ("room", tx.song.room_id()),
        ("target", f.get("target").cloned().unwrap_or_default()),
        ("at", at),
        ("layer", layer.get("id").cloned().unwrap_or_default()),
        ("text", slice16(&body, 4000)),
        ("by", f.get("by").cloned().unwrap_or(s(""))),
        ("created", now),
    ];
    if let (Some(x), Some(y)) = (finite_num(f.get("x")), finite_num(f.get("y"))) {
        c.insert("x", round(x));
        c.insert("y", round(y));
    }
    let c = Value::Obj(c);
    tx.push(List::Comments, c.clone())?;
    tx.touch(now)?;
    Ok(c)
}

/// model.js updateComment: { x, y, text, target, at, layer }.
pub fn update_comment(tx: &mut Tx, id: &Value, ch: &Obj, now: f64) -> Result<Value, Error> {
    let Some(j) = tx
        .song
        .comments
        .iter()
        .position(|c| c.get("id") == Some(id))
    else {
        return Ok(Value::Null);
    };
    let r = Root::Comment(j);
    if let (Some(x), Some(y)) = (finite_num(ch.get("x")), finite_num(ch.get("y"))) {
        tx.put(r, &[], "x", Value::Num(round(x)))?;
        tx.put(r, &[], "y", Value::Num(round(y)))?;
    }
    if let Some(t) = ch.get("text").filter(|v| !v.is_null()) {
        let t = trim(&to_string(Some(t)));
        if !t.is_empty() {
            tx.put(r, &[], "text", s(&slice16(&t, 4000)))?;
        }
    }
    if let Some(target) = ch.get("target").filter(|v| !v.is_null()) {
        if valid_target(tx, target) {
            tx.put(r, &[], "target", target.clone())?;
            let at = match ch.get("at") {
                Some(a) if truthy(Some(a)) => Value::Obj(spread(a)),
                _ => Value::Null,
            };
            tx.put(r, &[], "at", at)?;
        }
    }
    if let Some(layer) = ch.get("layer").filter(|v| truthy(Some(v))) {
        if arr(tx.room().get("layers"))
            .iter()
            .any(|l| l.get("id") == Some(layer))
        {
            tx.put(r, &[], "layer", layer.clone())?;
        }
    }
    tx.touch(now)?;
    Ok(tx.song.comments[j].clone())
}

pub fn remove_comment(tx: &mut Tx, id: &Value, now: f64) -> Result<Value, Error> {
    let found = tx
        .song
        .comments
        .iter()
        .find(|c| c.get("id") == Some(id))
        .cloned();
    tx.retain(List::Comments, |c| c.get("id") != Some(id))?;
    if found.is_some() {
        tx.touch(now)?;
    }
    Ok(found.unwrap_or_default())
}

pub fn remove_layer(tx: &mut Tx, layer: &Value, now: f64) -> Result<Value, Error> {
    let layers: Vec<Value> = arr(tx.room().get("layers"))
        .into_iter()
        .filter(|l| l.get("id") != Some(layer))
        .collect();
    tx.room_put("layers", layers)?;
    if tx.room().get("activeLayer") == Some(layer) {
        tx.del(Root::Room, &[], "activeLayer")?;
    }
    let room = tx.song.room_id();
    tx.retain(List::Comments, |c| {
        !(c.get("room") == Some(&room) && c.get("layer") == Some(layer))
    })?;
    tx.touch(now)?;
    Ok(Value::Null)
}
