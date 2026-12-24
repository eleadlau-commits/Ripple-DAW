//! The browser (N5; the page's browser.js): a sidebar on the left (Ctrl+Alt+B) with the
//! categories (Instruments with the Drum Rack and the Instrument Rack, Audio Effects, MIDI
//! Effects, Plug-ins, Clips, Samples), the places (Recordings, Dropped Files and, on the
//! desktop, folders of your own) and the Collections; search over everything as you type
//! (Ctrl+F; `#tag` finds your tags), ranked by the page's rules (`index.rs`); a preview of the
//! selected sample (on the engine's cue bus, through ripple-bridge); loading by Enter, a
//! double-click or a drag onto a track's head or lane, the empty space under the tracks (a new
//! track), the device panel (its chain, a rack's chain, a Drum Rack's pad). Hot-swap (a device
//! card's ⇄): the browser shows what fits the device's place (Contextual Browsing's rules) and
//! Enter loads the row in its place.
//!
//! - `index.rs` the tree, the rows that show, the arrow keys, search and its ranking, the
//!   virtual list's window (browser-index.js);
//! - `content.rs` what the browser holds and the Contextual Browsing rules (contextual.js);
//! - `load.rs` what loading a row onto each target does, as ripple-song commands (one step);
//! - `tags.rs` collections and tags (tags.js), remembered on this computer;
//! - `kit.rs` the factory sounds (kit.js);
//! - `view.rs` drawing it and its keys.
//!
//! Every song edit is a ripple-song command; the browser's own state (its width, whether it
//! shows, the places, the collections and tags, Preview's volume) is this computer's
//! (`Prefs`).

#[cfg(not(target_arch = "wasm32"))]
pub mod bench;
pub mod content;
pub mod contextual;
pub mod index;
pub mod kit;
pub mod load;
pub mod mine;
pub mod save;
pub mod similar;
pub mod sounds;
pub mod swap;
pub mod sync;
pub mod tags;
pub mod userclips;
pub mod view;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use ripple_song::json::Value;

use crate::prefs::Prefs;
use content::{Context, Item, Src};
use index::{Id, Index, Row, Tree};
pub use load::Target;
use tags::Mark;

/// The commands the browser runs.
pub const USABLE: [&str; 2] = ["browser", "browser-search"];

/// The width it opens at, and its limits (panesize.js).
pub const DEFAULT_W: f32 = 344.0;
pub const MIN_W: f32 = 240.0;
pub const MAX_W: f32 = 900.0;
/// What the window beside it always keeps.
pub const KEEP_W: f32 = 560.0;
/// A row's height.
pub const ROW_H: f32 = 22.0;
/// The categories' column.
pub const CATS_W: f32 = 112.0;
/// Entries of the places listed in the background for search.
pub const MAX_SCAN: usize = 20_000;
/// Hits a search lists.
pub const LIMIT: usize = 2000;

/// The width that fits a window `screen` points wide (panesize.js clampWidth).
pub fn clamp_width(w: f32, screen: f32) -> f32 {
    let max = MIN_W.max(MAX_W.min(screen - KEEP_W));
    w.clamp(MIN_W, max).round()
}

/// What the browser asks the Workspace to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Load row `id` (None: where Enter loads it: the selected track, the chain shown, the
    /// device hot-swapped).
    Load(Id, Option<Target>),
    /// A row was dragged out of the browser and let go at a point of the window.
    Drop(Id, egui::Pos2),
    /// Preview row `id` (None: stop).
    Preview(Option<Id>),
    Status(String),
    /// Add a folder of this computer to Places (the system's folder picker).
    AddFolder,
    /// N7d: Show Similar on row `id`.
    Similar(Id),
    /// N7f: rename row `id` (one of your own) to the name typed.
    Rename(Id, String),
    /// N7f: delete row `id` (one of your own) from your library (asked first).
    Delete(Id),
}

/// A drag of a row out of the browser (egui's drag-and-drop payload).
#[derive(Clone, Debug)]
pub struct Dragged(pub String);

