//! What the browser holds (the page's browser.js `build`, `fillSong`, `fillPlugins`, places):
//! the categories in the page's order and ids (so a row's collections and tags carry over),
//! what each row loads ([`Item`]), and the rules of Contextual Browsing (contextual.js: what
//! fits a device's place).

use std::path::PathBuf;
use std::rc::Rc;

use ripple_bridge::PluginClass;
use ripple_song::json::Value;
use ripple_song::Song;

use super::index::{Node, Row, Tree};
use super::kit;
use crate::devices::spec;

/// What a row is, and what loading it does.
#[derive(Clone, Debug)]
pub enum Item {
    /// A category (a root).
    Cat,
    /// A folder (of presets, plug-ins, samples).
    Folder,
    /// A line of text (an empty folder says why).
    Note,
    /// A place: a folder of the computer (desktop), or the browser's own (Recordings, Dropped
    /// Files: no path).
    Place(Option<PathBuf>),
    /// An instrument (`setInstrument`).
    Instrument(String),
    /// An audio effect (or the Audio Effect Rack).
    Device(String),
    /// A MIDI effect (or the MIDI Effect Rack).
    MidiFx(String),
    /// A factory preset of a device: its kind and its index in the kind's card's presets.
    Preset(String, usize),
    /// A preset of the person's own (N7b: saved from a card, a file in the Presets folder).
    UserPreset(Rc<crate::devices::presets::UserPreset>),
    /// A VST3 plug-in found on this computer.
    Plugin(Rc<PluginClass>),
    /// A sample.
    Sample(Src),
    /// One of this song's clips.
    Clip { id: String, midi: bool },
    /// N7d: a MIDI clip of the person's own (User Clips; an audio one is a `Sample`).
    UserClip(Rc<super::userclips::UserClip>),
}

/// Where a sample's audio is.
#[derive(Clone, Debug, PartialEq)]
pub enum Src {
    /// A factory sound (kit.rs).
    Factory(&'static str),
    /// A file on this computer.
    File(PathBuf),
    /// A recording the song keeps (its media), and the item it is (Recordings).
    Media { media: String, item: Option<String> },
    /// The bytes of a file dropped on the browser (the browser build).
    Bytes(Rc<Vec<u8>>),
}

impl Item {
    /// Whether loading it does something.
    pub fn loadable(&self) -> bool {
        matches!(
            self,
            Item::Instrument(_)
                | Item::Device(_)
                | Item::MidiFx(_)
                | Item::Preset(..)
                | Item::UserPreset(_)
                | Item::Plugin(_)
                | Item::Sample(_)
                | Item::Clip { .. }
                | Item::UserClip(_)
        )
    }
    /// Whether it is heard when selected (with Preview on).
    pub fn previewable(&self) -> bool {
        matches!(self, Item::Sample(_) | Item::Clip { midi: false, .. })
    }
}

/// The audio files a place lists.
pub const AUDIO: [&str; 12] = [
    "wav", "wave", "aif", "aiff", "flac", "mp3", "ogg", "m4a", "opus", "webm", "aac", "mp4",
];

/// A file's name without its extension.
pub fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((s, e)) if (2..=4).contains(&e.len()) && !s.is_empty() => s,
        _ => name,
    }
}

/// Whether a file name is audio a place lists.
pub fn is_audio_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, e)| AUDIO.contains(&e.to_ascii_lowercase().as_str()))
}

fn note(t: &mut Tree, parent: &str, id: &str, text: &str) {
    t.add(Node::new(id, text, Item::Note, Some(parent)).unsearchable());
}

/// The kinds the registry has by role, in its order: (kind, name).
fn of_role(role: &str) -> Vec<(String, String)> {
    spec::kinds()
        .into_iter()
        .filter(|(_, r, _)| r == role)
        .map(|(k, _, _)| {
            let name = spec::kind_name(&k);
            (k, name)
        })
        .collect()
}

