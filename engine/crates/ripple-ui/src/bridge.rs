//! The engine, as the UI sees it.
//!
//! The UI talks to the engine only through [`EngineBridge`]. The real bridges (the desktop's,
//! on ripple-native; the browser's, on today's AudioWorklet engine) live in their own crate
//! (`ripple-bridge`, written alongside this one); this module is the seam where that crate's
//! trait replaces this one. [`NullBridge`] plays nothing: it keeps the transport's state and
//! moves the playhead with the clock, for tests, the bench and until the real bridge is wired.
//!
//! What the UI assumes of the engine (listed in the PR):
//! - it is given the whole song once ([`EngineBridge::load`]) and then every change as the op
//!   log ripple-song wrote ([`EngineBridge::song_changed`]); it never edits the song;
//! - the transport is play, stop and seek in seconds, and reads back as a [`Transport`];
//! - it is polled once a frame ([`EngineBridge::poll`]), never blocks the UI, and answers
//!   from what it last heard from the audio thread.

use ripple_song::song::Op;
use ripple_song::Song;

/// What the transport is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    pub playing: bool,
    /// The playhead, in seconds from the song's start.
    pub seconds: f64,
}

/// The engine, behind one small interface.
pub trait EngineBridge {
    /// A song was opened (or made new): the engine plays this one from now on.
    fn load(&mut self, song: &Song);
    /// The song changed by these ops (ripple-song's log, in order; undo and redo included).
    fn song_changed(&mut self, song: &Song, ops: &[Op]);
    fn play(&mut self);
    fn stop(&mut self);
    /// Moves the playhead (playing or not).
    fn seek(&mut self, seconds: f64);
    /// Once a frame: `dt` seconds since the last.
    fn poll(&mut self, dt: f64);
    fn transport(&self) -> Transport;
    /// A short name for the status line ("No audio (null engine)", "ASIO: ...").
    fn describe(&self) -> String;
}

/// An engine that plays nothing: the transport's state, the playhead moved by the clock, and a
/// count of what it was sent (tests read it).
#[derive(Clone, Debug, Default)]
pub struct NullBridge {
    pub transport: Transport,
    pub loads: usize,
    pub ops_seen: usize,
}

impl EngineBridge for NullBridge {
    fn load(&mut self, _song: &Song) {
        self.loads += 1;
        self.transport = Transport::default();
    }
    fn song_changed(&mut self, _song: &Song, ops: &[Op]) {
        self.ops_seen += ops.len();
    }
    fn play(&mut self) {
        self.transport.playing = true;
    }
    fn stop(&mut self) {
        self.transport.playing = false;
    }
    fn seek(&mut self, seconds: f64) {
        self.transport.seconds = seconds.max(0.0);
    }
    fn poll(&mut self, dt: f64) {
        if self.transport.playing && dt.is_finite() && dt > 0.0 {
            self.transport.seconds += dt;
        }
    }
    fn transport(&self) -> Transport {
        self.transport
    }
    fn describe(&self) -> String {
        "No audio (null engine)".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_null_bridge_keeps_time_only_while_playing() {
        let mut b = NullBridge::default();
        b.poll(1.0);
        assert_eq!(b.transport().seconds, 0.0);
        b.play();
        b.poll(0.5);
        b.poll(0.25);
        assert!(b.transport().playing);
        assert_eq!(b.transport().seconds, 0.75);
        b.stop();
        b.poll(1.0);
        b.seek(-3.0);
        assert_eq!(b.transport(), Transport::default());
    }
}
