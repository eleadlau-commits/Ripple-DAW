//! Ripple Lite's real-time audio engine.
//!
//! The engine is split in two halves, made together by [`new`]:
//!
//! * [`Engine`] lives on the audio thread. [`Engine::process`] never allocates, frees, locks or
//!   blocks: everything it needs is allocated up front, changes arrive through a lock-free queue,
//!   and anything it lets go of (a removed clip's audio) is handed back to be freed elsewhere.
//! * [`Controller`] lives on the UI or control thread. It sends [`Command`]s, frees what the
//!   engine hands back ([`Controller::collect`]) and reads the engine's [`Status`] (playhead,
//!   meters) without waiting.
//!
//! Everything runs at the standard rate, [`SAMPLE_RATE`] (48 kHz), in 32-bit float, stereo.

pub mod bench;
mod dsp;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

pub use dsp::pan_gains;

/// Ripple's one sample rate. Audio at any other rate is converted on import.
pub const SAMPLE_RATE: u32 = 48_000;

/// Audio held in memory, planar stereo at [`SAMPLE_RATE`].
#[derive(Debug, Default)]
pub struct Sample {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Sample {
    /// A stereo sample; a mono source is given as the same data for both sides.
    pub fn new(left: Vec<f32>, right: Vec<f32>) -> Self {
        assert_eq!(
            left.len(),
            right.len(),
            "both channels must be the same length"
        );
        Self { left, right }
    }

    pub fn frames(&self) -> u64 {
        self.left.len() as u64
    }
}

/// A clip's id, unique within its track; chosen by the caller.
pub type ClipId = u32;

/// A stretch of a sample placed on a track's timeline.
#[derive(Debug, Clone)]
pub struct Clip {
    pub id: ClipId,
    /// Where it starts on the timeline, in frames.
    pub start: u64,
    /// Where in the sample it starts playing (trim start), in frames.
    pub offset: u64,
    /// How many frames it plays.
    pub len: u64,
    /// Linear gain of the clip.
    pub gain: f32,
    /// Fade in and out lengths, in frames.
    pub fade_in: u32,
    pub fade_out: u32,
    pub sample: Arc<Sample>,
}

impl Clip {
    /// A clip playing the whole sample from `start`.
    pub fn whole(id: ClipId, start: u64, sample: Arc<Sample>) -> Self {
        let len = sample.frames();
        Self {
            id,
            start,
            offset: 0,
            len,
            gain: 1.0,
            fade_in: 0,
            fade_out: 0,
            sample,
        }
    }

    fn end(&self) -> u64 {
        self.start + self.len
    }

    /// Clamp offset and length so the clip never reads past its sample.
    fn clamped(mut self) -> Self {
        let frames = self.sample.frames();
        self.offset = self.offset.min(frames);
        self.len = self.len.min(frames - self.offset);
        self
    }
}

/// A change for the engine. Sent with [`Controller::send`]; applied at the start of the next block.
#[derive(Debug)]
pub enum Command {
    Play,
    Stop,
    /// Move the playhead, in frames.
    Seek(u64),
    SetMasterGain(f32),
    SetTrackGain {
        track: usize,
        gain: f32,
    },
    /// -1 is hard left, 0 centre, 1 hard right.
    SetTrackPan {
        track: usize,
        pan: f32,
    },
    SetTrackMute {
        track: usize,
        mute: bool,
    },
    SetTrackSolo {
        track: usize,
        solo: bool,
    },
    AddClip {
        track: usize,
        clip: Clip,
    },
    RemoveClip {
        track: usize,
        id: ClipId,
    },
    MoveClip {
        track: usize,
        id: ClipId,
        start: u64,
    },
    RemoveAllClips,
}

/// Sizes fixed when the engine is made. Nothing grows while audio runs.
#[derive(Debug, Clone, Copy)]
pub struct Config {
    /// The largest block [`Engine::process`] is asked for at once (larger requests are split).
    pub max_block: usize,
    pub tracks: usize,
    pub clips_per_track: usize,
    /// How many commands can wait between two blocks.
    pub queue: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_block: 1024,
            tracks: 128,
            clips_per_track: 512,
            queue: 4096,
        }
    }
}

