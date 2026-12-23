//! Recording in the native app (N6), as the page records (app.js record, endRecording,
//! recordMidi, captureMidi, setCountIn; song.js addRecordings; midi-input.js; session.js's
//! slot recording; autocap.js).
//!
//! - `notes.rs` notes played: loop passes, the punch, held notes, controllers into lanes,
//!   Capture MIDI's tempo, the record quantisation, the computer keyboard's keys (tested);
//! - `takes.rs` audio takes: loop recording's passes as takes, a slot's passes, a stretch cut
//!   from the engine's recordings (tested);
//! - `autocap.rs` Capture Automation's memory of the moves made while not recording;
//! - this file: what the Workspace keeps between frames ([`Recorder`]);
//! - `work.rs` (a child of `app`): the commands (`record` R/F9, `countin` Shift+C,
//!   `midi-overdub`, `capture-midi` Ctrl+Shift+C, `computer-midi` Ctrl+Shift+K,
//!   `capture-automation` Ctrl+Alt+A, `session-record`), the transport bar's buttons, the
//!   takes landing as clips, MIDI from the keyboards and the computer keyboard, and Session
//!   slot recording.
//!
//! Everything recorded lands as ripple-song commands, one undo step a take: `setFile` (the
//! take kept with the song as 48 kHz 32-bit float WAV) and `addClip`, or `addTakeGroup` and
//! `setTrack takeLanes` for loop recording's passes; `recordMidi` (overdub: `merge`),
//! `captureLoop`, `captureSlots`, `setSlot` and `recordSlot` for slots.

pub mod autocap;
pub mod midi_setup;
pub mod mpe;
pub mod notes;
pub mod takes;
pub mod tempolock;

use notes::{ControlEvent, NoteEvent};

/// The commands this module runs.
pub const USABLE: [&str; 10] = [
    "record",
    "mpe-input",
    "countin",
    "midi-overdub",
    "capture-midi",
    "computer-midi",
    "capture-automation",
    "capture-automation-bars",
    "session-record",
    "take-lanes",
];

/// An arrangement recording under way (app.js `ui.recording`).
#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    /// Where it began, song seconds.
    pub from: f64,
    /// The loop while it records (frames), if on.
    pub looped: Option<(u64, u64)>,
    /// The punch locators (s): -inf and +inf when off.
    pub punch: (f64, f64),
}

/// A Session slot recording (session.js `recs`).
#[derive(Clone, Debug, PartialEq)]
pub struct SlotRec {
    pub lane: usize,
    /// The scene's id and row.
    pub scene: String,
    pub row: usize,
    /// From this frame (the launch line it began on).
    pub at: u64,
    /// To this frame, once asked to end.
    pub end: Option<u64>,
    pub midi: bool,
    /// Loop recording (a record length with Takes on): each pass this many frames is a take.
    pub pass: Option<u64>,
}

/// A note the computer keyboard holds: its key, pitch and the tracks it went to.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub key: egui::Key,
    pub pitch: u8,
    pub lanes: Vec<usize>,
}

/// Capture MIDI's memory: note events kept, recording or not.
const HISTORY: usize = 4096;
const HISTORY_S: f64 = 600.0;

/// A note played lately: when, whether the transport ran, and which tracks heard it.
#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    pub e: NoteEvent,
    pub playing: bool,
    pub lanes: Vec<usize>,
}

/// What recording keeps between frames (none of it saved with the song).
#[derive(Debug)]
pub struct Recorder {
    /// Count-in bars: 0, 1 or 2 (Shift+C).
    pub count_in: u8,
    /// MIDI Arrangement Overdub: recording over a MIDI clip adds to it.
    pub overdub: bool,
    /// The record quantisation, an index of [`notes::REC_QUANTS`].
    pub rec_quant: usize,
    /// The computer keyboard plays notes (Ctrl+Shift+K), its octave's C and velocity.
    pub computer: bool,
    pub octave: u8,
    pub velocity: u8,
    pub held: Vec<Held>,
    /// The arrangement recording under way.
    pub rec: Option<Rec>,
    /// The transport has been seen playing since it began (stopping it then ends it).
    pub started: bool,
    /// Notes and controllers played since recording began (arrangement or slots).
    pub events: Vec<NoteEvent>,
    pub controls: Vec<ControlEvent>,
    /// The notes' own expression played meanwhile (MPE, polyphonic aftertouch; N7e).
    pub exprs: Vec<mpe::ExprEvent>,
    /// MPE input on (the setting; `mpe-input`).
    pub mpe: bool,
    /// Whether events are being written down.
    pub writing: bool,
    /// The notes played lately (Capture MIDI).
    pub history: Vec<Played>,
    /// Session slot recordings.
    pub slots: Vec<SlotRec>,
    /// The engine's recordings taken while slots record (a long one comes in several).
    pub slot_takes: Vec<ripple_bridge::Take>,
    /// The engine's record switch is on for slot recordings.
    pub slot_engine: bool,
    /// The MIDI targets last sent (the armed instrument tracks).
    pub targets: Vec<usize>,
    /// Capture Automation's memory.
    pub autocap: autocap::AutoCap,
    /// The steady clock (s) for the computer keyboard's events: the bridge's MIDI clock on
    /// the desktop.
    pub clock: fn() -> f64,
    /// A tempo from outside (Link, MIDI clock in) held while the tempo is locked (N7f:
    /// song.js followHeld), and the step's label.
    pub tempo_held: Option<(f64, String)>,
}