/// The browser's state.
pub struct Browser {
    pub open: bool,
    pub width: f32,
    pub tree: Tree,
    built: bool,
    /// The desktop (plug-ins, places).
    pub native: bool,
    pub folders_open: HashSet<Id>,
    /// The category (or place) shown.
    pub top: Id,
    pub query: String,
    /// The query the rows were made for, and the search's hits before the limit (a longer
    /// query narrows them: typing searches fewer each key).
    searched: Option<(String, Vec<u32>)>,
    pub rows: Vec<Row>,
    rows_dirty: bool,
    index: Option<Index>,
    pub sel: usize,
    pub scroll: f32,
    pub scroll_to: Option<f32>,
    pub list_h: f32,
    /// The search field takes the keyboard next frame.
    pub focus_search: bool,
    /// The list has the keyboard (a press in it; a press elsewhere takes it away).
    pub has_keys: bool,
    pub preview_on: bool,
    pub volume: f32,
    /// N7d: Sync: a loop previews at the song's tempo, on the next beat while it plays.
    pub sync: bool,
    /// A synced preview waiting for its beat: the sound, the playhead frame it starts at, the row.
    pub(crate) pending: Option<(ripple_bridge::Audio, f64, Id)>,
    /// The tempo found in each previewed sound (by row), and the last sound synced (row,
    /// speed, the stretched sound).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) tempos: std::collections::HashMap<String, Option<f32>>,
    pub(crate) synced: Option<(String, f64, ripple_bridge::Audio)>,
    /// N7d Show Similar: what the rows are like (its name) and the rows, best first.
    pub similar: Option<(String, Vec<Id>)>,
    /// N7d: the sound type or form the rows are narrowed to (similar.js soundTags).
    pub sound_filter: Option<String>,
    /// The sounds heard so far: row → its features and the tags they earn.
    pub(crate) heard: std::collections::HashMap<String, std::rc::Rc<similar::Features>>,
    /// N7f: Swap to similar's swappings, by card.
    pub(crate) swaps: swap::Swaps,
    /// The listed sounds want hearing (a sound filter was picked).
    pub analyse_wanted: bool,
    /// The sound types' chips are shown.
    pub sounds_open: bool,
    /// What the preview plays.
    pub previewing: Option<Id>,
    /// Hot-swap: the place Enter loads into, and the bar's text.
    pub hot: Option<Context>,
    /// A collection shown (1..7) in place of a category.
    pub collection: Option<u8>,
    /// The tag bar's tag: only rows with it show.
    pub tag_filter: Option<String>,
    pub marks: BTreeMap<String, Mark>,
    pub places: Vec<PathBuf>,
    song_key: String,
    song_seen: Option<u64>,
    plugins_read: bool,
    /// N7b: the person's presets were listed (built again: listed again).
    user_presets_read: bool,
    /// N7d: the person's clips were listed (built again: listed again).
    user_clips_read: bool,
    /// N7d: the User Clips folder on this computer.
    pub clips_dir: Option<PathBuf>,
    /// Files dropped on the browser (this session).
    dropped: usize,
    /// A row's menu: the row and where.
    pub menu: Option<(Id, crate::arrange::menus::Menu)>,
    /// A tag being typed for a row.
    pub tagging: Option<(Id, String)>,
    /// N7f: a row of your own being renamed (its name as typed), or asked about deleting.
    pub renaming: Option<(Id, String)>,
    pub deleting: Option<Id>,
    /// A row being dragged out.
    pub dragging: Option<Id>,
    /// Something to remember changed.
    pub prefs_changed: bool,
    /// The panel's rect last frame (drops inside it aren't loads).
    pub rect: egui::Rect,
    resize_from: Option<f32>,
}

