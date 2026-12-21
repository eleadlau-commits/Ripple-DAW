//! Anticipative processing (Live's approach for tracks nothing live reaches): while the song
//! rolls, the tracks that only play the arrangement are rendered one callback (or several)
//! ahead on the worker pool, in the time between two callbacks, and the next callback only commits them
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
//! **Several blocks deep (M23).** With [`crate::Engine::set_anticipative_depth`] the tracks go
//! up to [`MAX_DEPTH`] blocks ahead (the desktop asks for up to 10.7 ms, four blocks at most: [`default_depth`]), so
//! a gap in which the workers fall behind (another program, a burst of notes) is made up in the
//! next gaps instead of on the audio thread. The blocks are predicted together ([`predict`]:
//! up to the loop's end, a waiting tempo change or a nudge), and a track's are rendered one
//! after another, each followed by the fader step its commit makes, so its state runs exactly
//! as on one thread. A track goes one block deep when it has an audio input (arming it is
//! heard in the next block), and every track does while any is armed or monitoring. A command
//! to a track is heard after the blocks it already has; the transport's wait for every track's.
//!
//! **Real time.** Each track's ring (four channels of [`ring_frames`] frames, the blocks end to
//! end, and what each commit needs) is made with the engine, as is the list of jobs; the
//! batch's context lives in the engine: nothing allocates. The callback first
//! [pauses](crate::pool::Pool::pause) the workers: the jobs of the block it plays are finished
//! (a track not reached is rendered then, so nothing is ever silent), each worker finishes the
//! block it is on, and the deeper blocks wait for the next gap. Then it applies its commands.

use crate::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// Spins a deep job waits for its track's previous block before it starts yielding its core
/// (M24 referee; a few µs).
const YIELD_SPINS: u32 = 4096;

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
        | C::Ack(_)
        | C::SetPunch { .. }
        | C::SetCue { .. }
        | C::SetCueOutput(_)
        | C::SetReturnGain { .. }
        | C::SetReturnPan { .. }
        | C::SetReturnMute { .. }
        | C::SetTaps(_)
        | C::SeedSession(_)
        | C::SetCrossfader(_)
        // The tracks move as they are: nothing about one changes.
        | C::Relane(_) => Touch::Nothing,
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
        | C::SetPluginKey { track, .. }
        | C::SetPluginOut { track, .. }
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
            // The rings and jobs are per track: the tracks move once none is ahead.
            | C::Relane(_)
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

/// The most blocks a track is rendered ahead ([`crate::Engine::set_anticipative_depth`]).
pub const MAX_DEPTH: usize = 8;

/// The most frames of each channel a track's ring holds (its blocks ahead, end to end): with
/// 128-frame blocks, eight; with 2,048, one. A callback longer than this runs live.
pub const RING_FRAMES: usize = 2048;

/// Each track's ring for an engine of blocks up to `max_block` frames.
pub fn ring_frames(max_block: usize) -> usize {
    (MAX_DEPTH * max_block).min(RING_FRAMES)
}

/// How many blocks of `n` frames a ring of `ring` frames holds (at most [`MAX_DEPTH`]).
pub fn ring_depth(n: usize, ring: usize) -> usize {
    ring.checked_div(n).map_or(0, |d| d.min(MAX_DEPTH))
}

/// The most blocks the depth grows by past what was asked, while the workers fall behind
/// ([`Adapt`], M25).
pub const ADAPT_EXTRA: usize = 2;

/// How long rendering ahead must go without falling behind before the depth comes back one
/// block toward what was asked: two seconds (frames).
pub const CALM: u64 = 2 * crate::SAMPLE_RATE as u64;

/// Blocks plug-ins in other processes missed while rendered ahead (a sandboxed plug-in's child
/// too slow: [`note_late`]), in this process so far.
static LATE: AtomicU64 = AtomicU64::new(0);

/// Says a block rendered ahead (on a worker, between callbacks) missed its plug-in's answer, so
/// the depth grows ([`Adapt`]). Real-time safe (one atomic add).
pub fn note_late() {
    LATE.fetch_add(1, Ordering::Relaxed);
}