/// A device's factory presets under its row.
fn presets(t: &mut Tree, kind: &str, parent: &str, what: &str) {
    let s = spec::spec(kind);
    for (i, (name, _)) in s.presets.iter().enumerate() {
        t.add(
            Node::new(
                &format!("fpx-{kind}-{name}"),
                name,
                Item::Preset(kind.to_string(), i),
                Some(parent),
            )
            .tags(&format!("{} {what} preset", s.name)),
        );
    }
}

/// The browser's own content: the categories, every device and instrument with its factory
/// presets, the factory samples, the places the browser keeps. `native`: the desktop (VST3
/// plug-ins play there).
pub fn build(t: &mut Tree, native: bool) {
    t.add(
        Node::new("instruments", "Instruments", Item::Cat, None)
            .folder()
            .unsearchable(),
    );
    let data = ripple_bridge::registry::data();
    let mut insts: Vec<(&String, u16)> =
        data.instruments.iter().map(|(k, d)| (k, d.code)).collect();
    insts.sort_by_key(|(k, c)| (*c, (*k).clone()));
    for (k, _) in insts {
        if k == "sampler" || k == "drums" {
            continue;
        }
        let name = spec::kind_name(k);
        let id = format!("inst-{k}");
        t.add(
            Node::new(&id, &name, Item::Instrument(k.clone()), Some("instruments"))
                .folder()
                .tags("instrument"),
        );
    }
    t.add(
        Node::new(
            "inst-sampler",
            "Sampler",
            Item::Instrument("sampler".into()),
            Some("instruments"),
        )
        .folder()
        .tags("instrument"),
    );
    t.add(
        Node::new(
            "inst-drums",
            "Drum Rack",
            Item::Instrument("drums".into()),
            Some("instruments"),
        )
        .folder()
        .tags("instrument kit drums"),
    );
    t.add(
        Node::new(
            "inst-instrumentRack",
            "Instrument Rack",
            Item::Instrument("instrumentRack".into()),
            Some("instruments"),
        )
        .folder()
        .tags("instrument rack chains zones layers splits macros"),
    );
    t.add(
        Node::new(
            "inst-vst",
            "VST3 Instruments",
            Item::Folder,
            Some("instruments"),
        )
        .folder()
        .unsearchable(),
    );

    t.add(
        Node::new("fx", "Audio Effects", Item::Cat, None)
            .folder()
            .unsearchable(),
    );
    let mut audio = of_role("audio");
    audio.push(("rack".into(), "Audio Effect Rack".into()));
    for (k, name) in audio {
        let id = format!("dev-{k}");
        let tags = if k == "rack" {
            "audio effect rack chains macros"
        } else {
            "audio effect device"
        };
        t.add(
            Node::new(&id, &name, Item::Device(k.clone()), Some("fx"))
                .folder()
                .tags(tags),
        );
        presets(t, &k, &id, "effect");
    }
    t.add(
        Node::new("fx-vst", "VST3 Effects", Item::Folder, Some("fx"))
            .folder()
            .unsearchable(),
    );

    t.add(
        Node::new("midifx", "MIDI Effects", Item::Cat, None)
            .folder()
            .unsearchable(),
    );
    for (k, name) in of_role("midi") {
        let id = format!("mfx-{k}");
        t.add(
            Node::new(&id, &name, Item::MidiFx(k.clone()), Some("midifx"))
                .folder()
                .tags("midi effect device"),
        );
        presets(t, &k, &id, "midi effect");
    }
    t.add(
        Node::new(
            "mfx-midiRack",
            "MIDI Effect Rack",
            Item::MidiFx("midiRack".into()),
            Some("midifx"),
        )
        .folder()
        .tags("midi effect rack chains zones macros"),
    );

    t.add(
        Node::new("plugins", "Plug-ins", Item::Cat, None)
            .folder()
            .unsearchable(),
    );
    t.add(
        Node::new("plug-inst", "Instruments", Item::Folder, Some("plugins"))
            .folder()
            .unsearchable(),
    );
    t.add(
        Node::new("plug-fx", "Effects", Item::Folder, Some("plugins"))
            .folder()
            .unsearchable(),
    );
    if !native {
        for f in ["inst-vst", "fx-vst", "plug-inst", "plug-fx"] {
            note(
                t,
                f,
                &format!("{f}-note"),
                "VST3 plug-ins play in Ripple Workspace for Windows",
            );
        }
    }

    t.add(
        Node::new("clips", "Clips", Item::Cat, None)
            .folder()
            .unsearchable(),
    );
    t.add(Node::new("clips-song", "This Song", Item::Folder, Some("clips")).folder());
    t.add(Node::new("clips-user", "User Clips", Item::Folder, Some("clips")).folder());

    t.add(
        Node::new("samples", "Samples", Item::Cat, None)
            .folder()
            .unsearchable(),
    );
    t.add(Node::new("smp-drums", "Drum Hits", Item::Folder, Some("samples")).folder());
    for (k, name) in kit::SOUNDS {
        t.add(
            Node::new(
                &format!("smp-{k}"),
                name,
                Item::Sample(Src::Factory(k)),
                Some("smp-drums"),
            )
            .tags("drum one-shot"),
        );
    }
    t.add(Node::new("smp-loops", "Loops", Item::Folder, Some("samples")).folder());
    t.add(
        Node::new(
            "smp-beat",
            &format!("Ripple Beat {} bpm", kit::BEAT_BPM),
            Item::Sample(Src::Factory("beat")),
            Some("smp-loops"),
        )
        .tags("loop drums"),
    );

    // Places: the browser's own here (kept last); folders are added by `add_place`.
    let mut rec = Node::new("place-rec", "Recordings", Item::Place(None), None).folder();
    rec.fixed = true;
    t.add(rec);
    let mut dropped = Node::new("place-dropped", "Dropped Files", Item::Place(None), None).folder();
    dropped.fixed = true;
    t.add(dropped);
    note(
        t,
        "place-dropped",
        "dropped-note",
        "Drop audio files on the browser to browse them",
    );
}