impl Default for Browser {
    fn default() -> Self {
        Browser {
            open: false,
            width: DEFAULT_W,
            tree: Tree::default(),
            built: false,
            native: cfg!(not(target_arch = "wasm32")),
            folders_open: HashSet::new(),
            top: "instruments".into(),
            query: String::new(),
            searched: None,
            rows: Vec::new(),
            rows_dirty: true,
            index: None,
            sel: 0,
            scroll: 0.0,
            scroll_to: None,
            list_h: 600.0,
            focus_search: false,
            has_keys: false,
            preview_on: true,
            volume: 0.7,
            sync: true,
            pending: None,
            tempos: std::collections::HashMap::new(),
            synced: None,
            similar: None,
            sound_filter: None,
            heard: std::collections::HashMap::new(),
            analyse_wanted: false,
            swaps: Default::default(),
            sounds_open: false,
            previewing: None,
            hot: None,
            collection: None,
            tag_filter: None,
            marks: BTreeMap::new(),
            places: Vec::new(),
            song_key: String::new(),
            song_seen: None,
            plugins_read: false,
            user_presets_read: false,
            user_clips_read: false,
            clips_dir: userclips::default_dir(),
            dropped: 0,
            menu: None,
            tagging: None,
            renaming: None,
            deleting: None,
            dragging: None,
            prefs_changed: false,
            rect: egui::Rect::NOTHING,
            resize_from: None,
        }
    }
}

impl Browser {
    /// As this computer left it (shown, width, places, collections and tags, volume).
    pub fn from_prefs(p: &Prefs) -> Browser {
        let mut b = Browser {
            open: p.flag("browser.open").unwrap_or(false),
            width: p.num("browser.width").map_or(DEFAULT_W, |w| w as f32),
            preview_on: p.flag("browser.preview").unwrap_or(true),
            sync: p.flag("browser.sync").unwrap_or(true),
            volume: p
                .num("browser.volume")
                .map_or(0.7, |v| v as f32)
                .clamp(0.0, 1.0),
            marks: tags::from_value(p.value("browser.marks")),
            ..Browser::default()
        };
        if b.native {
            b.places = p
                .strings("browser.places")
                .into_iter()
                .map(PathBuf::from)
                .collect();
        }
        b
    }

    /// Keeps what changed.
    pub fn keep(&mut self, p: &mut Prefs) {
        if !std::mem::take(&mut self.prefs_changed) {
            return;
        }
        p.set("browser.open", Some(Value::Bool(self.open)));
        p.set("browser.width", Some(Value::Num(self.width as f64)));
        p.set("browser.preview", Some(Value::Bool(self.preview_on)));
        p.set("browser.sync", Some(Value::Bool(self.sync)));
        p.set("browser.volume", Some(Value::Num(self.volume as f64)));
        p.set("browser.marks", Some(tags::to_value(&self.marks)));
        p.set(
            "browser.places",
            Some(Value::Arr(
                self.places
                    .iter()
                    .map(|x| Value::Str(x.to_string_lossy().to_string()))
                    .collect(),
            )),
        );
    }

    /// Builds the tree the first time it's needed.
    pub fn ensure_built(&mut self) {
        if self.built {
            return;
        }
        self.built = true;
        self.song_seen = None;
        content::build(&mut self.tree, self.native);
        for p in self.places.clone() {
            content::add_place(&mut self.tree, &p);
        }
        self.dirty();
    }

    /// The rows (and the index) need making again.
    pub fn dirty(&mut self) {
        self.rows_dirty = true;
        self.index = None;
        self.searched = None;
    }

    /// Shows or hides it.
    pub fn set_open(&mut self, on: bool) {
        if on == self.open {
            return;
        }
        self.open = on;
        self.prefs_changed = true;
        if !on {
            self.has_keys = false;
            self.hot = None;
            self.menu = None;
            self.tagging = None;
        } else {
            self.ensure_built();
            self.rows_dirty = true;
        }
    }

    /// Another song is open: its clips are read again (the mirror's version starts over).
    pub fn song_loaded(&mut self) {
        self.song_seen = None;
    }

    /// The song's clips and recordings, read again when they changed (while it shows; the
    /// mirror's `version` says when to look).
    pub fn follow_song(&mut self, song: &ripple_song::Song, version: u64) {
        if self.song_seen == Some(version) {
            return;
        }
        self.song_seen = Some(version);
        let k = content::song_key(song);
        if k != self.song_key {
            self.song_key = k;
            content::fill_song(&mut self.tree, song);
            self.dirty();
        }
    }

