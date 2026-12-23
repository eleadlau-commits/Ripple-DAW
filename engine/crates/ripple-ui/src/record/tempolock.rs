//! The tempo stays while audio records (app.js `song.tempoLocked`, song.js `apply`, `undoRedo`
//! and `followTempo`): an audio take is played to the beat as it is now, and a tempo change
//! would move the beats under it. Recording MIDI alone the tempo may change (as in Live: the
//! notes are kept in beats). Session slots recording keep it too.
//!
//! A command or an undo that would move the beats is taken back and the status says why; a
//! tempo followed from outside (Link, MIDI clock in) is held and lands once recording stops.

use ripple_song::json::Value;

use crate::app::Workspace;

/// The page's two messages (app.js `song.onTempoLocked`).
pub const LOCKED: &str = "The tempo is locked while recording audio: an audio take keeps the tempo it was played to. Recording only MIDI, the tempo can change";
pub const LOCKED_SLOTS: &str = "The tempo waits while Session slots record: stop them to change it";

/// What decides where the beats fall (lite.js tempoKey over tempoOf): the bpm, whether it
/// ramps, and its changes.
pub fn tempo_key(room: &Value) -> String {
    let t = ripple_song::time::tempo_of(room.get("tempo"));
    let bpm = t.get("bpm").and_then(Value::as_f64).unwrap_or(120.0);
    let ramp = ripple_song::js::truthy(t.get("ramp"));
    let points = t
        .get("points")
        .map(|p| format!("{p:?}"))
        .unwrap_or_default();
    format!("{bpm}|{ramp}|{points}")
}

/// app.js recordingAudio: recording with an armed audio track (not an instrument, not a
/// group) among the armed ones.
pub fn recording_audio(recording: bool, armed: &[usize], audio: impl Fn(usize) -> bool) -> bool {
    recording && armed.iter().any(|l| audio(*l))
}

impl Workspace {
    /// app.js `song.tempoLocked`: audio recording in the arrangement, or Session slots.
    pub fn tempo_locked(&mut self) -> bool {
        if !self.record.slots.is_empty() {
            return true;
        }
        let armed: Vec<usize> = self.view.arrange.armed.iter().copied().collect();
        let rows = self.mirror.tracks();
        recording_audio(self.record.rec.is_some(), &armed, |l| {
            rows.get(l).is_some_and(|r| !r.instrument && !r.group)
        })
    }

    /// The status a refused tempo change leaves.
    fn tempo_refused(&mut self) {
        self.status = if self.record.slots.is_empty() {
            LOCKED
        } else {
            LOCKED_SLOTS
        }
        .into();
    }

    /// song.js apply's guard: `cmd` run (frozen tracks guarded too), taken back if it moved the
    /// beats while the tempo is locked. None when it isn't locked (run as usual).
    pub(crate) fn apply_tempo_locked(
        &mut self,
        cmd: &Value,
    ) -> Option<Result<Value, ripple_song::Error>> {
        if !self.tempo_locked() {
            return None;
        }
        let was = tempo_key(self.song.room());
        let open = self.song.step_open();
        let mark = self.song.step_mark();
        if !open {
            let name = cmd.get("cmd").and_then(Value::as_str).unwrap_or("");
            let label = cmd
                .get("label")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| ripple_song::command::label_of(name).to_string());
            self.song.begin_step(&label);
        }
        let r = match self.apply_guarded(cmd) {
            Some(r) => r,
            None => self.song.apply(cmd),
        };
        if r.is_ok() && tempo_key(self.song.room()) != was {
            if open {
                self.song.rollback_step(mark);
            } else {
                self.song.abort_step();
            }
            self.tempo_refused();
            return Some(Err(ripple_song::Error("the tempo is locked".into())));
        }
        if !open {
            self.song.end_step();
        }
        Some(r)
    }

    /// song.js undoRedo's guard: an undo (or redo) that would move the beats waits until
    /// recording stops. The step's label (None: nothing to take back), or Err when refused.
    pub(crate) fn undo_redo_locked(&mut self, undo: bool) -> Result<Option<String>, ()> {
        let locked = self.tempo_locked();
        let was = tempo_key(self.song.room());
        let label = if undo {
            self.song.undo()
        } else {
            self.song.redo()
        };
        if locked && label.is_some() && tempo_key(self.song.room()) != was {
            if undo {
                self.song.redo();
            } else {
                self.song.undo();
            }
            self.tempo_refused();
            return Err(());
        }
        Ok(label)
    }

    /// song.js followTempo while locked: the tempo from outside is held (true: it was).
    pub(crate) fn hold_tempo(&mut self, bpm: f64, label: &str) -> bool {
        if !self.tempo_locked() {
            self.record.tempo_held = None;
            return false;
        }
        self.record.tempo_held = Some((bpm, label.to_string()));
        true
    }

    /// Every frame (sync.js frame's releaseFollow): a tempo held through a recording lands
    /// once it ends.
    pub(crate) fn release_tempo(&mut self) {
        if self.record.tempo_held.is_none() || self.tempo_locked() {
            return;
        }
        if let Some((bpm, label)) = self.record.tempo_held.take() {
            self.follow_tempo(bpm, &label);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_armed_audio_track_locks_while_recording() {
        let audio = |l: usize| l == 1;
        assert!(recording_audio(true, &[0, 1], audio));
        assert!(!recording_audio(true, &[0], audio));
        assert!(!recording_audio(false, &[1], audio));
    }

    #[test]
    fn the_key_moves_with_bpm_ramp_and_points_only() {
        let a = crate::app::cmd(r#"{"tempo":{"bpm":120,"sig":[4,4]}}"#);
        let b = crate::app::cmd(r#"{"tempo":{"bpm":120,"sig":[3,4]}}"#);
        let c = crate::app::cmd(r#"{"tempo":{"bpm":121}}"#);
        assert_eq!(tempo_key(&a), tempo_key(&b));
        assert_ne!(tempo_key(&a), tempo_key(&c));
    }
}