/// What the engine reports, readable from any thread at any time.
#[derive(Debug)]
pub struct Status {
    position: AtomicU64,
    playing: AtomicBool,
    /// Peak level per track since it was last read, as f32 bits.
    track_peaks: Box<[AtomicU32]>,
    master_peak: [AtomicU32; 2],
    /// Commands the engine had to refuse (a track's clips full, a track out of range).
    refused: AtomicU64,
    /// Audio the engine could not hand back because the return queue was full; leaked, never
    /// freed on the audio thread.
    leaked: AtomicU64,
}

impl Status {
    fn new(tracks: usize) -> Self {
        Self {
            position: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            track_peaks: (0..tracks).map(|_| AtomicU32::new(0)).collect(),
            master_peak: [AtomicU32::new(0), AtomicU32::new(0)],
            refused: AtomicU64::new(0),
            leaked: AtomicU64::new(0),
        }
    }

    pub fn position(&self) -> u64 {
        self.position.load(Ordering::Relaxed)
    }
    pub fn playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }
    /// The track's peak level since the last call, and resets it.
    pub fn take_track_peak(&self, track: usize) -> f32 {
        self.track_peaks
            .get(track)
            .map_or(0.0, |p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
    }
    /// The master's left and right peaks since the last call, and resets them.
    pub fn take_master_peak(&self) -> [f32; 2] {
        [0, 1].map(|c| f32::from_bits(self.master_peak[c].swap(0, Ordering::Relaxed)))
    }
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }
    pub fn leaked(&self) -> u64 {
        self.leaked.load(Ordering::Relaxed)
    }
}

/// Peaks are never negative, so their f32 bit patterns order like the numbers.
fn raise_peak(slot: &AtomicU32, value: f32) {
    slot.fetch_max(value.to_bits(), Ordering::Relaxed);
}

/// The control-thread half.
pub struct Controller {
    commands: rtrb::Producer<Command>,
    returned: rtrb::Consumer<Arc<Sample>>,
    status: Arc<Status>,
}

/// A command the queue had no room for; try again after the next block.
#[derive(Debug)]
pub struct QueueFull(pub Command);

impl Controller {
    pub fn send(&mut self, command: Command) -> Result<(), QueueFull> {
        let command = match command {
            Command::AddClip { track, clip } => Command::AddClip {
                track,
                clip: clip.clamped(),
            },
            other => other,
        };
        self.commands
            .push(command)
            .map_err(|rtrb::PushError::Full(c)| QueueFull(c))
    }

    /// Frees the audio the engine has let go of. Call it regularly, e.g. on every UI frame.
    pub fn collect(&mut self) -> usize {
        let mut n = 0;
        while self.returned.pop().is_ok() {
            n += 1;
        }
        n
    }

    pub fn status(&self) -> &Arc<Status> {
        &self.status
    }
}

struct Track {
    gain: f32,
    pan: f32,
    mute: bool,
    solo: bool,
    /// The left and right gains in use at the end of the last block, ramped towards the target.
    current: [f32; 2],
    clips: Vec<Clip>,
}

/// The audio-thread half.
pub struct Engine {
    config: Config,
    commands: rtrb::Consumer<Command>,
    returned: rtrb::Producer<Arc<Sample>>,
    status: Arc<Status>,
    tracks: Vec<Track>,
    scratch: [Vec<f32>; 2],
    master_gain: f32,
    master_current: f32,
    position: u64,
    playing: bool,
}

/// Makes the two halves of an engine.
pub fn new(config: Config) -> (Engine, Controller) {
    let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(config.queue);
    // Room for every clip the engine can hold, plus a queue's worth in flight.
    let (ret_tx, ret_rx) =
        rtrb::RingBuffer::new(config.tracks * config.clips_per_track + config.queue);
    let status = Arc::new(Status::new(config.tracks));
    let tracks = (0..config.tracks)
        .map(|_| Track {
            gain: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            current: [0.0, 0.0],
            clips: Vec::with_capacity(config.clips_per_track),
        })
        .collect();
    let engine = Engine {
        config,
        commands: cmd_rx,
        returned: ret_tx,
        status: status.clone(),
        tracks,
        scratch: [vec![0.0; config.max_block], vec![0.0; config.max_block]],
        master_gain: 1.0,
        master_current: 0.0,
        position: 0,
        playing: false,
    };
    (
        engine,
        Controller {
            commands: cmd_tx,
            returned: ret_rx,
            status,
        },
    )
}

impl Engine {
    pub fn config(&self) -> Config {
        self.config
    }

