//! Anticipative processing (Live's approach for tracks nothing live reaches): while the song
//! rolls, the tracks that only play the arrangement are rendered one callback ahead on the
//! worker pool, in the time between two callbacks, and the next callback only commits them
//! (their faders, sends and sums, in the routing order) beside the few tracks that must be
//! live.
//!
//! **Which tracks.** A track (not a return) with clips or an instrument is rendered ahead when
//! nothing live reaches it and
//! nothing reads it while it runs: it is not armed or monitoring, has no Audio From, no MIDI
//! From or To and no tracks hearing its MIDI, no sidechain keys and no track listening to its
//! taps, no tracks of its own (a group plays what they send it, in the same block), and its
//! session is idle. A track a command names stays live for [`HOLD`] frames after (an arm, a
//! device turned, a note played from the page, a mapping): what it is sent is heard in the
//! next block, and while it is being played with it costs the callback as it always did.
//!
//! **The block.** It is the next callback's, predicted from this one's length and the
//! transport ([`one_block`]): one block that rolls, with no loop end, tempo change or phase
//! nudge inside it. The same render runs on the same frames as the live engine would run them,
//! in the same order per track (render, commit, render...), so the mix is bit for bit the one
//! the engine makes on one thread. Commands that would reshape the block (the transport, the
//! tempo, the loop, launching a session clip) wait for the next callback while tracks are
//! ahead ([`reshapes`]), and the callback after runs live, so nothing is heard out of place.
//!
//! **Real time.** The ring of each track is its lane (one block deep, the buffers the workers
//! already render into), the list of tracks is sized with the engine, and the batch's context
//! lives in the engine: nothing allocates. The callback first finishes what the workers have
//! not ([`crate::pool::Pool::finish`]: a track not ready is rendered inline then, so nothing
//! is ever silent), then applies its commands.

use crate::Command;

/// How long a track stays live after a command names it: one second.
pub const HOLD: u64 = crate::SAMPLE_RATE as u64;

/// What a command reaches, for [`HOLD`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    /// Nothing that is rendered ahead (the master, the cue, the returns, the clock).
    Nothing,
    /// One track (or one of its rack's chains).
    Track(usize),
    /// Possibly any track.
    All,
}