/// The depth that adapts (M25; the M23 and M24 referees' suggestion): what was asked, plus up
/// to [`ADAPT_EXTRA`] blocks (when more than one was asked) while the workers fall behind (a callback found a track's block
/// not rendered yet) or a plug-in rendered ahead misses blocks ([`note_late`]); one block back
/// after each [`CALM`] without either. Commands to tracks ahead are heard that much later only
/// while the machine needs it. Pure: the engine feeds it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Adapt {
    /// Blocks past the asked depth now.
    pub extra: usize,
    /// The clock (frames) of the last fall-behind, or of the last step back.
    pub since: u64,
    /// [`note_late`]'s count when last looked at.
    pub late_seen: u64,
}

impl Adapt {
    /// At a callback's start, at `clock`: whether the workers were `behind`, and the count of
    /// late blocks ahead so far (`late`).
    pub fn update(&mut self, clock: u64, behind: bool, late: u64) {
        let missed = behind || late != self.late_seen;
        self.late_seen = late;
        if missed {
            self.extra = (self.extra + 1).min(ADAPT_EXTRA);
            self.since = clock;
        } else if self.extra > 0 && clock.saturating_sub(self.since) >= CALM {
            self.extra -= 1;
            self.since = clock;
        }
    }

    /// The depth to render at, asked for `asked`: one block asked stays one (a command to a
    /// track ahead is then heard in the next block, always).
    pub fn depth(&self, asked: usize) -> usize {
        match asked {
            0 | 1 => asked,
            _ => (asked + self.extra).min(MAX_DEPTH),
        }
    }
}

/// [`note_late`]'s count.
pub fn late_count() -> u64 {
    LATE.load(Ordering::Relaxed)
}

/// The frames of each channel of a track's ring for blocks of `block` frames, rendered up to
/// `depth` blocks ahead and the depth's growth ([`ADAPT_EXTRA`]), in an engine of blocks up to
/// `max_block` (M25: rings by use, the M23 referee's suggestion 4): no more than
/// [`ring_frames`] of `max_block`, and one block at least.
pub fn ring_for(depth: usize, block: usize, max_block: usize) -> usize {
    let block = block.clamp(1, max_block.max(1));
    let blocks = (depth.max(1) + ADAPT_EXTRA).min(MAX_DEPTH);
    (blocks * block)
        .min(ring_frames(max_block))
        .max(block.min(RING_FRAMES))
}

/// The most blocks [`default_depth`] asks for.
pub const DEFAULT_MAX_DEPTH: usize = 4;

/// The depth the desktop app asks for at a buffer of `block` frames: up to 10.7 ms of audio
/// (512 frames) rendered ahead, two blocks at least and [`DEFAULT_MAX_DEPTH`] at most (5.3 ms
/// at 64 frames, 2.7 ms at 32). A command to a track that is ahead (and the transport, while
/// tracks are ahead) is heard that much later at most.
///
/// Four, not eight (the M23 referee): at 64 frames under load, eight blocks missed the
/// deadline two to five times as often as four (the callback waits for each worker to finish
/// the block it is on, and with eight queued they are nearly always on one), four already made
/// up the gaps one block couldn't, and a quiet machine measured them the same. Eight also
/// doubled the latency of a command to a track ahead.
pub fn default_depth(block: usize) -> usize {
    (512 / block.max(1)).clamp(2, DEFAULT_MAX_DEPTH)
}

/// The starts of the next blocks of `n` frames from `position` that can be rendered ahead,
/// written to `out` (as many as fit, `out.len()` at most): each must be one block
/// ([`one_block`]), and the blocks stop at the one that ends on the loop's end (the loop wraps
/// after it, letting go of the tracks' notes, on the audio thread). How many.
pub fn predict(
    n: usize,
    max_block: usize,
    position: u64,
    loop_range: Option<(u64, u64)>,
    nudge: i64,
    retime_at: Option<u64>,
    out: &mut [u64],
) -> usize {
    let mut p = position;
    for (k, o) in out.iter_mut().enumerate() {
        if !one_block(n, max_block, p, loop_range, nudge, retime_at) {
            return k;
        }
        *o = p;
        p += n as u64;
        if loop_range.is_some_and(|(_, b)| p == b) {
            return k + 1;
        }
    }
    out.len()
}

