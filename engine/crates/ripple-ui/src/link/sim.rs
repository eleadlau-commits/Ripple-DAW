//! The null engine's controllers, MIDI outputs and Link (tests): controller messages queued as
//! a MIDI input would hand them over, what went out to which output, the sync settings last
//! set, and a Link session whose peers and news the test chooses.

use ripple_bridge::{ControlMsg, LinkEvent, Mapped, SyncSettings, SyncState};

#[derive(Debug, Default)]
pub struct SimSync {
    /// A sync side to talk to (the desktop's); off, the bridge has none (as the browser's).
    pub present: bool,
    /// Controller messages waiting for the UI.
    pub controls: Vec<ControlMsg>,
    /// The messages mappings take, as last told.
    pub mapped: Vec<Mapped>,
    /// MIDI sent: (output, bytes).
    pub sent: Vec<(String, Vec<u8>)>,
    /// The sync settings last set (None: never).
    pub settings: Option<SyncSettings>,
    /// The song's tempos sent to the session.
    pub tempos: Vec<f64>,
    /// Link's news waiting for the UI.
    pub events: Vec<LinkEvent>,
    /// The other apps in the session (while Link is on).
    pub peers: usize,
    /// The session's tempo.
    pub bpm: Option<f64>,
    /// The MIDI outputs found.
    pub outputs: Vec<String>,
}

impl SimSync {
    /// A desktop-like sync side with these MIDI outputs.
    pub fn desktop(outputs: &[&str]) -> SimSync {
        SimSync {
            present: true,
            outputs: outputs.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    pub(crate) fn set(&mut self, s: &SyncSettings) {
        self.settings = Some(s.clone());
    }

    pub(crate) fn status(&self) -> Option<SyncState> {
        if !self.present {
            return None;
        }
        let s = self.settings.clone().unwrap_or_default();
        Some(SyncState {
            link: s.link,
            peers: if s.link { self.peers } else { 0 },
            bpm: self
                .bpm
                .or_else(|| self.tempos.last().copied())
                .unwrap_or(120.0),
            error: None,
            outputs: self.outputs.clone(),
            clock: s.clock_out && !self.outputs.is_empty(),
        })
    }

    /// A controller message, as a MIDI input hands it over.
    pub fn press(&mut self, m: ControlMsg) {
        self.controls.push(m);
    }
}
