//! Commands as JSON (what the page, and later Flowstate, send): `{ "cmd": "<name>", ... }`,
//! each one undo step. Names and arguments follow the JS functions they stand for; see
//! docs/song.md for the list. Optional on every command: `now` (ms; else the song's clock) and
//! `label` (the undo step's name).

use crate::format::APPS;
use crate::js::truthy;
use crate::json::{Obj, Value};
use crate::lite;
use crate::model;
use crate::song::{err, Error, List, Root, Seg, Song, Tx};

fn obj_arg<'a>(c: &'a Obj, k: &str) -> &'a Obj {
    static EMPTY: std::sync::OnceLock<Obj> = std::sync::OnceLock::new();
    c.get(k)
        .and_then(Value::as_obj)
        .unwrap_or_else(|| EMPTY.get_or_init(Obj::new))
}
fn val<'a>(c: &'a Obj, k: &str) -> &'a Value {
    static NULL: Value = Value::Null;
    c.get(k).unwrap_or(&NULL)
}
fn strings(c: &Obj, k: &str) -> Vec<String> {
    c.get(k)
        .and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}
fn flag(c: &Obj, k: &str, d: bool) -> bool {
    match c.get(k) {
        None => d,
        v => truthy(v),
    }
}

/// The undo step's name a command gets when it names none (the page's names where it has one).
pub fn label_of(cmd: &str) -> &str {
    if let Some(l) = crate::cmd::groove::label_of(cmd) {
        return l;
    }
    match cmd {
        "addClip" => "Add audio",
        "moveClip" => "Move clip",
        "trimClip" => "Trim clip",
        "fadeClip" => "Fade clip",
        "setWarp" => "Warp",
        "removeClip" => "Delete clip",
        "addMidiClip" => "Add MIDI clip",
        "updateMidi" => "Edit MIDI clip",
        "setTrackDelay" => "Track Delay",
        "makeItem" => "Add",
        "removeItem" => "Delete",
        "addMarker" => "Add section",
        "addComment" => "Comment",
        "setTrack" => "Track",
        "insertTrack" => "Insert track",
        "insertTracks" => "Insert tracks",
        "deleteTracks" => "Delete tracks",
        "moveTracks" => "Move tracks",
        "groupTracks" => "Group tracks",
        "ungroup" => "Ungroup",
        c => crate::cmd::clips::label(c)
            .or_else(|| crate::cmd::time::label(c))
            .or_else(|| crate::cmd::returns::label(c))
            .or_else(|| crate::cmd::freeze::label(c))
            .or_else(|| crate::cmd::rec::label(c))
            .or_else(|| crate::cmd::place::label(c))
            .or_else(|| crate::cmd::steps::label(c))
            .or_else(|| crate::cmd::mapping::label(c))
            .or_else(|| crate::cmd::room::label(c))
            .or_else(|| crate::cmd::view::label(c))
            .unwrap_or(c),
    }
}

/// Where a generic command points: "room", "files", or { item | link | comment: id }.
fn target(tx: &mut Tx, t: &Value) -> Result<Root, Error> {
    match t {
        Value::Str(s) if s == "room" => Ok(Root::Room),
        Value::Str(s) if s == "files" => Ok(Root::Files),
        Value::Obj(o) => {
            if let Some(id) = o.get("item") {
                return tx
                    .find(id)
                    .map(Root::Item)
                    .ok_or_else(|| Error("no such item".into()));
            }
            if let Some(id) = o.get("link") {
                return tx
                    .song
                    .links
                    .iter()
                    .position(|l| l.get("id") == Some(id))
                    .map(Root::Link)
                    .ok_or_else(|| Error("no such link".into()));
            }
            if let (Some(Value::Str(l)), Some(Value::Num(i))) = (o.get("list"), o.get("index")) {
                let i = *i as usize;
                let (root, n) = match l.as_str() {
                    "items" => (Root::Item(i), tx.song.items.len()),
                    "links" => (Root::Link(i), tx.song.links.len()),
                    "comments" => (Root::Comment(i), tx.song.comments.len()),
                    _ => return err("unknown list"),
                };
                return if i < n {
                    Ok(root)
                } else {
                    err("no such entry")
                };
            }
            if let Some(id) = o.get("comment") {
                return tx
                    .song
                    .comments
                    .iter()
                    .position(|l| l.get("id") == Some(id))
                    .map(Root::Comment)
                    .ok_or_else(|| Error("no such comment".into()));
            }
            err("unknown target")
        }
        _ => err("unknown target"),
    }
}