/// What a command reaches.
pub fn touches(c: &Command) -> Touch {
    use Command as C;
    match c {
        C::SetMasterGain(_)
        | C::SetMasterEq(_)
        | C::SetMasterComp(_)
        | C::SetLimiter(_)
        | C::ResetLoudness
        | C::SetMetronome(_)
        | C::SetCountIn(_)
        | C::SetRecording(_)
        | C::SetPunch { .. }
        | C::SetCue { .. }
        | C::SetCueOutput(_)
        | C::SetReturnGain { .. }
        | C::SetReturnPan { .. }
        | C::SetReturnMute { .. }
        | C::SetTaps(_)
        | C::SeedSession(_)
        | C::SetCrossfader(_) => Touch::Nothing,
        // The transport's: they wait for a callback with nothing ahead ([`reshapes`]).
        C::Play
        | C::Stop
        | C::Seek(_)
        | C::NudgePhase(_)
        | C::SetLoop(_)
        | C::SetTempo { .. }
        | C::SetTempoMap(_)
        | C::Retime { .. }
        | C::BackToArrangement => Touch::Nothing,
        C::SetTrackGain { track, .. }
        | C::SetTrackPan { track, .. }
        | C::SetTrackMute { track, .. }
        | C::SetTrackSendsOnly { track, .. }
        | C::SetTrackSolo { track, .. }
        | C::AddClip { track, .. }
        | C::AddWarpedClip { track, .. }
        | C::RemoveClip { track, .. }
        | C::MoveClip { track, .. }
        | C::SetTrackInput { track, .. }
        | C::SetTrackArm { track, .. }
        | C::SetTrackMonitor { track, .. }
        | C::SetTrackSend { track, .. }
        | C::SetSendPre { track, .. }
        | C::SetTrackEq { track, .. }
        | C::SetTrackComp { track, .. }
        | C::SetTrackSaturator { track, .. }
        | C::SetTrackGate { track, .. }
        | C::SetTrackUtility { track, .. }
        | C::SetTrackOutput { track, .. }
        | C::SetSidechain { track, .. }
        | C::SetTrackEffect { track, .. }
        | C::SetTrackEffectMemory { track, .. }
        | C::SetTrackChain { track, .. }
        | C::AddMidiClip { track, .. }
        | C::RemoveMidiClip { track, .. }
        | C::MoveMidiClip { track, .. }
        | C::SetInstrument { track, .. }
        | C::NoteOn { track, .. }
        | C::Launch { track, .. }
        | C::SetSlot { track, .. }
        | C::LaunchSlot { track, .. }
        | C::Repeat { track, .. }
        | C::SetPluginAutomation { track, .. }
        | C::SetPlugin { track, .. }
        | C::NoteOff { track, .. }
        | C::Control { track, .. }
        | C::Played { track, .. }
        | C::SetInstrumentKind { track, .. }
        | C::SetSampler { track, .. }
        | C::SetSamplerZone { track, .. }
        | C::SetSamplerZoneSample { track, .. }
        | C::SetWavetable { track, .. }
        | C::SetDrift { track, .. }
        | C::SetFm { track, .. }
        | C::SetSynth3 { track, .. }
        | C::SetWavetableTable { track, .. }
        | C::SetInstrumentSample { track, .. }
        | C::SetSamplerSample { track, .. }
        | C::SetDrumPad { track, .. }
        | C::SetDrumPadSample { track, .. }
        | C::SetMidiFx { track, .. }
        | C::Audition { track, .. }
        | C::SetDevice { track, .. }
        | C::SetDeviceParams { track, .. }
        | C::SetDeviceOrder { track, .. }
        | C::SetDeviceMemory { track, .. }
        | C::SetChainLayout { track, .. }
        | C::SetChainInstrument { track, .. }
        | C::SetUnitInstrument { track, .. }
        | C::SetRackLayout { track, .. }
        | C::SetAutomation { track, .. }
        | C::SetSidechainSource { track, .. }
        | C::SetAudioFrom { track, .. }
        | C::SetMidiFrom { track, .. }
        | C::SetMidiTo { track, .. }
        | C::SetCrossfade { track, .. }
        | C::SetTrackExtOut { track, .. }
        | C::SetTrackActive { track, .. } => {
            Touch::Track(crate::racks::chain_of(*track).map_or(*track, |(t, _)| t))
        }
        // Anything else (a command added later) may reach any track.
        #[allow(unreachable_patterns)]
        _ => Touch::All,
    }
}

/// Whether a command changes where the next block starts, how long it is or what the session
/// plays in it: while tracks are rendered ahead, it waits for the next callback (and everything
/// queued after it, so the order holds), which then runs live.
pub fn reshapes(c: &Command) -> bool {
    use Command as C;
    matches!(
        c,
        C::Play
            | C::Stop
            | C::Seek(_)
            | C::NudgePhase(_)
            | C::SetLoop(_)
            | C::SetTempo { .. }
            | C::SetTempoMap(_)
            | C::Retime { .. }
            | C::Launch { .. }
            | C::LaunchSlot { .. }
            | C::BackToArrangement
            | C::RemoveAllClips
    )
}

/// Whether the next callback, `n` frames from `position` while the song rolls, is one block
/// the tracks can be rendered for ahead: no longer than a block, and no loop end, waiting tempo
/// change (`retime_at`) or phase nudge inside it that would split it or move the playhead.
pub fn one_block(
    n: usize,
    max_block: usize,
    position: u64,
    loop_range: Option<(u64, u64)>,
    nudge: i64,
    retime_at: Option<u64>,
) -> bool {
    if n == 0 || n > max_block || nudge != 0 {
        return false;
    }
    let end = position + n as u64;
    if let Some((_, b)) = loop_range {
        // A loop end inside the block splits it; one on its last frame wraps after it.
        if position < b && b < end {
            return false;
        }
    }
    !retime_at.is_some_and(|at| at < end)
}

/// How it went: blocks with tracks rendered ahead, the tracks so rendered (summed over the
/// blocks), and blocks whose callback came out another length than predicted (its tracks
/// ahead were heard cut or padded with silence).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AheadStats {
    pub blocks: u64,
    pub tracks: u64,
    pub missed: u64,
}

