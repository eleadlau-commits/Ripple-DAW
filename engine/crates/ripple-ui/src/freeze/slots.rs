//! A track's Session slots frozen (freeze.js slotWorld, renderSlots): each slot that fits the
//! track rendered through its instrument and devices in a copy of the song where it plays
//! twice round in the arrangement at one steady tempo, and the second time round kept (what
//! the slot sounds like looping, the first's tail in it), as `frozen.slots[scene]`
//! `{ media, len, bpm, key }`. The bridge plays a frozen slot in place of the slot while its
//! key still matches.

use ripple_song::cmd::freeze::frozen_slot_key;
use ripple_song::json::{Obj, Value};
use ripple_song::Song;

use crate::app::Workspace;
use crate::bridge::RATE;

use super::Audio;

/// The tempo the song's copy plays at (lite.js tempoOf's bpm).
fn bpm_of(song: &Song) -> f64 {
    ripple_song::time::tempo_of(song.room().get("tempo"))
        .get("bpm")
        .and_then(Value::as_f64)
        .unwrap_or(120.0)
}

/// lite.js fitsTrack, for track `lane` (not a return).
pub fn fits_track(song: &Song, lane: usize, slot: &Obj) -> bool {
    let saved = match song.room().get("tracks") {
        Some(Value::Arr(ts)) => ts
            .iter()
            .rev()
            .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64)),
        _ => None,
    };
    let on = |k: &str| {
        saved
            .and_then(|t| t.get(k))
            .is_some_and(|v| ripple_song::js::truthy(Some(v)))
    };
    let kind = slot.get("kind").and_then(Value::as_str).unwrap_or("");
    !on("group") && kind != "env" && (kind == "midi") == on("instrument")
}

/// Track `lane`'s slots that fit it, in scene order: (scene id, slot).
pub fn slots_of(song: &Song, lane: usize) -> Vec<(String, Obj)> {
    let ses = ripple_song::session::session_of(song.room().as_obj().unwrap_or(&Obj::new()));
    let row = ses
        .get("slots")
        .and_then(|s| s.get(&lane.to_string()))
        .and_then(Value::as_obj)
        .cloned()
        .unwrap_or_default();
    let scenes: Vec<String> = match ses.get("scenes") {
        Some(Value::Arr(a)) => a
            .iter()
            .filter_map(|s| s.get("id").and_then(Value::as_str).map(str::to_string))
            .collect(),
        _ => Vec::new(),
    };
    let mut out: Vec<(String, Obj)> = row
        .iter()
        .filter_map(|(id, v)| Some((id.clone(), v.as_obj()?.clone())))
        .filter(|(_, x)| fits_track(song, lane, x))
        .collect();
    out.sort_by_key(|(id, _)| scenes.iter().position(|s| s == id).unwrap_or(usize::MAX));
    out
}

/// freeze.js slotWorld: a copy of the song where only slot `slot` plays on track `lane`, from
/// 0, twice round, at one steady tempo, without the arrangement's MIDI and recordings and the
/// track's arrangement automation: (the copy, one loop in seconds, its bpm). None when the
/// slot has no loop.
pub fn slot_world(song: &Song, lane: usize, slot: &Obj) -> Option<(Song, f64, f64)> {
    let mut copy = song.clone();
    copy.set_logging(false);
    let rid = copy.room_id();
    let _ = copy.edit("Freeze", |tx| {
        let mut tempo = tx
            .song()
            .room()
            .get("tempo")
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default();
        let bpm = ripple_song::time::tempo_of(tx.song().room().get("tempo"))
            .get("bpm")
            .cloned()
            .unwrap_or(Value::Num(120.0));
        tempo.insert("bpm", bpm);
        tempo.insert("points", Value::Arr(Vec::new()));
        tx.room_put("tempo", Value::Obj(tempo))?;
        tx.room_put("midi", Value::Arr(Vec::new()))?;
        let mut lp = Obj::new();
        lp.insert("start", 0.0);
        lp.insert("end", 0.0);
        lp.insert("on", false);
        tx.room_put("loop", Value::Obj(lp))?;
        let n = tx.song().items().len();
        for i in 0..n {
            let it = &tx.song().items()[i];
            if it.get("room") == Some(&rid)
                && it.get("kind").and_then(Value::as_str) == Some("memo")
                && it.get("at").is_some_and(|a| !a.is_null())
            {
                tx.item_put(i, "at", Value::Null)?;
            }
        }
        Ok(())
    });
    let mut changes = Obj::new();
    changes.insert("automation", Value::Obj(Obj::new()));
    let mut c = Obj::new();
    c.insert("cmd", "setTrack");
    c.insert("lane", Value::Num(lane as f64));
    c.insert("changes", Value::Obj(changes));
    let _ = copy.apply_quiet(&Value::Obj(c));
    let bpm = bpm_of(&copy);
    let beats = slot.get("loop").and_then(Value::as_f64).unwrap_or(0.0);
    let looped = beats * 60.0 / bpm;
    if looped.is_nan() || looped <= 0.0 {
        return None;
    }
    let mut c = Obj::new();
    c.insert("cmd", "slotToArrangement");
    c.insert("lane", Value::Num(lane as f64));
    c.insert("slot", Value::Obj(slot.clone()));
    c.insert("at", 0.0);
    c.insert("end", 2.0 * looped);
    let _ = copy.apply_quiet(&Value::Obj(c));
    Some((copy, looped, bpm))
}

/// One slot's render, one loop as it sounds looping.
pub struct SlotRender {
    pub scene: String,
    pub audio: Audio,
    pub bpm: f64,
    pub key: String,
}

impl Workspace {
    /// freeze.js renderSlots: track `lane`'s Session slots, each rendered as it sounds looping.
    pub(crate) fn render_slots(&mut self, lane: usize) -> Result<Vec<SlotRender>, String> {
        let mut out = Vec::new();
        for (scene, slot) in slots_of(&self.song, lane) {
            let Some((world, looped, bpm)) = slot_world(&self.song, lane, &slot) else {
                continue;
            };
            let r = self.render_span(&world, lane, 0.0, 2.0 * looped)?;
            let from = (looped * RATE).round() as usize;
            let to = r.left.len().min(2 * from);
            if to <= from {
                continue;
            }
            out.push(SlotRender {
                scene,
                audio: Audio {
                    left: r.left[from..to].to_vec(),
                    right: r.right[from..to].to_vec(),
                },
                bpm,
                key: frozen_slot_key(&slot),
            });
        }
        Ok(out)
    }

    /// The slots' renders kept with the song: `frozen.slots`.
    pub(crate) fn keep_slots(&mut self, renders: Vec<SlotRender>, files: &mut Vec<Value>) -> Obj {
        let mut slots = Obj::new();
        for s in renders {
            let (media, seconds) = self.keep_audio(s.audio.left, s.audio.right, files);
            let mut x = Obj::new();
            x.insert("media", Value::Str(media));
            x.insert("len", seconds);
            x.insert("bpm", s.bpm);
            x.insert("key", Value::Str(s.key));
            slots.insert(s.scene, Value::Obj(x));
        }
        slots
    }
}
