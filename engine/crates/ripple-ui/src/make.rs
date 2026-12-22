//! Making MIDI clips and tracks by hand (N7a), as the page (app.js newMidiClip,
//! toggleInstrument, the sampler and drum-rack commands; tracks-ui.js insert): a new MIDI clip
//! of one bar at the playhead (Ctrl+Shift+M) or where an instrument lane is double-clicked,
//! Insert audio track (Ctrl+T) and Insert MIDI track (Ctrl+Shift+T) after the selected track
//! (after a group's tracks; a folded group takes nothing in), the instrument/audio toggle
//! (Ctrl+Alt+I), and the Sampler and Drum Rack on the selected track.
//!
//! Every one is ripple-song's command (`insertTrack`, `addMidiClip`, `setInstrument`), one undo
//! step; the lanes and groups are ripple-song's `Lanes` rules, not this file's.

use ripple_song::json::Value;
use ripple_song::lite::Lanes;
use ripple_song::tempo::TempoMap;

use crate::app::Workspace;
use crate::arrange::obj;
use crate::bridge::RATE;

/// The commands this file runs.
pub const USABLE: [&str; 6] = [
    "insert-track",
    "insert-midi-track",
    "midi-clip",
    "instrument",
    "sampler",
    "drum-rack",
];

/// Where a new track goes after `lane` (tracks-ui.js insert): after a group's tracks, and the
/// group it joins when `lane` is a folded group (its own output: beside it, not inside).
/// `None` for no track selected: the end.
pub fn insert_at(lanes: &Lanes, lane: Option<usize>) -> (usize, Option<Option<usize>>) {
    let Some(l) = lane.filter(|l| *l < lanes.len()) else {
        return (lanes.len(), None);
    };
    let members = lanes.with_members(&[l as f64]);
    let at = members.last().map_or(l, |m| *m) + 1;
    let t = &lanes.t[l];
    let group = (t.group && t.folded).then_some(t.output);
    (at, group)
}

fn set_instrument(lane: usize, kind: Option<&str>) -> Value {
    let mut f = vec![
        ("cmd", Value::from("setInstrument")),
        ("lane", Value::Num(lane as f64)),
    ];
    if let Some(k) = kind {
        f.push(("kind", k.into()));
    }
    obj(&f)
}

impl Workspace {
    /// Runs one of [`USABLE`]: None if it isn't this file's.
    pub(crate) fn make_run(&mut self, id: &str) -> Option<()> {
        if !USABLE.contains(&id) {
            return None;
        }
        let lane = self.view.selected;
        let r = match id {
            "insert-track" | "insert-midi-track" => self.insert_track(id == "insert-midi-track"),
            "midi-clip" => {
                let t = self.bridge.transport().position / RATE;
                self.new_midi_clip(lane, t)
            }
            "instrument" => match self.mirror.tracks().get(lane).cloned() {
                Some(r) if r.group => Err("A group plays its tracks: select a track".into()),
                Some(r) => {
                    let (kind, label) = if r.instrument {
                        (None, "Audio track")
                    } else {
                        (Some("synth"), "Instrument track")
                    };
                    self.make_command(labelled(set_instrument(lane, kind), label))
                }
                None => Ok(Value::Null),
            },
            "sampler" | "drum-rack" => match self.mirror.tracks().get(lane).cloned() {
                Some(r) if r.group => Err("A group plays its tracks: select a track".into()),
                Some(_) => {
                    let (kind, label) = if id == "sampler" {
                        ("sampler", "Sampler")
                    } else {
                        ("drums", "Drum Rack")
                    };
                    self.make_command(labelled(set_instrument(lane, Some(kind)), label))
                }
                None => Ok(Value::Null),
            },
            _ => Ok(Value::Null),
        };
        if let Err(e) = r {
            self.status = e;
        }
        Some(())
    }

    fn make_command(&mut self, cmd: Value) -> Result<Value, String> {
        let v = self.apply(cmd).map_err(|e| e.to_string())?;
        self.view.arrange.answered(&v);
        Ok(v)
    }