/// How it went: blocks with tracks rendered ahead, the tracks so rendered (summed over the
/// blocks), and blocks whose callback came out another length than predicted (its tracks
/// ahead were heard cut or padded with silence). `deepest`: the most blocks one track has
/// had rendered ahead of the one playing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AheadStats {
    pub blocks: u64,
    pub tracks: u64,
    pub missed: u64,
    pub deepest: u64,
    /// Callbacks that found a track's block not yet rendered ahead (the workers fell behind),
    /// and the depth now (what was asked and what it grew by: [`Adapt`]).
    pub behind: u64,
    pub depth: u64,
}

/// One block rendered ahead: what [`crate::render_track`] left for the commit, and the
/// track's faders and sends where the block starts (the track has moved on since).
#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub p: crate::Pending,
    pub current: [f32; 2],
    pub fader: [f32; 2],
    pub sends: [f32; crate::RETURNS],
    pub pre: [bool; crate::RETURNS],
}

impl Slot {
    const EMPTY: Slot = Slot {
        p: crate::Pending::RESTED,
        current: [0.0; 2],
        fader: [0.0; 2],
        sends: [0.0; crate::RETURNS],
        pre: [false; crate::RETURNS],
    };
}

/// A block the workers render for: what [`crate::BlockCx`] holds for it.
#[derive(Clone, Copy)]
pub(crate) struct Plan {
    pub n: usize,
    pub from: u64,
    pub transport: crate::Transport,
    pub beat: f64,
    pub clock: u64,
}

impl Plan {
    fn none() -> Plan {
        Plan {
            n: 0,
            from: 0,
            transport: crate::Transport::steady(false, 0, 120.0, 4, 0),
            beat: 1.0,
            clock: 0,
        }
    }
}

/// The engine's anticipative state (made with it, on the control side).
///
/// **Blocks are numbered** (`head` is the one the next callback plays). Per track, `done` is
/// the number of the first block it has not rendered: a track with `done > head` has
/// `done - head` blocks waiting in its ring, at slot `number % cap`. The workers render in
/// the gap between callbacks; the callback [pauses](crate::pool::Pool::pause) them first
/// (each finishes the block it is on), commits each track's block from its ring, renders the
/// rest live, and hands the workers the next blocks. A track's own blocks are rendered in
/// order (a job waits for the one before, already claimed), one after another as the engine
/// would, each followed by the fader step its commit makes, so the mix is bit for bit the
/// same.
pub(crate) struct Ahead {
    /// Rendering ahead is on ([`crate::Engine::set_anticipative`]), and how many blocks deep.
    pub on: bool,
    pub depth: usize,
    /// Per track (and lane): its block for this callback is in its ring.
    pub ready: Vec<bool>,
    /// Some track's block for this callback is ready (and maybe more after it): commands that
    /// reshape the block wait.
    pub pending: bool,
    /// The block the next callback plays (one number per block the engine makes).
    pub head: u64,
    /// The tracks have been looked at for this callback ([`Ahead::take_ready`]).
    pub taken: bool,
    /// Per track, the engine clock until which it stays live; and for every track.
    pub live_until: Vec<u64>,
    pub all_live_until: u64,
    pub stats: AheadStats,
    /// The batch the workers run (its address is handed to the pool).
    pub batch: Box<AheadBatch>,
    /// A routing level's tracks that are not ahead (room for every track).
    pub live: Vec<usize>,
    /// Per track, as a batch goes out: it goes one block ahead only (an audio input, a device
    /// sending to the interface).
    pub shallow: Vec<bool>,
    /// The depth's growth ([`Adapt`]), and whether a batch went out since the last callback.
    pub adapt: Adapt,
    pub launched: bool,
}

impl Ahead {
    /// For `all` lanes, `tracks` of which can go ahead, with rings of `ring` frames (none
    /// without workers).
    pub fn new(all: usize, tracks: usize, ring: usize) -> Self {
        Ahead {
            on: false,
            depth: 1,
            ready: vec![false; all],
            pending: false,
            head: 1,
            taken: false,
            live_until: vec![0; all],
            all_live_until: 0,
            stats: AheadStats::default(),
            batch: Box::new(AheadBatch::new(tracks, ring)),
            live: Vec::with_capacity(all),
            shallow: vec![false; all],
            adapt: Adapt::default(),
            launched: false,
        }
    }