/// A folder of this computer among the places (after the others, before the browser's own).
pub fn add_place(t: &mut Tree, path: &std::path::Path) -> Rc<str> {
    let text = path.to_string_lossy().to_string();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| text.clone());
    let id = format!("pn-{text}");
    t.add(
        Node::new(&id, &name, Item::Place(Some(path.to_path_buf())), None)
            .lazy()
            .hint(&text),
    );
    let fixed: Vec<Rc<str>> = t
        .roots
        .iter()
        .filter(|r| t.get(r).is_some_and(|n| n.fixed))
        .cloned()
        .collect();
    t.roots.retain(|r| !fixed.contains(r));
    t.roots.extend(fixed);
    id.into()
}

/// A folder's entries as listed (desktop): sub-folders first, then audio files, each by name.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
}

/// Fills a place's folder from its entries (read off the UI thread, or at once in tests).
pub fn fill(t: &mut Tree, id: &str, dir: &std::path::Path, entries: Result<Vec<Entry>, String>) {
    t.clear(id);
    if let Some(n) = t.get_mut(id) {
        n.lazy = false;
        n.children = Some(Vec::new());
    }
    let list = match entries {
        Ok(l) => l,
        Err(e) => {
            note(
                t,
                id,
                &format!("{id}#error"),
                &format!("Can't read it: {e}"),
            );
            return;
        }
    };
    let mut n = 0;
    for e in list {
        let path = dir.join(&e.name);
        let pid = format!("pn-{}", path.to_string_lossy());
        if e.dir {
            t.add(Node::new(&pid, &e.name, Item::Place(Some(path)), Some(id)).lazy());
        } else if is_audio_name(&e.name) {
            t.add(Node::new(
                &pid,
                stem(&e.name),
                Item::Sample(Src::File(path)),
                Some(id),
            ));
        } else {
            continue;
        }
        n += 1;
    }
    if n == 0 {
        note(t, id, &format!("{id}#empty"), "No audio files");
    }
}