fn path(c: &Obj) -> Result<Vec<Seg>, Error> {
    let Some(Value::Arr(p)) = c.get("path") else {
        return err("path is a list");
    };
    p.iter()
        .map(|s| match s {
            Value::Str(k) => Ok(Seg::Key(k.clone())),
            Value::Num(i) if i.fract() == 0.0 && *i >= 0.0 => Ok(Seg::Idx(*i as usize)),
            _ => err("a path step is a key or an index"),
        })
        .collect()
}

/// `set`/`unset` at the end of a path: a key of an object or an entry of a list.
fn set_at(tx: &mut Tx, root: Root, p: &[Seg], value: Option<Value>) -> Result<(), Error> {
    let Some((last, head)) = p.split_last() else {
        return match value {
            Some(v @ Value::Obj(_)) => tx.set_root(root, v),
            Some(_) => err("an entry is an object"),
            None => err("can't unset a whole entry"),
        };
    };
    match (last, value) {
        (Seg::Key(k), v) => tx.set(root, head, k, v),
        (Seg::Idx(i), Some(v)) => tx.arr_set(root, head, *i, v),
        (Seg::Idx(i), None) => tx.arr_del(root, head, *i),
    }
}

/// Makes the song's lists and room what `c` says (each given), as few ops as it takes: the
/// page's way of handing over an edit made in JS (phase 2's bridge for edits not ported yet).
fn replace(tx: &mut Tx, c: &Obj) -> Result<(), Error> {
    if let Some(Value::Obj(new)) = c.get("room") {
        let old = tx.room().clone();
        if old.keys().eq(new.keys()) {
            for (k, v) in new.iter() {
                tx.put(Root::Room, &[], k, v.clone())?;
            }
        } else {
            tx.set_root(Root::Room, Value::Obj(new.clone()))?;
        }
    }
    for (k, list) in [
        ("items", List::Items),
        ("links", List::Links),
        ("comments", List::Comments),
    ] {
        let Some(Value::Arr(new)) = c.get(k) else {
            continue;
        };
        let old: Vec<Value> = match list {
            List::Items => tx.song.items.clone(),
            List::Links => tx.song.links.clone(),
            List::Comments => tx.song.comments.clone(),
        };
        let same_id = |a: &Value, b: &Value| a.get("id") == b.get("id");
        let mut p = 0;
        while p < old.len() && p < new.len() && same_id(&old[p], &new[p]) {
            p += 1;
        }
        let mut q = 0;
        while q < old.len() - p
            && q < new.len() - p
            && same_id(&old[old.len() - 1 - q], &new[new.len() - 1 - q])
        {
            q += 1;
        }
        let root = |i: usize| match list {
            List::Items => Root::Item(i),
            List::Links => Root::Link(i),
            List::Comments => Root::Comment(i),
        };
        for (i, v) in new.iter().enumerate().take(p) {
            if old[i] != *v {
                tx.set_root(root(i), v.clone())?;
            }
        }
        for _ in p..old.len() - q {
            tx.list_del(list, p)?;
        }
        for (j, v) in new[p..new.len() - q].iter().enumerate() {
            tx.list_ins(list, p + j, v.clone())?;
        }
        for k in 0..q {
            if old[old.len() - q + k] != new[new.len() - q + k] {
                tx.set_root(root(new.len() - q + k), new[new.len() - q + k].clone())?;
            }
        }
    }
    Ok(())
}