    /// Before the workers are paused at a callback's start: whether any job of the block it
    /// plays isn't rendered yet (the callback waits for it, or renders it).
    pub fn behind(&self) -> bool {
        let b = &self.batch;
        self.launched
            && b.list[..b.first.min(b.count)]
                .iter()
                .any(|&(t, number)| b.done[t as usize].load(Ordering::Acquire) <= number)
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

    /// After the workers are paused, at a callback's start: which tracks have its block, and
    /// the deepest ring.
    pub fn take_ready(&mut self) {
        self.taken = true;
        self.pending = false;
        if !self.batch.out {
            return;
        }
        let head = self.head;
        let mut any = false;
        for (t, d) in self.batch.done.iter().enumerate() {
            let d = d.load(Ordering::Acquire);
            let r = d > head;
            self.ready[t] = r;
            if r {
                any = true;
                self.pending = true;
                self.stats.deepest = self.stats.deepest.max(d - head);
            }
        }
        // Nothing waiting at all: the rings are free (to be laid out for another length).
        self.batch.out = any;
    }

    /// Forgets which tracks had this block (they were heard).
    pub fn clear_ready(&mut self) {
        if self.pending {
            self.ready.iter_mut().for_each(|r| *r = false);
        }
        self.pending = false;
    }

    /// Drops every block waiting (a switch off): the tracks go on from where they rendered.
    pub fn drop_all(&mut self) {
        if self.batch.out {
            self.stats.missed += 1;
        }
        for d in self.batch.done.iter() {
            d.store(0, Ordering::Relaxed);
        }
        self.batch.out = false;
        self.clear_ready();
    }
}

fn chunks4(v: &mut [f32], ring: usize) -> [&mut [f32]; 4] {
    let (a, r) = v.split_at_mut(ring);
    let (b, r) = r.split_at_mut(ring);
    let (c, d) = r.split_at_mut(ring);
    [a, b, c, d]
}

/// The blocks the workers render ahead: one job per track and block, in the order of the
/// blocks (every track's next block, then every track's block after that...), and what each
/// block's [`crate::BlockCx`] is made of (kept in the engine across the gap between callbacks).
pub(crate) struct AheadBatch {
    /// (track, block number) per job.
    pub list: Vec<(u32, u64)>,
    pub count: usize,
    /// The jobs of its first block (they come first): the next callback needs them.
    pub first: usize,
    /// Per track that can go ahead: the first block it has not rendered.
    pub done: Vec<AtomicU64>,
    /// Some block is waiting in a ring (or being rendered into one).
    pub out: bool,
    /// Per track, four channels (sound, send source) of `ring` frames each; per track
    /// [`MAX_DEPTH`] slots.
    pub rings: Vec<f32>,
    pub ring: usize,
    pub slots: Vec<Slot>,
    /// What the workers reach, set as the batch goes out (raw: the engine owns it all).
    pub(crate) jobs: Option<crate::Jobs>,
    pub view: Option<crate::RtView<'static>>,
    ring_ptr: *mut f32,
    slot_ptr: *mut Slot,
    pub plans: [Plan; MAX_DEPTH],
    pub n: usize,
    pub cap: usize,
    pub tempo: crate::dsp::Grid,
    pub map: *const crate::TempoMap,
    /// The engine plays on an audio interface ([`crate::Engine::set_interface`]).
    pub io_on: bool,
    pub nt: usize,
    pub returns: usize,
    pub status: *const crate::Status,
}

// SAFETY: the workers read it and write only their own track's ring, slot and `done`, one job
// of a track at a time (see `AheadBatch::job`).
unsafe impl Sync for AheadBatch {}
// SAFETY: the pointers are into the engine that owns it, which moves with it.
unsafe impl Send for AheadBatch {}

impl AheadBatch {
    pub fn new(tracks: usize, ring: usize) -> Self {
        let rings = if ring > 0 { tracks } else { 0 };
        AheadBatch {
            list: vec![(0, 0); rings * MAX_DEPTH],
            count: 0,
            first: 0,
            done: (0..rings).map(|_| AtomicU64::new(0)).collect(),
            out: false,
            rings: vec![0.0; rings * 4 * ring],
            ring,
            slots: vec![Slot::EMPTY; rings * MAX_DEPTH],
            jobs: None,
            view: None,
            ring_ptr: std::ptr::null_mut(),
            slot_ptr: std::ptr::null_mut(),
            plans: [Plan::none(); MAX_DEPTH],
            n: 0,
            cap: 0,
            tempo: crate::dsp::Grid::default(),
            map: std::ptr::null(),
            io_on: false,
            nt: 0,
            returns: 0,
            status: std::ptr::null(),
        }
    }

