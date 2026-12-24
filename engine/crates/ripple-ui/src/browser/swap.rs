//! Swap to similar (N7f; the page's swap.js, Live 12's Similar Sample Swap): ‹ › on the
//! Sampler's and each Drum Sampler's card (a Drum Rack's pads play Drum Samplers) load the
//! sample before or after in the list of sounds most like the one the swapping began from
//! (over every sound the browser has heard: the factory's, the recordings, the places', the
//! song's clips). Each swap is one undo step (`setDevice`, the sample's file first); after an
//! undo the next › goes on from the sample now loaded, so ‹ › and Ctrl+Z walk the same list.
//!
//! The rules are plain ([`Swaps`], [`order`]) and tested.

use std::collections::HashMap;

use ripple_song::json::Value;

use super::content::Item;
use super::similar;
use crate::app::Workspace;

/// Two sounds closer than this (cosine) are the same sound (one file under two names): never
/// a step.
pub const SAME: f64 = 0.9995;
/// The most neighbours a swapping walks.
pub const MAX_STEPS: usize = 200;

/// Where one card's swapping stands: the sound it began from, its name, and the step each
/// sample it loaded is at (-1: the one it began from; 0 the nearest, then the next...).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub origin: String,
    pub name: String,
    pub at: HashMap<String, i64>,
}

/// Every card's swapping (swap.js createSwaps), by the card's key.
#[derive(Clone, Debug, Default)]
pub struct Swaps {
    sessions: HashMap<String, Session>,
}

impl Swaps {
    /// The step sample `media` loaded at `key` is at: a new swapping (from it) when it isn't
    /// one this swapping loaded (another sample was dropped there, say).
    pub fn at(&mut self, key: &str, media: &str, name: &str) -> i64 {
        let fresh = self
            .sessions
            .get(key)
            .is_none_or(|s| !s.at.contains_key(media));
        if fresh {
            self.sessions.insert(
                key.to_string(),
                Session {
                    origin: media.to_string(),
                    name: name.to_string(),
                    at: HashMap::from([(media.to_string(), -1)]),
                },
            );
        }
        self.sessions[key].at[media]
    }
    pub fn origin(&self, key: &str) -> Option<&Session> {
        self.sessions.get(key)
    }
    /// The step ‹ (`dir` < 0) or › goes to from `at` with `count` neighbours known; None at
    /// either end (‹ on the sound it began from, › past the last).
    pub fn step(at: i64, dir: i32, count: usize) -> Option<i64> {
        let n = at + dir.signum() as i64;
        (n >= -1 && n < count as i64).then_some(n)
    }
    /// `media` is now loaded at `key` as step `n`.
    pub fn loaded(&mut self, key: &str, media: &str, n: i64) {
        if let Some(s) = self.sessions.get_mut(key) {
            s.at.insert(media.to_string(), n);
        }
    }
}

/// The keys of `entries` nearest to the entry `me`, best first, without itself and whatever is
/// the same sound (swap.js swapOrder).
pub fn order(entries: &[(String, Vec<f64>)], me: &str) -> Vec<String> {
    if entries.len() < 2 {
        return Vec::new();
    }
    similar::Index::new(entries)
        .nearest(me, (MAX_STEPS + 4).min(entries.len()), |_| true)
        .into_iter()
        .filter(|(_, s)| *s < SAME)
        .take(MAX_STEPS)
        .map(|(k, _)| k)
        .collect()
}

/// A card's ‹ or ›: what it plays and where a sample loads.
#[derive(Clone, Debug, PartialEq)]
pub struct SwapAsk {
    pub lane: usize,
    /// The Sampler or Drum Sampler.
    pub device: String,
    pub kind: String,
    pub media: String,
    pub name: String,
    /// -1 ‹, 1 ›.
    pub dir: i32,
}

impl SwapAsk {
    fn key(&self) -> String {
        format!("{}:{}:{}", self.kind, self.lane, self.device)
    }
}

/// The key the origin is heard under among the browser's rows.
const ORIGIN: &str = "\u{1f}swap-origin";

impl Workspace {
    /// A sound of the song's (its media id), heard as the browser hears its rows (kept for the
    /// session under `media:<id>`).
    fn hear_media(&mut self, media: &str) -> Option<std::rc::Rc<similar::Features>> {
        let key = format!("media:{media}");
        if let Some(f) = self.browser.heard.get(&key) {
            return Some(f.clone());
        }
        let item = Item::Sample(super::content::Src::Media {
            media: media.to_string(),
            item: None,
        });
        let f = std::rc::Rc::new(self.hear_item(&item)?);
        self.browser.heard.insert(key, f.clone());
        Some(f)
    }

    /// The browser's samples most like song media `media`, best first (row ids).
    fn similar_samples(&mut self, media: &str) -> Vec<String> {
        let Some(rec) = self.hear_media(media).filter(|f| !f.silent) else {
            return Vec::new();
        };
        self.hear_listed();
        let mut entries: Vec<(String, Vec<f64>)> = self
            .browser
            .heard
            .iter()
            .filter(|(k, f)| {
                !f.silent
                    && self
                        .browser
                        .tree
                        .get(k)
                        .is_some_and(|n| matches!(n.item, Item::Sample(_)))
            })
            .map(|(k, f)| (k.clone(), similar::embed(f)))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries.push((ORIGIN.to_string(), similar::embed(&rec)));
        order(&entries, ORIGIN)
    }