/// `apps.<app>.<key>` on the room or an item: an app's own data, which every other app keeps.
pub(crate) fn set_app(tx: &mut Tx, c: &Obj, value: Option<Value>) -> Result<(), Error> {
    let app = c.get("app").and_then(Value::as_str).unwrap_or("");
    if !APPS.contains(&app) {
        return err(format!("unknown app {app:?} (one of {APPS:?})"));
    }
    let key = c
        .get("key")
        .and_then(Value::as_str)
        .ok_or_else(|| Error("key is text".into()))?
        .to_string();
    let root = target(tx, c.get("target").unwrap_or(&Value::from("room")))?;
    let here = match root {
        Root::Room => tx.song.room.clone(),
        Root::Item(i) => tx.song.items[i].clone(),
        _ => return err("apps live on the room or an item"),
    };
    let apps = here.get("apps");
    if value.is_none()
        && apps
            .and_then(|a| a.get(app))
            .and_then(|a| a.get(&key))
            .is_none()
    {
        return Ok(());
    }
    match apps {
        None => tx.put(root, &[], "apps", Value::Obj(Obj::new()))?,
        Some(Value::Obj(_)) => {}
        Some(_) => return err("apps is not an object"),
    }
    match apps.and_then(|a| a.get(app)) {
        None => tx.put(root, &["apps".into()], app, Value::Obj(Obj::new()))?,
        Some(Value::Obj(_)) => {}
        Some(_) => return err("this app's data is not an object"),
    }
    tx.set(root, &["apps".into(), app.into()], &key, value)
}