    /// Fills `left` and `right` (same length) with the next block of the mix. Real-time safe.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        debug_assert_eq!(left.len(), right.len());
        self.apply_commands();
        let n = left.len().min(right.len());
        let mut done = 0;
        while done < n {
            let len = (n - done).min(self.config.max_block);
            self.process_block(&mut left[done..done + len], &mut right[done..done + len]);
            done += len;
        }
        self.status.position.store(self.position, Ordering::Relaxed);
        self.status.playing.store(self.playing, Ordering::Relaxed);
    }

    fn give_back(&mut self, sample: Arc<Sample>) {
        if let Err(rtrb::PushError::Full(sample)) = self.returned.push(sample) {
            // Never free on the audio thread: leak instead, and say so.
            std::mem::forget(sample);
            self.status.leaked.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn refuse(&self) {
        self.status.refused.fetch_add(1, Ordering::Relaxed);
    }

    fn apply_commands(&mut self) {
        while let Ok(command) = self.commands.pop() {
            match command {
                Command::Play => self.playing = true,
                Command::Stop => self.playing = false,
                Command::Seek(at) => self.position = at,
                Command::SetMasterGain(g) => self.master_gain = g.max(0.0),
                Command::SetTrackGain { track, gain } => match self.tracks.get_mut(track) {
                    Some(t) => t.gain = gain.max(0.0),
                    None => self.refuse(),
                },
                Command::SetTrackPan { track, pan } => match self.tracks.get_mut(track) {
                    Some(t) => t.pan = pan.clamp(-1.0, 1.0),
                    None => self.refuse(),
                },
                Command::SetTrackMute { track, mute } => match self.tracks.get_mut(track) {
                    Some(t) => t.mute = mute,
                    None => self.refuse(),
                },
                Command::SetTrackSolo { track, solo } => match self.tracks.get_mut(track) {
                    Some(t) => t.solo = solo,
                    None => self.refuse(),
                },
                Command::AddClip { track, clip } => {
                    let room = self
                        .tracks
                        .get(track)
                        .is_some_and(|t| t.clips.len() < t.clips.capacity());
                    if room {
                        self.tracks[track].clips.push(clip); // within capacity: no allocation
                    } else {
                        self.refuse();
                        self.give_back(clip.sample);
                    }
                }
                Command::RemoveClip { track, id } => {
                    let found = self
                        .tracks
                        .get(track)
                        .and_then(|t| t.clips.iter().position(|c| c.id == id));
                    match found {
                        Some(i) => {
                            let clip = self.tracks[track].clips.swap_remove(i);
                            self.give_back(clip.sample);
                        }
                        None => self.refuse(),
                    }
                }
                Command::MoveClip { track, id, start } => {
                    match self
                        .tracks
                        .get_mut(track)
                        .and_then(|t| t.clips.iter_mut().find(|c| c.id == id))
                    {
                        Some(c) => c.start = start,
                        None => self.refuse(),
                    }
                }
                Command::RemoveAllClips => {
                    for t in 0..self.tracks.len() {
                        while let Some(clip) = self.tracks[t].clips.pop() {
                            self.give_back(clip.sample);
                        }
                    }
                }
            }
        }
    }

    fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
        let n = left.len();
        let any_solo = self.tracks.iter().any(|t| t.solo);
        let from = self.position;
        let [sl, sr] = &mut self.scratch;
        let (sl, sr) = (&mut sl[..n], &mut sr[..n]);

        for (ti, track) in self.tracks.iter_mut().enumerate() {
            let audible = self.playing && !track.mute && (!any_solo || track.solo);
            let target = if audible {
                pan_gains(track.gain, track.pan)
            } else {
                [0.0, 0.0]
            };
            if track.current == [0.0, 0.0] && target == [0.0, 0.0] {
                continue;
            }
            sl.fill(0.0);
            sr.fill(0.0);
            let mut any = false;
            for clip in &track.clips {
                any |= dsp::mix_clip(clip, from, sl, sr);
            }
            let peak = if any {
                dsp::apply_ramp_add(sl, sr, track.current, target, left, right)
            } else {
                0.0
            };
            track.current = target;
            raise_peak(&self.status.track_peaks[ti], peak);
        }

        let mg = if self.playing { self.master_gain } else { 0.0 };
        let peaks = dsp::ramp_in_place(left, right, self.master_current, mg);
        self.master_current = mg;
        raise_peak(&self.status.master_peak[0], peaks[0]);
        raise_peak(&self.status.master_peak[1], peaks[1]);

        if self.playing {
            self.position += n as u64;
        }
    }
}

#[cfg(test)]
mod tests;