    /// Lays the rings out anew at `ring` frames a channel (control side; nothing waiting).
    pub fn resize(&mut self, ring: usize) {
        let tracks = self.done.len();
        self.rings = vec![0.0; tracks * 4 * ring];
        self.ring = ring;
        self.ring_ptr = std::ptr::null_mut();
    }

    /// Track `t`'s ring slot for block `number` (the workers paused): its sound and send
    /// source, and what its commit needs.
    pub fn slot(&mut self, t: usize, number: u64) -> (crate::LaneMut<'_>, Slot) {
        let s = (number % self.cap.max(1) as u64) as usize;
        let (n, ring) = (self.n, self.ring);
        let base = t * 4 * ring;
        let [a, b, c, d] = chunks4(&mut self.rings[base..base + 4 * ring], ring);
        let at = s * n;
        (
            crate::LaneMut {
                sound: [&mut a[at..at + n], &mut b[at..at + n]],
                send: [&mut c[at..at + n], &mut d[at..at + n]],
            },
            self.slots[t * MAX_DEPTH + s],
        )
    }

    /// Takes the addresses the workers write through (just before the batch goes out).
    pub fn arm(&mut self) {
        self.ring_ptr = self.rings.as_mut_ptr();
        self.slot_ptr = self.slots.as_mut_ptr();
    }

