//! Show Similar and the sound-type filters, the Workspace's side (N7d; browser.js showSimilar,
//! scanSounds, autoTags): the browser hears its sounds (the factory sounds, the recordings, the
//! places' files listed so far, the song's audio clips, User Clips) with [`super::similar`],
//! keeps what it heard for the session, and lists a row's nearest (a sound by its features, a
//! MIDI clip by its notes) or the sounds of one type or form.

use super::content::Item;
use super::index::Id;
use super::similar;
use crate::app::Workspace;

/// Whether Show Similar works on a row: a sound or a clip.
pub fn similarable(item: &Item) -> bool {
    matches!(
        item,
        Item::Sample(_) | Item::Clip { .. } | Item::UserClip(_)
    )
}

fn is_sound(item: &Item) -> bool {
    matches!(item, Item::Sample(_) | Item::Clip { midi: false, .. })
}

/// The most sounds heard in one go (the rest the next time it is asked).
pub const MAX_HEARD: usize = 400;
/// How many rows Show Similar lists.
pub const SHOWN: usize = 50;

impl Workspace {
    /// Hears the listed sounds not heard yet (at most [`MAX_HEARD`]); how many.
    pub(crate) fn hear_listed(&mut self) -> usize {
        self.browser.ensure_built();
        let want: Vec<(Id, Item)> = self
            .browser
            .tree
            .all(None)
            .iter()
            .filter(|r| !self.browser.heard.contains_key(&*r.id))
            .filter_map(|r| {
                let n = self.browser.tree.get(&r.id)?;
                is_sound(&n.item).then(|| (r.id.clone(), n.item.clone()))
            })
            .take(MAX_HEARD)
            .collect();
        let mut n = 0;
        for (id, item) in want {
            if let Some(f) = self.hear(&item) {
                self.browser
                    .heard
                    .insert(id.to_string(), std::rc::Rc::new(f));
                n += 1;
            }
        }
        n
    }

    /// One sound heard (None in the browser build, which hears none).
    pub(crate) fn hear_item(&self, item: &Item) -> Option<similar::Features> {
        self.hear(item)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn hear(&self, item: &Item) -> Option<similar::Features> {
        let a = self.row_audio(item)?;
        Some(similar::analyse(&a.left, &a.right, crate::import::RATE))
    }
    #[cfg(target_arch = "wasm32")]
    fn hear(&self, _item: &Item) -> Option<similar::Features> {
        None
    }

    /// Show Similar on row `id`: the browser lists the rows most like it, best first; the
    /// status says what it did.
    pub(crate) fn show_similar(&mut self, id: &str) -> String {
        if cfg!(target_arch = "wasm32") {
            return "Show Similar hears sounds in the desktop app".into();
        }
        let Some(n) = self.browser.node(id).cloned() else {
            return "Select a sample or a clip in the browser".into();
        };
        if !similarable(&n.item) {
            return "Show Similar works on samples and clips".into();
        }
        let found: Vec<Id> = if is_sound(&n.item) {
            self.hear_listed();
            if !self.browser.heard.contains_key(id) {
                return format!("{} couldn't be heard", n.name);
            }
            let entries: Vec<(String, Vec<f64>)> = self
                .browser
                .heard
                .iter()
                .filter(|(k, f)| !f.silent && self.browser.tree.get(k).is_some())
                .map(|(k, f)| (k.clone(), similar::embed(f)))
                .collect();
            let ix = similar::Index::new(&entries);
            ix.nearest(id, SHOWN, |_| true)
                .into_iter()
                .map(|(k, _)| Id::from(k.as_str()))
                .collect()
        } else {
            let entries: Vec<(String, Vec<f64>)> = self
                .browser
                .tree
                .all(None)
                .iter()
                .filter_map(|r| {
                    let n = self.browser.tree.get(&r.id)?;
                    let v = self.midi_of(&n.item)?;
                    Some((r.id.to_string(), v))
                })
                .collect();
            if !entries.iter().any(|e| e.0 == id) {
                return format!("{} has no notes to compare", n.name);
            }
            similar::Index::new(&entries)
                .nearest(id, SHOWN, |_| true)
                .into_iter()
                .map(|(k, _)| Id::from(k.as_str()))
                .collect()
        };
        let count = found.len();
        let mut rows = vec![Id::from(id)];
        rows.extend(found);
        self.browser.similar = Some((n.name.clone(), rows));
        self.browser.hot = None;
        self.browser.set_query("");
        self.browser.set_open(true);
        self.browser.sel = 0;
        self.browser.dirty();
        format!("{count} like {}", n.name)
    }

    /// A MIDI clip row's notes described (similar.js midiVector).
    fn midi_of(&self, item: &Item) -> Option<Vec<f64>> {
        let (notes, looped) = match item {
            Item::UserClip(c) => (c.notes.clone(), c.looped),
            Item::Clip { id, midi: true } => {
                let x = ripple_song::cmd::rec::clip_as_slot(&self.song, id)?;
                let notes = x.get("notes").and_then(|v| v.as_arr()).cloned()?;
                let lp = x.get("loop").and_then(|v| v.as_f64()).unwrap_or(4.0);
                (notes, lp)
            }
            _ => return None,
        };
        let g = |n: &ripple_song::json::Value, k: &str, d: f64| {
            n.get(k).and_then(|v| v.as_f64()).unwrap_or(d)
        };
        let ns: Vec<(f64, f64, f64, f64)> = notes
            .iter()
            .map(|n| {
                (
                    g(n, "t", 0.0),
                    g(n, "p", 60.0),
                    g(n, "d", 0.25),
                    g(n, "v", 100.0),
                )
            })
            .collect();
        Some(similar::midi_vector(&ns, looped))
    }
}