/// Reads a folder of this computer (desktop): its folders and audio files, folders first, each
/// by name; hidden ones left out.
#[cfg(not(target_arch = "wasm32"))]
pub fn list_dir(dir: &std::path::Path) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let mut out: Vec<Entry> = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if dir || is_audio_name(&name) {
            out.push(Entry { name, dir });
        }
    }
    out.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

/// The person's own presets (N7b), each under its device's or instrument's row (browser.js
/// fillPresets), by name; the ones listed before are taken out first.
pub fn fill_user_presets(t: &mut Tree, list: &[Rc<crate::devices::presets::UserPreset>]) {
    let old: Vec<String> = t
        .all(None)
        .iter()
        .filter(|r| r.id.starts_with("up-"))
        .map(|r| r.id.to_string())
        .collect();
    for id in old {
        t.remove(&id);
    }
    for p in list {
        let parent = crate::devices::presets::folder_of(&p.kind);
        if t.get(&parent).is_none() {
            continue;
        }
        let id = user_preset_id(&p.path);
        t.add(
            Node::new(&id, &p.name, Item::UserPreset(p.clone()), Some(&parent))
                .tags(&format!("{} preset user", spec::kind_name(&p.kind))),
        );
    }
}

/// The person's clips (N7d: browser.js fillUserClips) under Clips › User Clips, by name; a
/// note when there are none.
pub fn fill_user_clips(t: &mut Tree, list: &[super::userclips::Saved]) {
    use super::userclips::Saved;
    t.clear("clips-user");
    for c in list {
        let id = super::userclips::row_id(c.path());
        let (item, tags) = match c {
            Saved::Midi(m) => (Item::UserClip(m.clone()), "midi clip user"),
            Saved::Audio { path, .. } => (Item::Sample(Src::File(path.clone())), "audio clip user"),
        };
        t.add(Node::new(&id, c.name(), item, Some("clips-user")).tags(tags));
    }
    if list.is_empty() {
        note(
            t,
            "clips-user",
            "uc-note",
            "Save a clip here from the palette (Ctrl+K)",
        );
    }
}

/// A user preset's row id (its file's).
pub fn user_preset_id(path: &std::path::Path) -> String {
    format!("up-{}", path.to_string_lossy())
}

/// The plug-ins found (desktop), under Plug-ins and in the VST3 folders of Instruments and
/// Audio Effects.
pub fn fill_plugins(t: &mut Tree, found: &[PluginClass]) {
    for f in ["inst-vst", "fx-vst", "plug-inst", "plug-fx"] {
        t.clear(f);
    }
    for p in found.iter().filter(|p| p.error.is_none()) {
        let rc = Rc::new(p.clone());
        let tags = format!("vst3 plug-in {} {}", p.vendor, p.categories);
        let (a, b) = if p.instrument {
            ("plug-inst", "inst-vst")
        } else {
            ("plug-fx", "fx-vst")
        };
        t.add(
            Node::new(
                &format!("pl-{}-{}", p.path, p.cid),
                &p.name,
                Item::Plugin(rc.clone()),
                Some(a),
            )
            .tags(&tags)
            .hint(&p.vendor),
        );
        t.add(
            Node::new(
                &format!("pl2-{}-{}", p.path, p.cid),
                &p.name,
                Item::Plugin(rc),
                Some(b),
            )
            .unsearchable()
            .hint(&p.vendor),
        );
    }
    for f in ["inst-vst", "fx-vst", "plug-inst", "plug-fx"] {
        if t.get(f)
            .and_then(|n| n.children.as_ref())
            .is_some_and(|c| c.is_empty())
        {
            note(t, f, &format!("{f}-none"), "None installed");
        }
    }
}