    /// Renders job `j`: its track's block, on thread `w` (a [`crate::pool::Trampoline`]).
    pub unsafe fn job(ctx: *const (), j: usize, w: usize) {
        // SAFETY: `ctx` is the engine's batch, alive and unchanged until the pool is paused
        // or finished.
        let b = unsafe { &*(ctx as *const AheadBatch) };
        let (Some(jobs), Some(view)) = (b.jobs.as_ref(), b.view.as_ref()) else {
            return;
        };
        let (t, number) = b.list[j];
        let t = t as usize;
        // The track's block before this one was claimed earlier (the jobs go block by block):
        // it is done or under way on another thread. A long wait (a heavy rack, a sandboxed
        // plug-in's round trip) yields a worker's core after a short spin, so the thread it
        // waits for (or the sandbox's child) can have it. The audio thread (thread 0) only
        // spins.
        let done = &b.done[t];
        let mut spins = 0u32;
        while done.load(Ordering::Acquire) != number {
            std::hint::spin_loop();
            spins = spins.wrapping_add(1);
            if w != 0 && spins >= YIELD_SPINS && spins.is_multiple_of(256) {
                std::thread::yield_now();
            }
        }
        let plan = &b.plans[(number % MAX_DEPTH as u64) as usize];
        // SAFETY: the engine's status and tempo map outlive the batch (see `ahead_launch`).
        let (status, map) = unsafe { (&*b.status, b.map.as_ref()) };
        let cx = crate::BlockCx {
            input: crate::Input::NONE,
            at: 0,
            n: plan.n,
            from: plan.from,
            rolling: true,
            transport: plan.transport,
            beat: plan.beat,
            tl: crate::clock::Timeline::new(b.tempo, map),
            clock: plan.clock,
            io_on: b.io_on,
            nt: b.nt,
            returns: b.returns,
            status,
        };
        let s = (number % b.cap as u64) as usize;
        let (n, ring) = (plan.n, b.ring);
        assert!(t < b.done.len() && (s + 1) * n <= ring && s < MAX_DEPTH);
        // SAFETY: this track's ring and slot, written by this job alone (its blocks run one
        // at a time); the engine reads them only once the pool is paused.
        let (lane, slot) = unsafe {
            let base = b.ring_ptr.add(t * 4 * ring + s * n);
            let ch = |c: usize| std::slice::from_raw_parts_mut(base.add(c * ring), n);
            (
                crate::LaneMut {
                    sound: [ch(0), ch(1)],
                    send: [ch(2), ch(3)],
                },
                &mut *b.slot_ptr.add(t * MAX_DEPTH + s),
            )
        };
        // SAFETY: each track once at a time, each thread with its own scratch (the pool's
        // promise); the audio thread is away until it pauses the pool.
        unsafe { jobs.run_ahead(&cx, view, t, w, lane, slot) };
        done.store(number + 1, Ordering::Release);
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
    fn blocks_ahead_are_predicted_up_to_the_loop_end() {
        let mut out = [0u64; MAX_DEPTH];
        // Eight blocks of 128 from 0, nothing in the way.
        assert_eq!(predict(128, 1024, 0, None, 0, None, &mut out), 8);
        assert_eq!(out[7], 7 * 128);
        // Asked for four.
        assert_eq!(predict(128, 1024, 0, None, 0, None, &mut out[..4]), 4);
        // The third block ends on the loop's end: three (the loop wraps after it).
        assert_eq!(
            predict(128, 1024, 1000, Some((0, 1384)), 0, None, &mut out),
            3
        );
        // The loop end falls inside the third: two.
        assert_eq!(
            predict(128, 1024, 1000, Some((0, 1300)), 0, None, &mut out),
            2
        );
        // A tempo change waiting at 1300: the blocks up to it.
        assert_eq!(predict(128, 1024, 1000, None, 0, Some(1300), &mut out), 2);
        assert_eq!(predict(128, 1024, 1000, None, 3, None, &mut out), 0);
        assert_eq!(predict(2048, 1024, 0, None, 0, None, &mut out), 0);
    }

    #[test]
    fn depth_follows_the_buffer_and_the_ring() {
        assert_eq!(default_depth(32), 4);
        assert_eq!(default_depth(64), 4);
        assert_eq!(default_depth(128), 4);
        assert_eq!(default_depth(256), 2);
        assert_eq!(default_depth(1024), 2);
        assert_eq!(ring_frames(128), 1024);
        assert_eq!(ring_frames(4096), RING_FRAMES);
        assert_eq!(ring_depth(128, 1024), 8);
        assert_eq!(ring_depth(512, 2048), 4);
        assert_eq!(ring_depth(4096, 2048), 0);
        assert_eq!(ring_depth(0, 2048), 0);
    }

    #[test]
    fn depth_grows_while_behind_and_comes_back_when_calm() {
        let mut a = Adapt::default();
        a.update(0, false, 0);
        assert_eq!(a.depth(4), 4);
        a.update(100, true, 0);
        assert_eq!(a.depth(4), 5);
        a.update(200, false, 3); // late blocks ahead
        assert_eq!(a.depth(4), 6);
        a.update(300, true, 3);
        assert_eq!(a.depth(4), 6, "no more than ADAPT_EXTRA");
        assert_eq!(a.depth(7), MAX_DEPTH);
        assert_eq!(a.depth(1), 1, "one block asked stays one");
        a.update(300 + CALM - 1, false, 3);
        assert_eq!(a.depth(4), 6);
        a.update(300 + CALM, false, 3);
        assert_eq!(a.depth(4), 5);
        a.update(300 + 2 * CALM, false, 3);
        assert_eq!(a.depth(4), 4);
        a.update(300 + 5 * CALM, false, 3);
        assert_eq!(a.depth(4), 4);
    }

    #[test]
    fn rings_hold_the_depth_and_its_growth() {
        // 64 frames, four deep: six blocks (384 frames) where max_block 256 gave 2,048.
        assert_eq!(ring_for(4, 64, 256), 384);
        assert_eq!(ring_frames(256), 2048);
        assert_eq!(ring_for(8, 64, 256), MAX_DEPTH * 64);
        assert_eq!(ring_for(4, 1024, 1024), 2048);
        assert_eq!(ring_for(1, 4096, 4096), RING_FRAMES);
        assert_eq!(
            ring_for(4, 512, 256),
            6 * 256,
            "a block past max_block: max_block"
        );
        assert_eq!(ring_depth(64, ring_for(4, 64, 256)), 6);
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
        let mut a = Ahead::new(8, 8, 0);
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