    /// Insert audio track (Ctrl+T) or MIDI track (Ctrl+Shift+T, with the synth): after the
    /// selected track, selected as it is made.
    fn insert_track(&mut self, midi: bool) -> Result<Value, String> {
        let lanes = Lanes::of_song(self.mirror.song());
        let sel = (!lanes.is_empty()).then_some(self.view.selected);
        let (at, group) = insert_at(&lanes, sel);
        let mut f = vec![
            ("cmd", Value::from("insertTrack")),
            ("lane", Value::Num(at as f64)),
            ("midi", Value::Bool(midi)),
        ];
        if let Some(g) = group {
            f.push(("group", g.map_or(Value::Null, |g| Value::Num(g as f64))));
        }
        f.push((
            "label",
            if midi {
                "Insert MIDI track"
            } else {
                "Insert audio track"
            }
            .into(),
        ));
        let v = self.make_command(obj(&f))?;
        match v.get("value").and_then(Value::as_f64) {
            Some(made) => {
                let made = made as usize;
                self.view.selected = made;
                self.view.arrange.sel.lanes.clear();
                self.view.arrange.sel.lanes.insert(made);
                self.view.arrange.sel.anchor = made;
                self.view.reveal_selected = true;
            }
            None => self.status = "No room for another track".into(),
        }
        Ok(v)
    }

    /// A new MIDI clip of one bar at `t` (snapped) on `lane`; the track becomes an instrument
    /// track if it isn't. It is selected and opens in the piano roll (app.js newMidiClip).
    pub fn new_midi_clip(&mut self, lane: usize, t: f64) -> Result<Value, String> {
        let Some(row) = self.mirror.tracks().get(lane).cloned() else {
            return Err("Insert a MIDI track first (Ctrl+Shift+T)".into());
        };
        if row.group {
            return Err("A group holds no clips: pick one of its tracks".into());
        }
        let at = self.view.arrange.snap_time(t).max(0.0);
        let room = self
            .mirror
            .song()
            .room()
            .as_obj()
            .cloned()
            .unwrap_or_default();
        let len = TempoMap::of_room(&room).bar_length(at);
        let mut cmds = Vec::new();
        if !row.instrument {
            cmds.push(set_instrument(lane, Some("synth")));
        }
        cmds.push(obj(&[
            ("cmd", "addMidiClip".into()),
            ("lane", Value::Num(lane as f64)),
            ("at", Value::Num(at)),
            ("len", Value::Num(len)),
        ]));
        let v = self.make_command(obj(&[
            ("cmd", "batch".into()),
            ("cmds", Value::Arr(cmds)),
            ("label", "New MIDI clip".into()),
        ]))?;
        let made = v
            .get("value")
            .unwrap_or(&v)
            .as_arr()
            .and_then(|a| a.last())
            .and_then(|c| c.get("id"))
            .and_then(Value::as_str)
            .map(String::from);
        if let Some(id) = made {
            self.view.arrange.sel.only(&id);
            self.open_clip(&id);
        }
        Ok(v)
    }

    /// A double-click on an empty spot of a lane: a new MIDI clip on an instrument track (an
    /// audio track's lane does nothing, as on the page).
    pub(crate) fn double_click_lane(&mut self, lane: usize, t: f64) {
        if self.mirror.tracks().get(lane).is_some_and(|r| r.instrument) {
            if let Err(e) = self.new_midi_clip(lane, t) {
                self.status = e;
            }
        }
    }
}

fn labelled(mut cmd: Value, label: &str) -> Value {
    if let Some(o) = cmd.as_obj_mut() {
        o.insert("label", label);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::lite::Route;

    fn route(group: bool, folded: bool, output: Option<usize>) -> Route {
        Route {
            group,
            folded,
            output,
            ..Route::default()
        }
    }

    #[test]
    fn a_new_track_goes_after_the_selected_one_and_a_groups_tracks() {
        // 0 audio, 1 group, 2 and 3 in it, 4 audio.
        let lanes = Lanes {
            t: vec![
                route(false, false, None),
                route(true, false, None),
                route(false, false, Some(1)),
                route(false, false, Some(1)),
                route(false, false, None),
            ],
        };
        assert_eq!(insert_at(&lanes, Some(0)), (1, None));
        assert_eq!(insert_at(&lanes, Some(1)), (4, None));
        assert_eq!(insert_at(&lanes, Some(2)), (3, None));
        assert_eq!(insert_at(&lanes, None), (5, None));
        // A folded group: beside it, in the group it plays into.
        let mut folded = lanes.clone();
        folded.t[1].folded = true;
        assert_eq!(insert_at(&folded, Some(1)), (4, Some(None)));
    }
}