/// Runs one command on a change under way.
pub fn exec(tx: &mut Tx, c: &Obj) -> Result<Value, Error> {
    let name = c
        .get("cmd")
        .and_then(Value::as_str)
        .ok_or_else(|| Error("cmd is missing".into()))?
        .to_string();
    let now = match c.get("now") {
        Some(Value::Num(t)) => *t,
        _ => tx.now(),
    };
    if let Some(v) = crate::cmd::groove::exec(tx, &name, c, now)? {
        return Ok(v);
    }
    let id = val(c, "id");
    let item = val(c, "item");
    // Tracks: mixer, routing, insert, move, delete, groups (tracks.rs).
    if let Some(r) = crate::tracks::exec(tx, &name, c, now) {
        return r;
    }
    Ok(match name.as_str() {
        // model.js
        "updateRoom" => model::update_room(tx, obj_arg(c, "changes"), &strings(c, "unset"), now)?,
        "addTag" => model::add_tag(tx, c.get("name"), c.get("color"), now)?,
        "removeTag" => model::remove_tag(tx, val(c, "tag"), now)?,
        "makeItem" => model::make_item(tx, obj_arg(c, "fields"), now)?,
        "updateItem" => {
            model::update_item(tx, id, obj_arg(c, "changes"), &strings(c, "unset"), now)?
        }
        "removeItem" => model::remove_item(tx, id, c.get("places").and_then(Value::as_obj), now)?,
        "addTake" => model::add_take(tx, item, c, now)?,
        "chooseTake" => model::choose_take(tx, item, val(c, "take"))?,
        "removeTake" => model::remove_take(tx, item, val(c, "take"), now)?,
        "setVersionText" => model::set_version_text(tx, item, val(c, "version"), c.get("text"))?,
        "addVersion" => model::add_version(tx, item, c.get("text"), now)?,
        "chooseVersion" => model::choose_version(tx, item, val(c, "version"))?,
        "removeVersion" => model::remove_version(tx, item, val(c, "version"), now)?,
        "setAnchor" => model::set_anchor(tx, item, c.get("anchor"), now)?,
        "shiftAfter" => model::shift_after(
            tx,
            c.get("from"),
            c.get("by"),
            flag(c, "anchors", true),
            flag(c, "markers", true),
            flag(c, "recordings", true),
            now,
        )?,
        "snapToSections" => {
            let ids = c.get("ids").and_then(Value::as_arr).map(|a| a.as_slice());
            let reach = c.get("reach").and_then(Value::as_f64).unwrap_or(4.0);
            model::snap_to_sections(tx, ids, reach, now)?
        }
        "link" => {
            let kind = c
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("grew")
                .to_string();
            model::link(tx, val(c, "from"), val(c, "to"), &kind, now)?
        }
        "grow" => model::grow(tx, val(c, "from"), obj_arg(c, "fields"), now)?,
        "addMarker" => model::add_marker(tx, c.get("t"), c.get("name"), now)?,
        "updateMarker" => model::update_marker(tx, id, obj_arg(c, "changes"), now)?,
        "removeMarker" => model::remove_marker(tx, id, now)?,
        "addLayer" => model::add_layer(tx, c.get("name"), now)?,
        "setActiveLayer" => model::set_active_layer(tx, val(c, "layer"))?,
        "renameLayer" => model::rename_layer(tx, val(c, "layer"), c.get("name"), now)?,
        "removeLayer" => model::remove_layer(tx, val(c, "layer"), now)?,
        "addComment" => model::add_comment(tx, c, now)?,
        "updateComment" => model::update_comment(tx, id, obj_arg(c, "changes"), now)?,
        "removeComment" => model::remove_comment(tx, id, now)?,
        // lite.js
        "addClip" => lite::add_clip(tx, c, c.get("warp").and_then(Value::as_obj), now)?,
        "moveClip" => lite::move_clip(tx, id, c.get("at"), c.get("lane"), now)?,
        "trimClip" => lite::trim_clip(tx, id, c.get("start"), c.get("end"), now)?,
        "fadeClip" => lite::fade_clip(tx, id, c.get("fadeIn"), c.get("fadeOut"), now)?,
        "setWarp" => lite::set_warp(tx, id, obj_arg(c, "changes"), now)?,
        "removeClip" => lite::remove_clip(tx, id, now)?,
        "addMidiClip" => lite::add_midi_clip(tx, c, now)?,
        "updateMidi" => lite::update_midi(tx, id, obj_arg(c, "changes"), now)?,
        "setTrackDelay" => crate::cmd::trackdelay::set_track_delay(tx, c, now)?,
        // M29: the song's time (time.rs), Session View (session.rs), automation (automation.rs).
        n if crate::time::NAMES.contains(&n) => crate::time::exec(tx, n, c, now)?,
        n if crate::session::NAMES.contains(&n) => crate::session::exec(tx, n, c, now)?,
        n if crate::automation::NAMES.contains(&n) => crate::automation::exec(tx, n, c, now)?,
        // M30: returns and the master (cmd/returns.rs), freeze and flatten (cmd/freeze.rs).
        n if crate::cmd::returns::NAMES.contains(&n) => crate::cmd::returns::exec(tx, n, c, now)?,
        n if crate::cmd::freeze::NAMES.contains(&n) => crate::cmd::freeze::exec(tx, n, c, now)?,
        n if crate::cmd::rec::NAMES.contains(&n) => crate::cmd::rec::exec(tx, n, c, now)?,
        // M31: MIDI mappings, controllers' values, the old fixed devices' fields (cmd/mapping.rs);
        // the draft, render matrix, ARA archives, Restore version, Custom Layouts (cmd/room.rs).
        n if crate::cmd::mapping::NAMES.contains(&n) => crate::cmd::mapping::exec(tx, n, c, now)?,
        n if crate::cmd::room::NAMES.contains(&n) => crate::cmd::room::exec(tx, n, c, now)?,
        // 21 Dec: the song's own view (cmd/view.rs): return tracks hidden.
        n if crate::cmd::view::NAMES.contains(&n) => crate::cmd::view::exec(tx, n, c, now)?,
        // Generic, exact edits.
        "set" | "unset" => {
            let root = target(tx, val(c, "target"))?;
            let p = path(c)?;
            let v = if name == "set" {
                Some(
                    c.get("value")
                        .cloned()
                        .ok_or_else(|| Error("value is missing".into()))?,
                )
            } else {
                None
            };
            set_at(tx, root, &p, v)?;
            Value::Null
        }
        "insert" | "remove" => {
            let root = target(tx, val(c, "target"))?;
            let p = path(c)?;
            let i = c
                .get("index")
                .and_then(Value::as_f64)
                .filter(|i| i.fract() == 0.0 && *i >= 0.0)
                .ok_or_else(|| Error("index is a whole number".into()))?
                as usize;
            if name == "insert" {
                tx.arr_ins(root, &p, i, c.get("value").cloned().unwrap_or_default())?;
            } else {
                tx.arr_del(root, &p, i)?;
            }
            Value::Null
        }
        "setApp" => {
            set_app(tx, c, Some(c.get("value").cloned().unwrap_or_default()))?;
            Value::Null
        }
        "unsetApp" => {
            set_app(tx, c, None)?;
            Value::Null
        }
        "setFile" => {
            let k = c
                .get("media")
                .and_then(Value::as_str)
                .ok_or_else(|| Error("media is text".into()))?;
            tx.set(Root::Files, &[], k, c.get("file").cloned())?;
            Value::Null
        }
        "splice" => {
            let list = match c.get("list").and_then(Value::as_str) {
                Some("items") => List::Items,
                Some("links") => List::Links,
                Some("comments") => List::Comments,
                _ => return err("list is items, links or comments"),
            };
            let n = |k: &str| {
                c.get(k)
                    .and_then(Value::as_f64)
                    .filter(|i| i.fract() == 0.0 && *i >= 0.0)
                    .map(|i| i as usize)
            };
            let index = n("index").ok_or_else(|| Error("index is a whole number".into()))?;
            for _ in 0..n("remove").unwrap_or(0) {
                tx.list_del(list, index)?;
            }
            if let Some(Value::Arr(new)) = c.get("insert") {
                for (j, v) in new.iter().enumerate() {
                    if !matches!(v, Value::Obj(_)) {
                        return err("an entry is an object");
                    }
                    tx.list_ins(list, index + j, v.clone())?;
                }
            }
            Value::Null
        }
        "replace" => {
            replace(tx, c)?;
            Value::Null
        }
        "batch" => {
            let mut out = Vec::new();
            for sub in c
                .get("cmds")
                .and_then(Value::as_arr)
                .cloned()
                .unwrap_or_default()
            {
                let Value::Obj(sub) = sub else {
                    return err("a batch holds commands");
                };
                out.push(exec(tx, &sub)?);
            }
            Value::Arr(out)
        }
        // Device chains (devices/: M29 songdevices).
        d if crate::devices::is_command(d) => crate::devices::exec(tx, d, c, now)?,
        other => {
            if let Some(r) = crate::cmd::clips::exec(tx, other, c, now) {
                return r;
            }
            if let Some(r) = crate::cmd::time::exec(tx, other, c, now) {
                return r;
            }
            // M30 songimport: stems, bounces, MIDI files, Convert to MIDI, the surface's steps.
            if let Some(r) = crate::cmd::place::exec(tx, other, c, now) {
                return r;
            }
            if let Some(r) = crate::cmd::steps::exec(tx, other, c, now) {
                return r;
            }
            return err(format!("unknown command {other:?}"));
        }
    })
}