    /// The plug-ins found (read once, the desktop).
    pub fn needs_plugins(&self) -> bool {
        self.native && !self.plugins_read
    }
    pub fn set_plugins(&mut self, found: &[ripple_bridge::PluginClass]) {
        self.plugins_read = true;
        content::fill_plugins(&mut self.tree, found);
        self.dirty();
    }

    /// The person's presets need listing (once the tree is built).
    pub fn needs_user_presets(&self) -> bool {
        self.built && !self.user_presets_read
    }
    pub fn set_user_presets(&mut self, list: &[std::rc::Rc<crate::devices::presets::UserPreset>]) {
        self.user_presets_read = true;
        content::fill_user_presets(&mut self.tree, list);
        self.dirty();
    }

    /// The person's clips need listing (once the tree is built).
    pub fn needs_user_clips(&self) -> bool {
        self.built && !self.user_clips_read
    }
    /// Lists the User Clips folder again (after a save, `show`: the row shown).
    pub fn read_user_clips(&mut self, show: Option<&std::path::Path>) {
        self.user_clips_read = true;
        let list = userclips::list(self.clips_dir.as_deref());
        content::fill_user_clips(&mut self.tree, &list);
        self.dirty();
        if let Some(p) = show {
            self.set_open(true);
            self.show(&userclips::row_id(p));
        }
    }

    pub fn node(&self, id: &str) -> Option<&index::Node> {
        self.tree.get(id)
    }

    /// The selected row's node.
    pub fn selected(&self) -> Option<&index::Node> {
        self.rows.get(self.sel).and_then(|r| self.tree.get(&r.id))
    }

    /// A row's mark key (its id).
    pub fn mark(&self, id: &str) -> Option<&Mark> {
        self.marks.get(id)
    }

    // ---- Places ----

    /// Adds a folder of this computer to Places (desktop) and shows it.
    pub fn add_place(&mut self, path: PathBuf) -> Id {
        self.ensure_built();
        if !self.places.contains(&path) {
            self.places.push(path.clone());
            self.prefs_changed = true;
        }
        let id = content::add_place(&mut self.tree, &path);
        self.fill(&id);
        self.top = id.clone();
        self.collection = None;
        self.query.clear();
        self.sel = 0;
        self.dirty();
        id
    }

    /// Takes a place away (its folder stays where it is).
    pub fn remove_place(&mut self, id: &str) {
        let Some(Item::Place(Some(p))) = self.tree.get(id).map(|n| n.item.clone()) else {
            return;
        };
        self.places.retain(|x| *x != p);
        self.prefs_changed = true;
        self.tree.remove(id);
        if &*self.top == id {
            self.top = "instruments".into();
        }
        self.dirty();
    }

    /// Lists a place's folder (once).
    pub fn fill(&mut self, id: &str) {
        let Some(n) = self.tree.get(id) else { return };
        if !n.lazy {
            return;
        }
        let Item::Place(Some(path)) = n.item.clone() else {
            return;
        };
        #[cfg(not(target_arch = "wasm32"))]
        let entries = content::list_dir(&path);
        #[cfg(target_arch = "wasm32")]
        let entries: Result<Vec<content::Entry>, String> = Err("no folders here".into());
        content::fill(&mut self.tree, id, &path, entries);
        self.dirty();
    }

    /// Lists every place's folders (for search), up to [`MAX_SCAN`] entries.
    pub fn scan_places(&mut self) {
        let mut seen = 0usize;
        let mut queue: Vec<Id> = self
            .tree
            .roots
            .iter()
            .filter(|r| {
                matches!(
                    self.tree.get(r).map(|n| &n.item),
                    Some(Item::Place(Some(_)))
                )
            })
            .cloned()
            .collect();
        queue.reverse();
        while let Some(id) = queue.pop() {
            if seen >= MAX_SCAN {
                break;
            }
            self.fill(&id);
            let kids = self
                .tree
                .get(&id)
                .and_then(|n| n.children.clone())
                .unwrap_or_default();
            seen += kids.len();
            for k in kids.into_iter().rev() {
                if self.tree.get(&k).is_some_and(|n| n.lazy) {
                    queue.insert(0, k);
                }
            }
        }
    }

