//! Plug-in parameters' automation (`plug:<slot>:<id>` envelopes) for the native engine, as the
//! page's song.js sync hands them to the desktop (`pluginauto`): each track's envelope in
//! frames, sent only when it changed, taken off when it is gone, overridden by hand or being
//! written over (autorec.js silence). Kept apart from [`crate::SongSync`] (its own small state),
//! so the sync's other work doesn't depend on it.
//!
//! A MIDI clip's envelopes of plug-in parameters are not merged in here (song.js
//! playedAutomation): that belongs with the clip envelopes' playback.

use std::collections::{HashMap, HashSet};

use ripple_song::json::Value;
use ripple_song::Song;

use crate::RATE;

/// `plug:<slot -1..9>:<id>` (lite.js plugOfKey): (slot, id).
pub fn plug_of(key: &str) -> Option<(i32, u32)> {
    let rest = key.strip_prefix("plug:")?;
    let (slot, id) = rest.split_once(':')?;
    let slot: i32 = match slot {
        "-1" => -1,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() => s.parse().ok()?,
        _ => return None,
    };
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((slot, id.parse().ok()?))
}

/// One envelope as the engine takes it: (frame, value 0..1, curve).
pub type Frames = Vec<[f64; 3]>;

/// What has been sent, and what is overridden.
#[derive(Debug, Default)]
pub struct PlugAuto {
    placed: HashMap<(usize, i32, u32), Frames>,
    overridden: HashSet<(usize, String)>,
}

impl PlugAuto {
    /// A plug-in envelope of `lane` overridden by hand (or being written over: `on`) or played
    /// again: whether `key` is a plug-in's (the caller syncs again).
    pub fn set_overridden(&mut self, lane: usize, key: &str, on: bool) -> bool {
        if plug_of(key).is_none() {
            return false;
        }
        if on {
            self.overridden.insert((lane, key.to_string()))
        } else {
            self.overridden.remove(&(lane, key.to_string()))
        }
    }

    /// Every overridden envelope played again (Re-enable Automation).
    pub fn clear_overridden(&mut self) -> bool {
        let any = !self.overridden.is_empty();
        self.overridden.clear();
        any
    }

    /// Forgets what was sent (a new song: everything is sent again).
    pub fn forget(&mut self) {
        self.placed.clear();
    }

    /// The envelopes the song plays now, by (track, slot, id).
    pub fn wanted(&self, song: &Song) -> HashMap<(usize, i32, u32), Frames> {
        let mut out = HashMap::new();
        let away = ripple_song::frozen::frozen_away(song.room());
        let tracks = song
            .room()
            .get("tracks")
            .and_then(Value::as_arr)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for t in tracks {
            let Some(lane) = t.get("lane").and_then(Value::as_f64) else {
                continue;
            };
            if lane < 0.0 || lane.fract() != 0.0 || away.contains(&(lane as usize)) {
                continue;
            }
            let lane = lane as usize;
            let Some(Value::Obj(auto)) = t.get("automation") else {
                continue;
            };
            for (k, v) in auto.iter() {
                let Some((slot, id)) = plug_of(k) else {
                    continue;
                };
                if self.overridden.contains(&(lane, k.clone())) {
                    continue;
                }
                let pts = frames(v);
                if !pts.is_empty() {
                    out.insert((lane, slot, id), pts);
                }
            }
        }
        out
    }

    /// The changes since the last call: (track, slot, id, frames; empty: taken off).
    pub fn changes(&mut self, song: &Song) -> Vec<(usize, i32, u32, Frames)> {
        let wanted = self.wanted(song);
        let mut out = Vec::new();
        let mut gone: Vec<_> = self
            .placed
            .keys()
            .filter(|k| !wanted.contains_key(k))
            .copied()
            .collect();
        gone.sort();
        for k in gone {
            self.placed.remove(&k);
            out.push((k.0, k.1, k.2, Vec::new()));
        }
        let mut keys: Vec<_> = wanted.keys().copied().collect();
        keys.sort();
        for k in keys {
            let pts = &wanted[&k];
            if self.placed.get(&k) != Some(pts) {
                self.placed.insert(k, pts.clone());
                out.push((k.0, k.1, k.2, pts.clone()));
            }
        }
        out
    }
}

/// An envelope as saved (`[[seconds, value, curve?]]`) in frames, values clamped to 0..1.
fn frames(v: &Value) -> Frames {
    let n = |x: Option<&Value>| x.and_then(Value::as_f64).filter(|f| f.is_finite());
    v.as_arr()
        .map(|list| {
            list.iter()
                .filter_map(|p| {
                    let a = p.as_arr()?;
                    Some([
                        (n(a.first())?.max(0.0) * RATE).round(),
                        n(a.get(1))?.clamp(0.0, 1.0),
                        n(a.get(2)).unwrap_or(0.0),
                    ])
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(points: Option<&str>) -> Song {
        crate::registry::install();
        let mut song = Song::new_song("Plug", 1.0, 1);
        if let Some(p) = points {
            let cmd =
                format!(r#"{{"cmd":"setAutomation","lane":0,"key":"plug:0:7","points":{p}}}"#);
            song.apply(&ripple_song::json::parse(&cmd).unwrap())
                .unwrap();
        }
        song
    }

    #[test]
    fn keys_name_a_slot_and_a_parameter() {
        assert_eq!(plug_of("plug:0:12"), Some((0, 12)));
        assert_eq!(plug_of("plug:-1:3"), Some((-1, 3)));
        assert_eq!(plug_of("plug:10:3"), None);
        assert_eq!(plug_of("dev:eq-1:gain"), None);
    }

    #[test]
    fn an_envelope_is_sent_once_then_taken_off_when_overridden() {
        let s = song(Some("[[0,0.25],[1,0.75]]"));
        let mut p = PlugAuto::default();
        let c = p.changes(&s);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, 0);
        assert_eq!((c[0].1, c[0].2), (0, 7));
        assert_eq!(c[0].3, vec![[0.0, 0.25, 0.0], [RATE, 0.75, 0.0]]);
        assert!(p.changes(&s).is_empty(), "unchanged: nothing sent");
        assert!(p.set_overridden(0, "plug:0:7", true));
        assert!(!p.set_overridden(0, "gain", true), "not a plug-in's");
        let c = p.changes(&s);
        assert_eq!(c, vec![(0, 0, 7, Vec::new())], "silenced");
        assert!(p.clear_overridden());
        assert_eq!(p.changes(&s).len(), 1, "played again");
        let empty = song(None);
        assert_eq!(p.changes(&empty), vec![(0, 0, 7, Vec::new())]);
    }
}