/// The engine's anticipative state (made with it, on the control side).
pub(crate) struct Ahead {
    /// Rendering ahead is on ([`crate::Engine::set_anticipative`]).
    pub on: bool,
    /// Per track: rendered for the coming block (its lane and its pending slot hold it).
    pub ready: Vec<bool>,
    /// Some tracks are rendered for the coming block: `n` frames from `from`.
    pub pending: bool,
    pub n: usize,
    pub from: u64,
    /// Per track, the engine clock until which it stays live; and for every track.
    pub live_until: Vec<u64>,
    pub all_live_until: u64,
    pub stats: AheadStats,
    /// The batch the workers run (its address is handed to the pool).
    pub batch: Box<crate::AheadBatch>,
    /// A routing level's tracks that are not ahead (room for every track).
    pub live: Vec<usize>,
}

impl Ahead {
    pub fn new(all: usize) -> Self {
        Ahead {
            on: false,
            ready: vec![false; all],
            pending: false,
            n: 0,
            from: 0,
            live_until: vec![0; all],
            all_live_until: 0,
            stats: AheadStats::default(),
            batch: Box::new(crate::AheadBatch::new(all)),
            live: Vec::with_capacity(all),
        }
    }

    /// Keeps what a command reaches live for [`HOLD`] frames from `clock`.
    pub fn touch(&mut self, c: &Command, clock: u64) {
        match touches(c) {
            Touch::Nothing => {}
            Touch::Track(t) => {
                if let Some(u) = self.live_until.get_mut(t) {
                    *u = clock + HOLD;
                }
            }
            Touch::All => self.all_live_until = clock + HOLD,
        }
    }

    /// Whether track `t` may be rendered ahead at `clock` (no command named it lately).
    pub fn untouched(&self, t: usize, clock: u64) -> bool {
        clock >= self.all_live_until && self.live_until.get(t).is_some_and(|&u| clock >= u)
    }

    /// Forgets the tracks rendered for the coming block (they were heard, or are lost).
    pub fn clear_ready(&mut self) {
        let b = &self.batch;
        for &t in &b.list[..b.count] {
            self.ready[t] = false;
        }
        self.pending = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_predicted_only_when_nothing_splits_it() {
        assert!(one_block(128, 1024, 0, None, 0, None));
        assert!(!one_block(0, 1024, 0, None, 0, None));
        assert!(
            !one_block(2048, 1024, 0, None, 0, None),
            "longer than a block"
        );
        assert!(!one_block(128, 1024, 0, None, 5, None), "a nudge under way");
        // A loop end inside splits; on the last frame it wraps after the block.
        assert!(!one_block(128, 1024, 1000, Some((0, 1100)), 0, None));
        assert!(one_block(128, 1024, 1000, Some((0, 1128)), 0, None));
        assert!(
            one_block(128, 1024, 2000, Some((0, 1100)), 0, None),
            "past the loop"
        );
        // A tempo change waiting inside the block (or already due).
        assert!(!one_block(128, 1024, 1000, None, 0, Some(1050)));
        assert!(!one_block(128, 1024, 1000, None, 0, Some(900)));
        assert!(one_block(128, 1024, 1000, None, 0, Some(1128)));
    }

    #[test]
    fn commands_reach_their_track_or_its_rack() {
        let c = Command::SetTrackGain {
            track: 3,
            gain: 0.5,
        };
        assert_eq!(touches(&c), Touch::Track(3));
        let lane = crate::racks::chain_lane(5, 2);
        let c = Command::SetChainInstrument {
            track: lane,
            inst: None,
        };
        assert_eq!(touches(&c), Touch::Track(5));
        assert_eq!(touches(&Command::SetMasterGain(1.0)), Touch::Nothing);
        // Turning one track off or on keeps only that track live, not the whole set.
        let c = Command::SetTrackActive {
            track: 7,
            active: false,
            rings: None,
        };
        assert_eq!(touches(&c), Touch::Track(7));
        assert!(reshapes(&Command::Seek(0)));
        assert!(!reshapes(&c));
        let mut a = Ahead::new(8);
        a.touch(
            &Command::SetTrackArm {
                track: 2,
                arm: true,
            },
            1000,
        );
        assert!(!a.untouched(2, 1000 + HOLD - 1));
        assert!(a.untouched(2, 1000 + HOLD));
        assert!(a.untouched(3, 1000));
    }
}