    /// Audio files dropped on the browser: listed in Dropped Files.
    pub fn add_dropped(&mut self, name: &str, src: Src) -> Id {
        self.ensure_built();
        if self.dropped == 0 {
            self.tree.clear("place-dropped");
        }
        self.dropped += 1;
        let id = format!("drop-{}-{name}", self.dropped);
        self.tree.add(index::Node::new(
            &id,
            content::stem(name),
            Item::Sample(src),
            Some("place-dropped"),
        ));
        self.dirty();
        let id: Id = id.into();
        self.show(&id);
        id
    }

    // ---- Showing ----

    /// Shows a node: its category, its folders open, selected and scrolled to.
    pub fn show(&mut self, id: &str) {
        self.ensure_built();
        let path: Vec<Id> = self.tree.path(id).iter().map(|n| n.id.clone()).collect();
        match path.first() {
            None => {
                self.top = id.into();
                self.fill(id);
            }
            Some(top) => {
                self.top = top.clone();
                for p in &path[1..] {
                    self.folders_open.insert(p.clone());
                }
            }
        }
        self.query.clear();
        self.collection = None;
        self.rows_dirty = true;
        self.refresh();
        if let Some(i) = self.rows.iter().position(|r| &*r.id == id) {
            self.select(i);
        }
    }

    /// Picks a category (or a place, or a collection).
    pub fn pick_category(&mut self, id: &str) {
        self.top = id.into();
        self.collection = None;
        self.query.clear();
        self.sel = 0;
        self.scroll_to = Some(0.0);
        self.fill(id);
        self.rows_dirty = true;
    }

    pub fn pick_collection(&mut self, c: u8) {
        self.collection = Some(c);
        self.query.clear();
        self.sel = 0;
        self.scroll_to = Some(0.0);
        self.rows_dirty = true;
    }

    /// The search typed: the rows follow.
    pub fn set_query(&mut self, q: &str) {
        if q == self.query {
            return;
        }
        self.query = q.to_string();
        self.sel = 0;
        self.scroll_to = Some(0.0);
        self.rows_dirty = true;
    }

    /// Selects row `i` (kept in view).
    pub fn select(&mut self, i: usize) {
        if self.rows.is_empty() {
            return;
        }
        self.sel = i.min(self.rows.len() - 1);
        let s = index::scroll_to(self.sel, ROW_H, self.scroll, self.list_h);
        if s != self.scroll {
            self.scroll_to = Some(s);
        }
    }

    /// Opens or closes a folder.
    pub fn toggle_folder(&mut self, id: &Id, on: bool) {
        if on {
            self.folders_open.insert(id.clone());
            self.fill(id);
        } else {
            self.folders_open.remove(id);
        }
        self.rows_dirty = true;
    }

