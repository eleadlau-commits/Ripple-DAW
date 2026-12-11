//! Lining an offline render up with the timeline (export delay compensation).
//!
//! Delay compensation holds every track back until the latest one is ready, so the whole song
//! reaches the master [`Engine::latency`] frames late; the master's own chain (its look-ahead
//! limiter, its devices) adds more. Live playback doesn't mind (everything is late together),
//! but an export has to start on its first frame: a render skips [`Engine::render_latency`]
//! frames, and a stem (a tap after a track's fader) skips [`Engine::tap_latency`], which is
//! where that track meets the others. Read them once the song's commands are in (after one
//! call to `process`).

use crate::routing::Tap;
use crate::{master, Engine, RETURN_LANE};

impl Engine {
    /// Frames the master's own chain makes the sound late: its free device chain's delays
    /// when it has one, else the fixed limiter's look-ahead while it is on (an offline engine
    /// always looks ahead).
    pub fn master_latency(&self) -> u32 {
        if self.master_units.on {
            self.master_units.latency() as u32
        } else if self.limiter.on() {
            master::LOOKAHEAD as u32
        } else {
            0
        }
    }

    /// How late the master's output is against the timeline: the tracks' compensated delay
    /// and the master chain's own.
    pub fn render_latency(&self) -> u32 {
        self.latency().saturating_add(self.master_latency())
    }

    /// How late a stem tapped on `lane` (as commands name tracks; return r is
    /// `RETURN_LANE + r`) is against the timeline: where its sound meets the rest of the mix,
    /// at its group or at the master. 0 for a lane the engine doesn't have.
    pub fn tap_latency(&self, lane: usize) -> u32 {
        let (nt, rt) = (self.config.tracks, &self.routing);
        let ti = match lane.checked_sub(RETURN_LANE) {
            Some(r) if r < self.config.returns => nt + r,
            None if lane < nt => lane,
            _ => return 0,
        };
        match rt.outputs[ti] {
            Some(g) if ti < nt => rt.lateness(g, Tap::PreFx),
            _ => rt.latency,
        }
    }
}
