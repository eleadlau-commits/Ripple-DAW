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
//!
//! **Recording.** [`Engine::process_with_input`] takes the interface's input channels. A track
//! with an input ([`Command::SetTrackInput`]) and armed ([`Command::SetTrackArm`]) records while
//! the transport plays with recording on ([`Command::SetRecording`]). The engine copies those
//! frames into a preallocated lock-free ring; [`Controller::collect`] gathers them into takes on
//! the control side and [`Controller::take_recordings`] hands finished takes out as [`Sample`]s.

pub mod bench;
mod dsp;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

pub use dsp::pan_gains;

/// Where a track takes its input from: the interface's input channel `channel` (from 0), and
/// `channel + 1` too when `stereo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackInput {
    pub channel: u16,
    pub stereo: bool,
}

/// Whether a track plays its input through. `Auto` (the default) monitors while the track is
/// armed, like Ableton's Auto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Monitor {
    #[default]
    Auto,
    In,
    Off,
}

/// The interface's input for one block: `channels` channels, planar, each `frames` long
/// (channel `c` is `data[c * frames..(c + 1) * frames]`).
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    pub data: &'a [f32],
    pub channels: usize,
    pub frames: usize,
}

impl<'a> Input<'a> {
    /// No input at all.
    pub const NONE: Input<'static> = Input {
        data: &[],
        channels: 0,
        frames: 0,
    };

    fn channel(&self, c: usize, from: usize, len: usize) -> Option<&'a [f32]> {
        if c >= self.channels || from + len > self.frames {
            return None;
        }
        let base = c * self.frames + from;
        self.data.get(base..base + len)
    }
}

/// A finished recording, from [`Controller::take_recordings`].
#[derive(Debug)]
pub struct Recording {
    pub track: usize,
    /// Where it starts on the timeline, in frames, after latency compensation.
    pub start: u64,
    pub sample: Sample,
}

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
    /// Which input channels a track listens to; `None` for none.
    SetTrackInput {
        track: usize,
        input: Option<TrackInput>,
    },
    SetTrackArm {
        track: usize,
        arm: bool,
    },
    SetTrackMonitor {
        track: usize,
        monitor: Monitor,
    },
    /// The transport's record switch: armed tracks record while it is on and playing.
    SetRecording(bool),
    /// Playback wraps from `end` back to `start` (frames) while set; `None` turns looping off.
    SetLoop(Option<(u64, u64)>),
    /// The tempo grid the metronome follows: beats per minute, beats per bar, and where beat
    /// one of bar one falls (frames).
    SetTempo {
        bpm: f32,
        beats: u32,
        offset: u64,
    },
    SetMetronome(bool),
    /// Frames of count-in (clicks only) before playback starts on the next `Play`. 0 for none.
    SetCountIn(u64),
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
    /// How many recorded stereo frames (summed over all recording tracks) can wait for
    /// [`Controller::collect`]. Two seconds of eight tracks by default.
    pub record_buffer: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_block: 1024,
            tracks: 128,
            clips_per_track: 512,
            queue: 4096,
            record_buffer: 8 * 2 * SAMPLE_RATE as usize,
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
    recording: AtomicBool,
    counting: AtomicU64,
    /// Recorded blocks lost because the record ring was full (collect wasn't called in time).
    record_dropped: AtomicU64,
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
            recording: AtomicBool::new(false),
            counting: AtomicU64::new(0),
            record_dropped: AtomicU64::new(0),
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
    /// Whether the record switch is on.
    pub fn recording(&self) -> bool {
        self.recording.load(Ordering::Relaxed)
    }
    /// Count-in frames still to play before the transport rolls.
    pub fn counting(&self) -> u64 {
        self.counting.load(Ordering::Relaxed)
    }
    /// Recorded blocks lost because the record ring was full. Should always be 0.
    pub fn record_dropped(&self) -> u64 {
        self.record_dropped.load(Ordering::Relaxed)
    }
}