/// This song's clips (Clips › This Song, by track then time) and its recordings that aren't on
/// the time scale (Places › Recordings). The key says when they need filling again.
pub fn song_key(song: &Song) -> String {
    let ix = crate::arrange::clips::Index::of(song);
    let mut k = String::new();
    for l in &ix.lanes {
        for c in l {
            k.push_str(&c.id);
            k.push(':');
            k.push_str(&c.name);
            k.push(',');
        }
    }
    k.push('|');
    for (id, _, _) in binned(song) {
        k.push_str(&id);
        k.push(',');
    }
    k
}

/// The song's recordings not on the time scale: (item id, name, media).
fn binned(song: &Song) -> Vec<(String, String, String)> {
    let room = song.room_id();
    // N7d: the Bin's recordings (lite.js binOf: memos with no place, not thrown away).
    let bin: Vec<Value> = crate::recbin::bin_of(song)
        .into_iter()
        .map(|i| i.id)
        .collect();
    let mut out = Vec::new();
    for item in song.items() {
        if item.get("room") != Some(&room) || !item.get("id").is_some_and(|i| bin.contains(i)) {
            continue;
        }
        let Some(take) = active_take(item) else {
            continue;
        };
        let Some(media) = take.get("media").and_then(Value::as_str) else {
            continue;
        };
        let name = item
            .get("text")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| take.get("name").and_then(Value::as_str))
            .unwrap_or("Recording");
        let id = item.get("id").map(value_text).unwrap_or_default();
        out.push((id, name.to_string(), media.to_string()));
    }
    out
}

/// An item's take that plays (model.js activeTake: `active`, else the last).
pub fn active_take(item: &Value) -> Option<&Value> {
    let takes = item.get("takes").and_then(Value::as_arr)?;
    let want = item.get("active");
    want.and_then(|w| takes.iter().find(|t| t.get("id") == Some(w)))
        .or_else(|| takes.last())
}

/// A value as text (ids are strings or numbers).
pub fn value_text(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Num(n) if n.fract() == 0.0 => format!("{}", *n as i64),
        Value::Num(n) => n.to_string(),
        _ => String::new(),
    }
}

pub fn fill_song(t: &mut Tree, song: &Song) {
    t.clear("clips-song");
    let ix = crate::arrange::clips::Index::of(song);
    let mut any = false;
    for (lane, l) in ix.lanes.iter().enumerate() {
        for c in l {
            any = true;
            let midi = c.is_midi();
            t.add(
                Node::new(
                    &format!("sc-{}", c.id),
                    &c.name,
                    Item::Clip {
                        id: c.id.clone(),
                        midi,
                    },
                    Some("clips-song"),
                )
                .hint(&format!("Track {}", lane + 1))
                .tags(if midi { "midi clip" } else { "audio clip" }),
            );
        }
    }
    if !any {
        note(t, "clips-song", "sc-note", "No clips yet");
    }
    t.clear("place-rec");
    let b = binned(song);
    for (id, name, media) in &b {
        t.add(
            Node::new(
                &format!("rec-{id}"),
                name,
                Item::Sample(Src::Media {
                    media: media.clone(),
                    item: Some(id.clone()),
                }),
                Some("place-rec"),
            )
            .tags("recording"),
        );
    }
    if b.is_empty() {
        note(
            t,
            "place-rec",
            "rec-note",
            "Recordings from Flowstate that aren't on the time scale",
        );
    }
}

// ---- Contextual Browsing (contextual.js) ----

/// Where a kind goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Instrument,
    Midi,
    Audio,
    Sample,
}

/// The kind a device of `kind` stands for, by the registry's role.
pub fn side_of(kind: &str) -> Side {
    if ["instrumentRack", "drumRack", "drums"].contains(&kind) {
        return Side::Instrument;
    }
    if ripple_bridge::registry::data()
        .instruments
        .contains_key(kind)
    {
        return Side::Instrument;
    }
    match spec::kinds()
        .iter()
        .find(|(k, _, _)| k == kind)
        .map(|(_, r, _)| r.as_str())
    {
        Some("instrument") | Some("instrumentRack") => Side::Instrument,
        Some("midi") | Some("midiRack") => Side::Midi,
        _ => Side::Audio,
    }
}