impl Song {
    /// Runs a command (`{ "cmd": ..., ... }`) as one undo step; returns what it returns. A
    /// command that fails changes nothing.
    pub fn apply(&mut self, cmd: &Value) -> Result<Value, Error> {
        let Value::Obj(c) = cmd else {
            return err("a command is an object");
        };
        let name = c
            .get("cmd")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let label = c
            .get("label")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| label_of(&name).to_string());
        self.edit(&label, |tx| exec(tx, c))
    }

    /// [`Song::apply`] from JSON text.
    pub fn apply_json(&mut self, text: &str) -> Result<Value, Error> {
        let v = crate::json::parse(text).map_err(|e| Error(format!("not JSON: {e}")))?;
        self.apply(&v)
    }
}

impl Song {
    /// Reads part of the song: `{ "target": "room" | "files" | { item | link | comment: id },
    /// "path": [...] }` (path optional). None where there is nothing.
    pub fn read(&mut self, q: &Value) -> Result<Option<Value>, Error> {
        let Value::Obj(q) = q else {
            return err("a query is an object");
        };
        // A question a family answers (`ask`: cmd/place.rs).
        if q.has("ask") {
            return match crate::cmd::place::ask(self, q) {
                Some(r) => r.map(Some),
                None => err(format!("unknown question {:?}", q.get("ask"))),
            };
        }
        let p = if q.has("path") { path(q)? } else { Vec::new() };
        let t = q.get("target").cloned().unwrap_or(Value::from("room"));
        let mut v = match &t {
            Value::Str(s) if s == "items" => Some(Value::Arr(self.items.clone())),
            Value::Str(s) if s == "links" => Some(Value::Arr(self.links.clone())),
            Value::Str(s) if s == "comments" => Some(Value::Arr(self.comments.clone())),
            _ => {
                let root = self.edit("", |tx| target(tx, &t))?;
                Some(match root {
                    Root::Room => self.room.clone(),
                    Root::Files => self.files.clone(),
                    Root::Item(i) => self.items[i].clone(),
                    Root::Link(i) => self.links[i].clone(),
                    Root::Comment(i) => self.comments[i].clone(),
                    Root::Head => Value::Obj(self.head.clone()),
                })
            }
        };
        for s in &p {
            v = match (s, v) {
                (Seg::Key(k), Some(Value::Obj(o))) => o.get(k).cloned(),
                (Seg::Idx(i), Some(Value::Arr(a))) => a.get(*i).cloned(),
                _ => None,
            };
        }
        Ok(v)
    }
}