/// The header of one block of recorded audio in the record ring; `frames` stereo frames
/// (interleaved left, right) follow it in the data ring.
#[derive(Debug, Clone, Copy)]
struct RecordChunk {
    track: usize,
    start: u64,
    frames: usize,
}

/// A recording in progress on the control side.
struct Take {
    track: usize,
    start: u64,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Take {
    fn end(&self) -> u64 {
        self.start + self.left.len() as u64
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
    rec_chunks: rtrb::Consumer<RecordChunk>,
    rec_data: rtrb::Consumer<f32>,
    /// The take in progress per track.
    takes: Vec<Option<Take>>,
    finished: Vec<Take>,
    record_offset: u64,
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

    /// Frees the audio the engine has let go of and gathers recorded audio. Call it regularly,
    /// at least a few times a second while recording (e.g. on every UI frame).
    pub fn collect(&mut self) -> usize {
        let mut n = 0;
        while self.returned.pop().is_ok() {
            n += 1;
        }
        self.gather_recorded();
        n
    }

    /// How far recorded audio is moved earlier to line up with what was playing: the
    /// interface's input plus output latency, in frames.
    pub fn set_record_offset(&mut self, frames: u64) {
        self.record_offset = frames;
    }

    /// Whether any track has recorded audio not yet handed out.
    pub fn has_recordings(&self) -> bool {
        !self.finished.is_empty() || self.takes.iter().any(Option::is_some)
    }

    /// Ends every take and hands them out, latency compensated. Call after recording stops.
    pub fn take_recordings(&mut self) -> Vec<Recording> {
        self.gather_recorded();
        for t in self.takes.iter_mut() {
            if let Some(take) = t.take() {
                self.finished.push(take);
            }
        }
        let offset = self.record_offset;
        self.finished
            .drain(..)
            .filter_map(|mut t| {
                let (start, skip) = dsp::compensate(t.start, offset);
                let skip = skip.min(t.left.len());
                t.left.drain(..skip);
                t.right.drain(..skip);
                (!t.left.is_empty()).then(|| Recording {
                    track: t.track,
                    start,
                    sample: Sample::new(t.left, t.right),
                })
            })
            .collect()
    }

    fn gather_recorded(&mut self) {
        while let Ok(chunk) = self.rec_chunks.pop() {
            let take = match self.takes.get_mut(chunk.track) {
                Some(t) => t,
                None => continue,
            };
            // A gap (a seek, or a stop and start) begins a new take.
            if take.as_ref().is_some_and(|t| t.end() != chunk.start) {
                self.finished.extend(take.take());
            }
            let t = take.get_or_insert_with(|| Take {
                track: chunk.track,
                start: chunk.start,
                left: Vec::new(),
                right: Vec::new(),
            });
            t.left.reserve(chunk.frames);
            t.right.reserve(chunk.frames);
            for _ in 0..chunk.frames {
                // The engine writes a chunk's header only after its frames, so they are there.
                t.left.push(self.rec_data.pop().unwrap_or(0.0));
                t.right.push(self.rec_data.pop().unwrap_or(0.0));
            }
        }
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
    input: Option<TrackInput>,
    arm: bool,
    monitor: Monitor,
}

impl Track {
    fn monitoring(&self) -> bool {
        self.input.is_some()
            && match self.monitor {
                Monitor::Auto => self.arm,
                Monitor::In => true,
                Monitor::Off => false,
            }
    }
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
    recording: bool,
    loop_range: Option<(u64, u64)>,
    tempo: dsp::Grid,
    metronome: bool,
    /// Frames since the click now sounding began, and whether it's a bar's first beat.
    click: Option<(u32, bool)>,
    count_in: u64,
    /// Count-in frames still to play before the transport rolls.
    counting: u64,
    rec_chunks: rtrb::Producer<RecordChunk>,
    rec_data: rtrb::Producer<f32>,
}

/// Makes the two halves of an engine.
pub fn new(config: Config) -> (Engine, Controller) {
    let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(config.queue);
    // Room for every clip the engine can hold, plus a queue's worth in flight.
    let (ret_tx, ret_rx) =
        rtrb::RingBuffer::new(config.tracks * config.clips_per_track + config.queue);
    let status = Arc::new(Status::new(config.tracks));
    let (chunk_tx, chunk_rx) =
        rtrb::RingBuffer::new(config.record_buffer / config.max_block.max(1) + config.tracks * 4);
    let (data_tx, data_rx) = rtrb::RingBuffer::new(config.record_buffer * 2);
    let tracks = (0..config.tracks)
        .map(|_| Track {
            gain: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            current: [0.0, 0.0],
            clips: Vec::with_capacity(config.clips_per_track),
            input: None,
            arm: false,
            monitor: Monitor::Auto,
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
        recording: false,
        loop_range: None,
        tempo: dsp::Grid::default(),
        metronome: false,
        click: None,
        count_in: 0,
        counting: 0,
        rec_chunks: chunk_tx,
        rec_data: data_tx,
    };
    (
        engine,
        Controller {
            commands: cmd_tx,
            returned: ret_rx,
            status,
            rec_chunks: chunk_rx,
            rec_data: data_rx,
            takes: (0..config.tracks).map(|_| None).collect(),
            finished: Vec::new(),
            record_offset: 0,
        },
    )
}

impl Engine {
    pub fn config(&self) -> Config {
        self.config
    }

    /// Fills `left` and `right` (same length) with the next block of the mix. Real-time safe.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_with_input(Input::NONE, left, right);
    }

    /// Like [`Engine::process`], with the interface's input for the same block: armed tracks
    /// record it and monitoring tracks play it through. Real-time safe.
    pub fn process_with_input(&mut self, input: Input<'_>, left: &mut [f32], right: &mut [f32]) {
        debug_assert_eq!(left.len(), right.len());
        self.apply_commands();
        let n = left.len().min(right.len());
        let mut done = 0;
        while done < n {
            let mut len = (n - done).min(self.config.max_block);
            // Split at the count-in's end and at the loop's end, so each wraps on its frame.
            if self.playing && self.counting > 0 {
                len = len.min(self.counting as usize);
            } else if let (true, Some((_, b))) = (self.playing, self.loop_range) {
                if self.position < b {
                    len = len.min((b - self.position) as usize);
                }
            }
            self.process_block(
                input,
                done,
                &mut left[done..done + len],
                &mut right[done..done + len],
            );
            done += len;
            if let (true, Some((a, b))) = (self.playing && self.counting == 0, self.loop_range) {
                if self.position == b {
                    self.position = a;
                }
            }
        }
        self.status.position.store(self.position, Ordering::Relaxed);
        self.status.playing.store(self.playing, Ordering::Relaxed);
        self.status
            .recording
            .store(self.recording, Ordering::Relaxed);
        self.status.counting.store(self.counting, Ordering::Relaxed);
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
                Command::Play => {
                    if !self.playing {
                        self.counting = self.count_in;
                    }
                    self.playing = true;
                }
                Command::Stop => {
                    self.playing = false;
                    self.counting = 0;
                }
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
                Command::SetTrackInput { track, input } => match self.tracks.get_mut(track) {
                    Some(t) => t.input = input,
                    None => self.refuse(),
                },
                Command::SetTrackArm { track, arm } => match self.tracks.get_mut(track) {
                    Some(t) => t.arm = arm,
                    None => self.refuse(),
                },
                Command::SetTrackMonitor { track, monitor } => match self.tracks.get_mut(track) {
                    Some(t) => t.monitor = monitor,
                    None => self.refuse(),
                },
                Command::SetRecording(on) => self.recording = on,
                Command::SetLoop(range) => {
                    self.loop_range = range.filter(|(a, b)| b > a);
                }
                Command::SetTempo { bpm, beats, offset } => {
                    self.tempo = dsp::Grid::new(bpm, beats, offset);
                }
                Command::SetMetronome(on) => self.metronome = on,
                Command::SetCountIn(frames) => self.count_in = frames,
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

    /// The input channels a track hears for this block, or `None`.
    fn track_input<'a>(
        input: &Input<'a>,
        ti: TrackInput,
        from: usize,
        len: usize,
    ) -> Option<(&'a [f32], &'a [f32])> {
        let c = ti.channel as usize;
        let l = input.channel(c, from, len)?;
        let r = if ti.stereo {
            input.channel(c + 1, from, len)?
        } else {
            l
        };
        Some((l, r))
    }

    /// Copies one block of a track's input into the record ring, or counts it as dropped.
    fn record(&mut self, track: usize, l: &[f32], r: &[f32]) {
        let frames = l.len();
        if self.rec_data.slots() < frames * 2 || self.rec_chunks.slots() == 0 {
            self.status.record_dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        for i in 0..frames {
            let _ = self.rec_data.push(l[i]);
            let _ = self.rec_data.push(r[i]);
        }
        let _ = self.rec_chunks.push(RecordChunk {
            track,
            start: self.position,
            frames,
        });
    }

    fn process_block(&mut self, input: Input<'_>, at: usize, left: &mut [f32], right: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
        let n = left.len();
        let any_solo = self.tracks.iter().any(|t| t.solo);
        let from = self.position;
        // Rolling: playing and past any count-in. Clips, recording and the playhead need it.
        let counting = self.playing && self.counting > 0;
        let rolling = self.playing && !counting;

        if rolling && self.recording {
            for ti in 0..self.tracks.len() {
                let t = &self.tracks[ti];
                if !t.arm {
                    continue;
                }
                if let Some((l, r)) = t.input.and_then(|i| Self::track_input(&input, i, at, n)) {
                    self.record(ti, l, r);
                }
            }
        }

        let [sl, sr] = &mut self.scratch;
        let (sl, sr) = (&mut sl[..n], &mut sr[..n]);
        for (ti, track) in self.tracks.iter_mut().enumerate() {
            let allowed = !track.mute && (!any_solo || track.solo);
            let monitoring = track.monitoring();
            let audible = allowed && (rolling || monitoring);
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
            // Clips sound while playing, and for the one block a stopped track ramps out in.
            if rolling || !monitoring {
                for clip in &track.clips {
                    any |= dsp::mix_clip(clip, from, sl, sr);
                }
            }
            if monitoring {
                if let Some((l, r)) = track
                    .input
                    .and_then(|i| Self::track_input(&input, i, at, n))
                {
                    dsp::add(l, sl);
                    dsp::add(r, sr);
                    any = true;
                }
            }
            let peak = if any {
                dsp::apply_ramp_add(sl, sr, track.current, target, left, right)
            } else {
                0.0
            };
            track.current = target;
            raise_peak(&self.status.track_peaks[ti], peak);
        }

        let mg = self.master_gain;
        let peaks = dsp::ramp_in_place(left, right, self.master_current, mg);
        self.master_current = mg;
        raise_peak(&self.status.master_peak[0], peaks[0]);
        raise_peak(&self.status.master_peak[1], peaks[1]);

        // The metronome goes straight to the output, after the master and its meters. During a
        // count-in it counts its own bars from zero.
        if self.metronome && self.playing {
            let (t, grid) = if counting {
                (self.count_in - self.counting, self.tempo.at_zero())
            } else {
                (from, self.tempo)
            };
            self.click = dsp::metronome(grid, t, self.click, left, right);
        } else {
            self.click = None;
        }

        if rolling {
            self.position += n as u64;
        }
        if counting {
            self.counting -= n as u64;
        }
    }
}

#[cfg(test)]
mod tests;