/// A row's kind (the device or instrument it loads) and side.
pub fn row_kind(item: &Item) -> Option<String> {
    Some(match item {
        Item::Preset(k, _) | Item::Instrument(k) | Item::Device(k) | Item::MidiFx(k) => k.clone(),
        Item::UserPreset(p) => p.kind.clone(),
        Item::Plugin(_) => "plugin".into(),
        Item::Sample(_) => "sample".into(),
        _ => return None,
    })
}

pub fn row_side(item: &Item) -> Option<Side> {
    match item {
        Item::Plugin(p) => Some(if p.instrument {
            Side::Instrument
        } else {
            Side::Audio
        }),
        Item::Sample(_) => Some(Side::Sample),
        _ => row_kind(item).map(|k| side_of(&k)),
    }
}

/// The place Contextual Browsing (or hot-swap) loads into.
#[derive(Clone, Debug, PartialEq)]
pub struct Context {
    /// The track (a return: `RETURN_LANE + r`; the master: `MASTER_LANE`).
    pub lane: usize,
    /// The device to replace (None: an empty place at the chain's end).
    pub id: Option<String>,
    pub kind: Option<String>,
    pub side: Side,
    /// What the bar calls it.
    pub name: String,
    /// A return or the master: audio effects only.
    pub audio_only: bool,
}

/// How well an item fits: 0 its own kind (and its presets), 1 another of its side, 2 a plug-in
/// of its side, 3 a sample (for a Sampler); None: it doesn't.
pub fn fit(item: &Item, c: &Context) -> Option<i8> {
    let side = row_side(item)?;
    if side == Side::Sample {
        return (c.side == Side::Instrument && c.kind.as_deref() == Some("sampler")).then_some(3);
    }
    if side != c.side || (c.audio_only && side != Side::Audio) {
        return None;
    }
    let k = row_kind(item)?;
    if k == "plugin" {
        return Some(2);
    }
    Some(if Some(&k) == c.kind.as_ref() { 0 } else { 1 })
}

/// The rows of a context (from the browser's order): the best fits first, each kind's rows
/// together.
pub fn context_rows(t: &Tree, c: &Context) -> Vec<Row> {
    let mut out: Vec<(i8, usize, Row)> = Vec::new();
    for (i, r) in t.all(None).into_iter().enumerate() {
        let Some(n) = t.get(&r.id) else { continue };
        if n.unsearchable {
            continue;
        }
        let Some(rank) = fit(&n.item, c) else {
            continue;
        };
        let mut row = Row::hit(r.id);
        row.rank = rank;
        row.group = Some(format!("{rank}:{}", row_kind(&n.item).unwrap_or_default()).into());
        out.push((rank, i, row));
    }
    out.sort_by_key(|(r, i, _)| (*r, *i));
    out.into_iter().map(|(_, _, r)| r).collect()
}