    /// ‹ or › on a card (swap.js / browser.js swapSimilar): loads the step before or after.
    pub(crate) fn swap_similar(&mut self, ask: SwapAsk) {
        if cfg!(target_arch = "wasm32") {
            self.status = "Swap to similar hears sounds in the desktop app".into();
            return;
        }
        if ask.media.is_empty() {
            self.status = "Load a sample first".into();
            return;
        }
        let key = ask.key();
        let at = self.browser.swaps.at(&key, &ask.media, &ask.name);
        let (origin, origin_name) = match self.browser.swaps.origin(&key) {
            Some(s) => (s.origin.clone(), s.name.clone()),
            None => return,
        };
        let order = self.similar_samples(&origin);
        let Some(n) = Swaps::step(at, ask.dir, order.len()) else {
            self.status = if order.is_empty() {
                "No similar samples yet: the browser hears its sounds as it lists them".into()
            } else if ask.dir < 0 {
                "This is the sample the swapping began from".into()
            } else {
                "No more similar samples".into()
            };
            return;
        };
        let (media, name, file) = if n < 0 {
            let name = if origin_name.is_empty() {
                "Sample".to_string()
            } else {
                origin_name
            };
            (origin.clone(), name, None)
        } else {
            let id = &order[n as usize];
            let Some(node) = self.browser.tree.get(id).cloned() else {
                return;
            };
            let Item::Sample(src) = &node.item else {
                return;
            };
            let bytes = match self.read_src(src) {
                Ok(b) => b,
                Err(e) => {
                    self.status = e;
                    return;
                }
            };
            match super::load::sample_of(&self.song, src, &node.name, bytes.as_deref()) {
                Ok(x) => {
                    let file = super::load::keep_file(&x);
                    (x.media, x.name, file)
                }
                Err(e) => {
                    self.status = e;
                    return;
                }
            }
        };
        let mut changes = ripple_song::Obj::new();
        changes.insert("media", media.as_str());
        changes.insert("name", name.as_str());
        changes.insert("start", 0.0);
        changes.insert("end", 1.0);
        if ask.kind == "sampler" {
            changes.insert("loopStart", 0.0);
            changes.insert("loopEnd", 1.0);
        }
        let label = if ask.kind == "sampler" {
            "Load sample"
        } else {
            "Load pad"
        };
        let set = crate::devices::model::command(
            "setDevice",
            label,
            vec![
                ("lane", crate::devices::model::n(ask.lane as f64)),
                ("id", crate::devices::model::s(&ask.device)),
                ("changes", Value::Obj(changes)),
            ],
        );
        let mut cmds: Vec<Value> = file.into_iter().collect();
        cmds.push(set);
        match self.apply(crate::arrange::edit::batch(label, cmds)) {
            Ok(_) => {
                self.browser.swaps.loaded(&key, &media, n);
                self.status = if n < 0 {
                    format!("{name}: the sample the swapping began from")
                } else {
                    format!("Swapped to {name} ({} of {} similar)", n + 1, order.len())
                };
            }
            Err(e) => self.status = format!("Couldn't swap: {e}"),
        }
    }

    /// What the device cards' ‹ › asked last frame.
    pub(crate) fn swap_frame(&mut self) {
        if let Some(ask) = self.devices.swap.take() {
            self.swap_similar(ask);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// swap.test.mjs: ‹ › walk the list from where the swapping began; another sample dropped
    /// there begins again.
    #[test]
    fn a_swapping_walks_its_list_and_begins_again_on_another_sample() {
        let mut s = Swaps::default();
        let at = s.at("k", "m0", "Kick");
        assert_eq!(at, -1);
        assert_eq!(Swaps::step(at, -1, 3), None, "‹ on the sound it began from");
        let n = Swaps::step(at, 1, 3).unwrap();
        assert_eq!(n, 0);
        s.loaded("k", "m1", n);
        assert_eq!(s.at("k", "m1", "x"), 0);
        assert_eq!(s.origin("k").unwrap().origin, "m0");
        assert_eq!(Swaps::step(2, 1, 3), None, "past the last");
        // Undo puts m0 back: the same swapping, at its start.
        assert_eq!(s.at("k", "m0", "Kick"), -1);
        // A sample dropped there: a new swapping from it.
        assert_eq!(s.at("k", "m9", "Snare"), -1);
        assert_eq!(s.origin("k").unwrap().origin, "m9");
    }

    #[test]
    fn the_order_leaves_out_the_sound_itself_and_its_copies() {
        let v = |a: f64, b: f64, c: f64| vec![a, b, c];
        let entries = vec![
            ("me".to_string(), v(1.0, 0.0, 0.0)),
            ("copy".to_string(), v(1.0, 0.0, 0.0)),
            ("near".to_string(), v(0.9, 0.2, 0.0)),
            ("far".to_string(), v(-1.0, 0.5, 1.0)),
        ];
        let o = order(&entries, "me");
        assert_eq!(o, ["near", "far"]);
        assert!(order(&entries[..1], "me").is_empty());
    }
}