    /// Makes the rows again if needed.
    pub fn refresh(&mut self) {
        if !self.rows_dirty {
            return;
        }
        self.rows_dirty = false;
        self.ensure_built();
        let (text, qtags) = tags::parse_query(&self.query);
        let mut want_tags = qtags;
        if let Some(t) = &self.tag_filter {
            want_tags.push(t.clone());
        }
        let sound = self.sound_filter.clone();
        let passes = |heard: &std::collections::HashMap<String, std::rc::Rc<similar::Features>>,
                      id: &str| {
            sound.as_deref().is_none_or(|t| {
                heard
                    .get(id)
                    .is_some_and(|f| similar::sound_tags(f).contains(&t))
            })
        };
        self.rows = if let Some(c) = &self.hot {
            content::context_rows(&self.tree, c)
        } else if let Some((_, ids)) = self.similar.as_ref().filter(|_| text.trim().is_empty()) {
            ids.iter()
                .filter(|id| self.tree.get(id).is_some() && passes(&self.heard, id))
                .cloned()
                .map(Row::hit)
                .collect()
        } else if sound.is_some() && text.trim().is_empty() && want_tags.is_empty() {
            let mut ids: Vec<Id> = self
                .tree
                .all(None)
                .iter()
                .map(|r| r.id.clone())
                .filter(|id| passes(&self.heard, id))
                .collect();
            ids.sort_by_key(|id| self.tree.get(id).map(|n| n.name.to_lowercase()));
            ids.into_iter().map(Row::hit).collect()
        } else if !text.trim().is_empty() {
            let ids = self.search(&text);
            ids.into_iter()
                .filter(|id| {
                    want_tags.is_empty() || tags::matches(self.marks.get(&**id), &want_tags, None)
                })
                .filter(|id| passes(&self.heard, id))
                .map(Row::hit)
                .collect()
        } else if !want_tags.is_empty() || self.collection.is_some() {
            let color = self.collection;
            self.marks
                .iter()
                .filter(|(_, m)| tags::matches(Some(m), &want_tags, color))
                .filter(|(k, _)| self.tree.get(k).is_some())
                .map(|(k, _)| Row::hit(Id::from(k.as_str())))
                .collect()
        } else {
            index::visible_rows(&self.tree, Some(&self.top), &self.folders_open)
        };
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
    }

    /// The search's hits, best first: a query that extends the last one scans only the last
    /// one's hits.
    fn search(&mut self, text: &str) -> Vec<Id> {
        if self.index.is_none() {
            self.index = Some(index::build_index(&self.tree));
            self.searched = None;
        }
        let ix = self.index.as_ref().unwrap();
        let whole = index::normalise(text);
        if whole.is_empty() {
            return Vec::new();
        }
        let words: Vec<&str> = whole.split(' ').collect();
        let narrower = self.searched.as_ref().is_some_and(|(q, _)| {
            !q.is_empty()
                && whole.starts_with(q.as_str())
                && !q.ends_with(' ')
                && words.len() == q.split(' ').count()
        });
        let mut hits: Vec<(u8, u32)> = Vec::new();
        let mut scan = |i: usize| {
            if let Some(s) = index::score(&ix.names[i], &ix.hays[i], &words, &whole) {
                hits.push((s, i as u32));
            }
        };
        match (&self.searched, narrower) {
            (Some((_, prev)), true) => prev.iter().for_each(|i| scan(*i as usize)),
            _ => (0..ix.ids.len()).for_each(scan),
        }
        let names = &ix.names;
        hits.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(names[a.1 as usize].len().cmp(&names[b.1 as usize].len()))
                .then(names[a.1 as usize].cmp(&names[b.1 as usize]))
        });
        let out: Vec<Id> = hits
            .iter()
            .take(LIMIT)
            .map(|(_, i)| ix.ids[*i as usize].clone())
            .collect();
        self.searched = Some((whole, hits.into_iter().map(|(_, i)| i).collect()));
        out
    }

    // ---- Collections and tags ----

    /// Collection `c` on or off for row `id` (0: out of every one).
    pub fn collect(&mut self, id: &str, c: u8) {
        let m = tags::toggle_color(&self.marks.get(id).cloned().unwrap_or_default(), c);
        self.set_mark(id, m);
    }
    pub fn tag(&mut self, id: &str, tag: &str) {
        let m = tags::add_tag(&self.marks.get(id).cloned().unwrap_or_default(), tag);
        self.set_mark(id, m);
    }
    pub fn untag(&mut self, id: &str, tag: &str) {
        let m = tags::remove_tag(&self.marks.get(id).cloned().unwrap_or_default(), tag);
        self.set_mark(id, m);
    }
    fn set_mark(&mut self, id: &str, m: Mark) {
        if m.is_blank() {
            self.marks.remove(id);
        } else {
            self.marks.insert(id.to_string(), m);
        }
        self.prefs_changed = true;
        self.rows_dirty = true;
    }

    // ---- Hot-swap ----

    /// Hot-swap (a device card's ⇄) or Contextual Browsing: the browser shows what fits the
    /// place and Enter loads there; the same place again ends it.
    pub fn hot_swap(&mut self, c: Option<Context>) {
        if c.is_some() && c == self.hot {
            self.hot = None;
        } else {
            self.hot = c;
        }
        if self.hot.is_some() {
            self.set_open(true);
            self.query.clear();
            self.has_keys = true;
        }
        self.sel = 0;
        self.scroll_to = Some(0.0);
        self.rows_dirty = true;
        self.refresh();
        // The row of what is there (the device, or its first preset) is picked.
        if let Some(i) = self.rows.iter().position(|r| r.rank == 0) {
            self.select(i);
        }
    }

    /// The bar over the list while hot-swapping.
    pub fn hot_text(&self, track: &str) -> Option<String> {
        let c = self.hot.as_ref()?;
        let what = if c.id.is_some() || c.side == content::Side::Instrument && c.kind.is_some() {
            format!("In place of {}", c.name)
        } else {
            "Into the empty slot".to_string()
        };
        Some(format!("{what} on {track} · Up and Down pick · Left and Right: another kind · Enter loads · Esc ends"))
    }
}