/// ← → in a context's list: the first row of the next group (dir > 0), or of this one (of the
/// one before when already on its first row).
pub fn step_group(rows: &[Row], i: usize, dir: i32) -> usize {
    if rows.is_empty() {
        return 0;
    }
    let i = i.min(rows.len() - 1);
    let g = &rows[i].group;
    if dir > 0 {
        let mut j = i;
        while j < rows.len() && rows[j].group == *g {
            j += 1;
        }
        return if j < rows.len() { j } else { i };
    }
    let mut j = i;
    while j > 0 && rows[j - 1].group == *g {
        j -= 1;
    }
    if j < i || j == 0 {
        return j;
    }
    let prev = rows[j - 1].group.clone();
    while j > 0 && rows[j - 1].group == prev {
        j -= 1;
    }
    j
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Tree {
        ripple_bridge::registry::install();
        let mut t = Tree::default();
        build(&mut t, true);
        t
    }

    #[test]
    fn the_categories_are_the_pages_in_its_order() {
        let t = tree();
        let names: Vec<&str> = t
            .roots
            .iter()
            .map(|r| t.get(r).unwrap().name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "Instruments",
                "Audio Effects",
                "MIDI Effects",
                "Plug-ins",
                "Clips",
                "Samples",
                "Recordings",
                "Dropped Files"
            ]
        );
        assert!(t.get("dev-reverb").is_some(), "every audio effect");
        assert!(t.get("dev-rack").is_some());
        assert!(t.get("mfx-midiRack").is_some());
        assert!(t.get("inst-drums").is_some());
        assert!(t.get("smp-kick").is_some());
        assert_eq!(t.get("smp-beat").unwrap().name, "Ripple Beat 120 bpm");
    }

    #[test]
    fn a_place_lists_folders_and_audio_and_stays_before_the_browsers_own() {
        let mut t = tree();
        let id = add_place(&mut t, std::path::Path::new("/music/Samples"));
        assert_eq!(&**t.roots.last().unwrap(), "place-dropped");
        assert!(
            t.roots.iter().position(|r| *r == id)
                < t.roots.iter().position(|r| &**r == "place-rec")
        );
        let entries = vec![
            Entry {
                name: "Kicks".into(),
                dir: true,
            },
            Entry {
                name: "Bass 120.wav".into(),
                dir: false,
            },
            Entry {
                name: "notes.txt".into(),
                dir: false,
            },
        ];
        fill(
            &mut t,
            &id,
            std::path::Path::new("/music/Samples"),
            Ok(entries),
        );
        let kids: Vec<String> = t
            .all(Some(&id))
            .iter()
            .map(|r| t.get(&r.id).unwrap().name.clone())
            .collect();
        assert_eq!(kids, ["Kicks", "Bass 120"]);
        let kicks = t
            .get(&format!(
                "pn-{}",
                std::path::Path::new("/music/Samples")
                    .join("Kicks")
                    .to_string_lossy()
            ))
            .unwrap();
        assert!(kicks.lazy);
        fill(
            &mut t,
            &id,
            std::path::Path::new("/x"),
            Err("denied".into()),
        );
        assert_eq!(t.all(Some(&id)).len(), 1, "a note says why");
    }

    #[test]
    fn contextual_browsing_ranks_its_own_kind_first() {
        let t = tree();
        let c = Context {
            lane: 0,
            id: Some("d1".into()),
            kind: Some("reverb".into()),
            side: Side::Audio,
            name: "Reverb".into(),
            audio_only: false,
        };
        let rows = context_rows(&t, &c);
        assert_eq!(&*rows[0].id, "dev-reverb");
        assert!(rows.iter().all(|r| r.rank >= 0));
        assert!(
            !rows.iter().any(|r| r.id.starts_with("inst-")),
            "no instruments in an effect's place"
        );
        let next = step_group(&rows, 0, 1);
        assert_ne!(rows[next].group, rows[0].group);
        assert_eq!(step_group(&rows, next, -1), 0);
        let sampler = Context {
            kind: Some("sampler".into()),
            side: Side::Instrument,
            ..c
        };
        assert_eq!(fit(&Item::Sample(Src::Factory("kick")), &sampler), Some(3));
        assert_eq!(side_of("drumRack"), Side::Instrument);
        assert_eq!(side_of("midiArp"), Side::Midi);
    }

    #[test]
    fn names_and_audio() {
        assert_eq!(stem("Kick 1.wav"), "Kick 1");
        assert_eq!(stem("v1.0 mix"), "v1.0 mix");
        assert!(is_audio_name("a.WAV") && is_audio_name("b.aiff") && !is_audio_name("c.txt"));
    }
}