fn wall() -> f64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        ripple_bridge::midi_in::wall_seconds()
    }
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() / 1000.0
    }
}

impl Default for Recorder {
    fn default() -> Self {
        Recorder {
            count_in: 0,
            overdub: false,
            rec_quant: 0,
            computer: false,
            octave: 60,
            velocity: 100,
            held: Vec::new(),
            rec: None,
            started: false,
            events: Vec::new(),
            controls: Vec::new(),
            exprs: Vec::new(),
            mpe: false,
            writing: false,
            history: Vec::new(),
            slots: Vec::new(),
            slot_takes: Vec::new(),
            slot_engine: false,
            targets: Vec::new(),
            autocap: autocap::AutoCap::default(),
            clock: wall,
            tempo_held: None,
        }
    }
}

impl Recorder {
    /// The record quantisation's grid in beats (0: as played).
    pub fn grid(&self) -> f64 {
        notes::REC_QUANTS.get(self.rec_quant).map_or(0.0, |q| q.1)
    }

    /// The count-in's label on its button.
    pub fn count_in_label(&self) -> String {
        match self.count_in {
            0 => "Count-in".into(),
            1 => "1 bar".into(),
            n => format!("{n} bars"),
        }
    }

    /// A note event played on `lanes` (a keyboard, the computer keyboard): written down while
    /// recording, and kept for Capture MIDI.
    pub fn note(&mut self, e: NoteEvent, playing: bool, lanes: Vec<usize>) {
        if self.writing {
            self.events.push(e);
        }
        self.history.push(Played { e, playing, lanes });
        if self.history.len() > HISTORY || e.w - self.history[0].e.w > HISTORY_S {
            let mut from = if self.history.len() > HISTORY {
                self.history.len() - HISTORY * 3 / 4
            } else {
                0
            };
            while from < self.history.len() && e.w - self.history[from].e.w > HISTORY_S {
                from += 1;
            }
            self.history.drain(..from);
        }
    }

    /// A controller played: written down while recording.
    pub fn control(&mut self, c: ControlEvent) {
        if self.writing {
            self.controls.push(c);
        }
    }

    /// A note's own expression played: written down while recording.
    pub fn expr(&mut self, e: mpe::ExprEvent) {
        if self.writing && self.exprs.len() < 1 << 20 {
            self.exprs.push(e);
        }
    }

    /// Starts writing down what is played.
    pub fn start_writing(&mut self) {
        self.writing = true;
        self.events.clear();
        self.controls.clear();
        self.exprs.clear();
    }

    /// Stops writing down (once neither the arrangement nor a slot records).
    pub fn stop_writing(&mut self) {
        if self.rec.is_none() && self.slots.is_empty() {
            self.writing = false;
        }
    }

    /// midi-input.js capture: the last phrase played: back from the last note-on while the
    /// transport was as it was then, the note-offs after it too; and whether it was played
    /// with the transport running. They are let go (a second Capture captures nothing new).
    /// None when no note was played.
    pub fn capture(&mut self) -> Option<(Vec<Played>, bool)> {
        let end = self.history.iter().rposition(|p| p.e.v > 0)?;
        let mode = self.history[end].playing;
        let mut start = end;
        while start > 0 && self.history[start - 1].playing == mode {
            start -= 1;
        }
        let mut stop = end;
        while stop + 1 < self.history.len() && self.history[stop + 1].playing == mode {
            stop += 1;
        }
        let got = self.history[start..=stop].to_vec();
        self.history.drain(..=stop);
        Some((got, mode))
    }

    /// Forgets what was played (a new song).
    pub fn forget(&mut self) {
        let keep = (self.count_in, self.overdub, self.rec_quant, self.computer);
        let mpe = self.mpe;
        *self = Recorder::default();
        (self.count_in, self.overdub, self.rec_quant, self.computer) = keep;
        self.mpe = mpe;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(p: u8, v: u8, w: f64) -> NoteEvent {
        NoteEvent {
            p,
            v,
            t: w,
            w,
            id: 0,
        }
    }

    #[test]
    fn capture_takes_the_last_phrase() {
        let mut r = Recorder::default();
        r.note(e(60, 100, 0.0), true, vec![0]);
        r.note(e(60, 0, 0.5), true, vec![0]);
        // The transport stopped: a new phrase.
        r.note(e(62, 100, 20.0), false, vec![0]);
        r.note(e(62, 0, 20.4), false, vec![0]);
        let (got, playing) = r.capture().expect("a phrase");
        assert!(!playing);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].e.p, 62);
        assert!(r.capture().is_none(), "taken");
        assert!(!r.writing && r.events.is_empty());
        r.start_writing();
        r.note(e(64, 100, 21.0), true, vec![0]);
        assert_eq!(r.events.len(), 1);
        assert_eq!(r.count_in_label(), "Count-in");
        r.count_in = 2;
        assert_eq!(r.count_in_label(), "2 bars");
        r.rec_quant = 4;
        assert_eq!(r.grid(), 0.25);
    }
}