/// Runs a browser command: `browser` (Ctrl+Alt+B) shows or hides it, `browser-search` (Ctrl+F)
/// shows it with the keyboard in its search.
pub fn run(id: &str, b: &mut Browser) -> Option<Vec<Act>> {
    match id {
        "browser" => {
            let on = !b.open;
            b.set_open(on);
            Some(vec![Act::Status(format!(
                "Browser {}",
                if on { "shown" } else { "hidden" }
            ))])
        }
        "browser-search" => {
            b.set_open(true);
            b.focus_search = true;
            b.has_keys = false;
            Some(Vec::new())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browser() -> Browser {
        ripple_bridge::registry::install();
        let mut b = Browser::default();
        b.set_open(true);
        b
    }

    #[test]
    fn its_width_keeps_the_window_beside_it() {
        assert_eq!(clamp_width(100.0, 1600.0), MIN_W);
        assert_eq!(clamp_width(2000.0, 1600.0), MAX_W);
        assert_eq!(clamp_width(800.0, 1200.0), 640.0);
        assert_eq!(clamp_width(400.0, 600.0), MIN_W);
    }

    #[test]
    fn a_longer_query_narrows_the_last_hits_and_ranks_the_same() {
        let mut b = browser();
        b.set_query("re");
        b.refresh();
        let wide = b.rows.len();
        b.set_query("rev");
        b.refresh();
        let narrow: Vec<Id> = b.rows.iter().map(|r| r.id.clone()).collect();
        assert!(narrow.len() <= wide && !narrow.is_empty());
        // The same as a fresh search.
        let fresh = index::search(&index::build_index(&b.tree), "rev", LIMIT, None);
        assert_eq!(narrow, fresh);
        assert_eq!(&*narrow[0], "dev-reverb");
        b.set_query("re");
        b.refresh();
        assert_eq!(b.rows.len(), wide, "a shorter one scans everything again");
    }

    #[test]
    fn collections_and_tags_show_and_are_kept() {
        let mut b = browser();
        b.collect("smp-kick", 1);
        b.tag("smp-snare", "Crisp");
        b.pick_collection(1);
        b.refresh();
        assert_eq!(
            b.rows.iter().map(|r| &*r.id).collect::<Vec<_>>(),
            ["smp-kick"]
        );
        b.collection = None;
        b.set_query("#crisp");
        b.refresh();
        assert_eq!(
            b.rows.iter().map(|r| &*r.id).collect::<Vec<_>>(),
            ["smp-snare"]
        );
        let mut p = Prefs::memory();
        b.keep(&mut p);
        let back = Browser::from_prefs(&p);
        assert_eq!(back.marks, b.marks);
        assert!(back.open);
    }

    #[test]
    fn commands_show_hide_and_search() {
        let mut b = Browser::default();
        run("browser", &mut b);
        assert!(b.open);
        run("browser", &mut b);
        assert!(!b.open);
        run("browser-search", &mut b);
        assert!(b.open && b.focus_search);
    }
}
