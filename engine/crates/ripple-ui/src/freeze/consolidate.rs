//! Consolidate (Ctrl+J) with audio clips (N7d), as the page's (arrange-ui.js consolidate and
//! renderDry): on each track of the selection, its audio clips over the range are rendered as
//! they play (warp, fades, crossfades and clip envelopes) but without the track's devices,
//! fader or pan, as Live consolidates, into a new recording that takes their place
//! (`placeConsolidated`; the originals go to the bin); its MIDI clips merge
//! (`consolidateMidi`). One undo step, the new clips selected.

use ripple_song::json::{Obj, Value};

use crate::app::Workspace;
use crate::arrange::{edit, obj};

impl Workspace {
    /// Consolidate when the selection holds audio clips: Some(the status) when it ran, None
    /// for the arrangement's own (MIDI only, or nothing selected).
    pub(crate) fn consolidate_audio(&mut self) -> Option<String> {
        let ((ra, rb), picked) = edit::consolidate_pick(&self.view.arrange)?;
        if !picked.iter().any(|c| !c.is_midi()) || rb <= ra {
            return None;
        }
        let mut lanes: Vec<usize> = picked.iter().map(|c| c.lane).collect();
        lanes.sort_unstable();
        lanes.dedup();
        let mut cmds = Vec::new();
        for &l in &lanes {
            let midi: Vec<Value> = picked
                .iter()
                .filter(|c| c.lane == l && c.is_midi())
                .map(|c| Value::from(c.id.as_str()))
                .collect();
            if !midi.is_empty() {
                cmds.push(obj(&[
                    ("cmd", "consolidateMidi".into()),
                    ("ids", Value::Arr(midi)),
                    ("a", Value::Num(ra)),
                    ("b", Value::Num(rb)),
                ]));
            }
        }
        for &l in &lanes {
            let audio: Vec<&crate::arrange::clips::Entry> = picked
                .iter()
                .filter(|c| c.lane == l && !c.is_midi())
                .collect();
            let Some(first) = audio.first() else { continue };
            let ids: Vec<String> = audio.iter().map(|c| c.id.clone()).collect();
            let dry = dry_copy(&self.song, l, &ids);
            let r = match self.render_lane_span(&dry, l, ra, rb) {
                Ok(r) => r,
                Err(e) => return Some(format!("Consolidate failed: {e}")),
            };
            let (media, seconds) = self.keep_audio(r.0, r.1, &mut cmds);
            cmds.push(obj(&[
                ("cmd", "placeConsolidated".into()),
                (
                    "ids",
                    Value::Arr(ids.iter().map(|i| Value::from(i.as_str())).collect()),
                ),
                ("lane", Value::Num(l as f64)),
                ("at", Value::Num(ra)),
                ("media", Value::from(media.as_str())),
                ("mime", "audio/wav".into()),
                ("seconds", Value::Num(seconds)),
                ("name", Value::from(first.name.as_str())),
            ]));
        }
        self.view.arrange.select_made = true;
        self.view.arrange.sel.time = None;
        let n = picked.len();
        let before = self.view.arrange.sel.clips.len();
        let _ = before;
        let batch = edit::batch("Consolidate", cmds);
        match self.apply(batch) {
            Ok(v) => {
                self.view.arrange.answered(&v);
                let made = self.view.arrange.sel.clips.len();
                Some(format!(
                    "Consolidated {n} clip{} into {made}",
                    if n == 1 { "" } else { "s" }
                ))
            }
            Err(e) => Some(e.to_string()),
        }
    }

    /// Track `lane` of `song` rendered at unity from `a` to `b` seconds (left, right).
    fn render_lane_span(
        &mut self,
        song: &ripple_song::Song,
        lane: usize,
        a: f64,
        b: f64,
    ) -> Result<(Vec<f32>, Vec<f32>), String> {
        let rate = crate::bridge::RATE;
        let from = (a * rate).round().max(0.0) as u64;
        let to = (b * rate).round().max(0.0) as u64;
        let r = self.bridge.render_track(
            song,
            &ripple_bridge::RenderRequest {
                start: from,
                frames: to.saturating_sub(from),
            },
            lane,
        )?;
        Ok((r.audio.left, r.audio.right))
    }
}

/// A copy of the song where track `lane` plays only clips `ids`, dry: no devices, plug-ins,
/// MIDI effects or automation (arrange-ui.js renderDry: the clips as they play, unity, centre).
pub fn dry_copy(song: &ripple_song::Song, lane: usize, ids: &[String]) -> ripple_song::Song {
    let mut s = crate::freeze::only_clips(song, &[lane], ids);
    let mut changes = Obj::new();
    changes.insert("devices", Value::Arr(Vec::new()));
    changes.insert("plugins", Value::Arr(Vec::new()));
    changes.insert("midiChain", Value::Arr(Vec::new()));
    changes.insert("automation", Value::Obj(Obj::new()));
    let mut c = Obj::new();
    c.insert("cmd", "setTrack");
    c.insert("lane", Value::Num(lane as f64));
    c.insert("changes", Value::Obj(changes));
    let _ = s.apply_quiet(&Value::Obj(c));
    s
}
