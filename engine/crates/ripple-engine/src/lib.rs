//! Ripple Workspace's real-time audio engine.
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
pub mod devices;
mod dsp;
pub mod fx;
pub mod master;
pub mod session;
pub use session::SessionClip;
pub mod params;
pub mod routing;
pub mod sampler;
pub mod stretch;
pub mod synth;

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

/// Return tracks: A has the reverb, B the delay. Every track has a send to each.
pub const RETURNS: usize = 2;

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

/// One note of a MIDI clip. Times in frames from the clip's start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub start: u64,
    pub len: u64,
    pub pitch: u8,
    /// 0..1
    pub velocity: f32,
}

/// A MIDI clip's notes, sorted by start. Shared like audio: the engine hands it back to be freed.
#[derive(Debug, Default)]
pub struct Notes {
    notes: Vec<Note>,
    /// The longest note, so a block can binary-search past notes that ended before it.
    longest: u64,
}

impl Notes {
    pub fn new(mut notes: Vec<Note>) -> Self {
        notes.retain(|n| n.len > 0 && n.pitch < 128);
        notes.sort_by_key(|n| n.start);
        let longest = notes.iter().map(|n| n.len).max().unwrap_or(0);
        Self { notes, longest }
    }

    pub fn as_slice(&self) -> &[Note] {
        &self.notes
    }
}

/// What an envelope moves on a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Param {
    /// The fader, as a linear gain.
    Gain,
    /// -1..1.
    Pan,
    /// A send to a return, as a gain.
    Send(usize),
    /// A built-in device's parameter, in its own unit.
    Device(params::DeviceParam),
}

/// How many parameters of a track can be automated.
pub const PARAMS: usize = 2 + RETURNS + params::DEVICE_PARAMS;

impl Param {
    /// Its place in a track's automation, which is also its code across the engine's
    /// boundaries (wasm, the desktop's messages): 0 fader, 1 pan, 2.. sends, then devices.
    pub fn index(self) -> Option<usize> {
        match self {
            Param::Gain => Some(0),
            Param::Pan => Some(1),
            Param::Send(s) if s < RETURNS => Some(2 + s),
            Param::Send(_) => None,
            Param::Device(p) => Some(2 + RETURNS + p.code()),
        }
    }

    pub fn from_index(i: usize) -> Option<Self> {
        match i {
            0 => Some(Param::Gain),
            1 => Some(Param::Pan),
            s if s < 2 + RETURNS => Some(Param::Send(s - 2)),
            d => params::DeviceParam::from_code(d - 2 - RETURNS).map(Param::Device),
        }
    }
}

/// Automation: a parameter's value over the timeline, as points (frame, value) joined by
/// straight lines. Shared like notes: the engine hands it back to be freed.
#[derive(Debug, Default)]
pub struct Envelope {
    points: Vec<(u64, f32)>,
}

impl Envelope {
    pub fn new(mut points: Vec<(u64, f32)>) -> Self {
        points.retain(|p| p.1.is_finite());
        points.sort_by_key(|p| p.0);
        Self { points }
    }

    pub fn points(&self) -> &[(u64, f32)] {
        &self.points
    }

    /// The value at `frame`, or `None` if it has no points.
    pub fn at(&self, frame: u64) -> Option<f32> {
        dsp::envelope_at(&self.points, frame)
    }
}

/// Notes placed on a track's timeline, played by the track's instrument.
#[derive(Debug, Clone)]
pub struct MidiClip {
    pub id: ClipId,
    /// Where it starts on the timeline, in frames.
    pub start: u64,
    /// How long it plays; notes past it are cut off at its end.
    pub len: u64,
    pub notes: Arc<Notes>,
}

/// What the engine lets go of, sent back so the control side frees it.
enum Garbage {
    // Held only to be dropped on the control side.
    #[allow(dead_code)]
    Sample(Arc<Sample>),
    #[allow(dead_code)]
    Notes(Arc<Notes>),
    #[allow(dead_code)]
    Plugin(Box<dyn Plugin>),
    #[allow(dead_code)]
    Envelope(Arc<Envelope>),
    #[allow(dead_code)]
    Session(Box<SessionClip>),
}

/// A note starting or ending inside a block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteEvent {
    /// The frame inside the block.
    pub at: u32,
    pub on: bool,
    pub pitch: u8,
    /// 0..1.
    pub velocity: f32,
}

/// Effects each track can hold after its instrument, before the built-in EQ and compressor.
pub const INSERTS: usize = 4;

/// A plug-in on a track: a VST3 in the desktop app, or anything else that makes or changes
/// audio. It is made and dropped on the control side and handed over with
/// [`Command::SetPlugin`]; [`Plugin::process`] runs on the audio thread, so it must not
/// allocate, lock or block there (a plug-in the engine lets go of goes back to the controller).
pub trait Plugin: Send {
    /// Processes one block in place. `events` are the block's notes in time order (empty for an
    /// effect).
    fn process(
        &mut self,
        transport: &Transport,
        events: &[NoteEvent],
        left: &mut [f32],
        right: &mut [f32],
    );
    /// Lets go of every held note (the transport stopped, jumped or looped).
    fn release_all(&mut self) {}
    /// Whether it may still sound with nothing coming in (a release, a reverb tail). An
    /// instrument track keeps running while this is true.
    fn sounding(&self) -> bool {
        true
    }
    /// Sets parameter `id` to `value` (0..1, the plug-in's normalised value) from the next
    /// block on: automation. On the audio thread, so it must not allocate, lock or block.
    fn set_param(&mut self, _id: u32, _value: f64) {}
    /// Sets parameter `id` to `value` at frame `offset` of the next block it processes, so a
    /// change lands on its frame and the plug-in can ramp between points (VST3's
    /// sample-accurate parameter changes). Automation gives each block the value at its first
    /// frame (offset 0, when it moved) and at its last (offset n-1). Points for one parameter
    /// come in order. Same rules as [`Plugin::set_param`]; by default the offset is ignored and
    /// the last value wins.
    fn set_param_at(&mut self, id: u32, offset: u32, value: f64) {
        let _ = offset;
        self.set_param(id, value);
    }
    /// The frames of delay it adds (a look-ahead, a linear-phase filter), for delay
    /// compensation. Read on the audio thread when it is installed: keep it a plain getter.
    fn latency(&self) -> u32 {
        0
    }
}

/// How many plug-in parameters one track can automate at once.
pub const PLUGIN_AUTOS: usize = 32;

/// One automated plug-in parameter on a track.
#[derive(Debug, Default, Clone)]
struct PluginAuto {
    slot: Option<Slot>,
    id: u32,
    envelope: Option<Arc<Envelope>>,
    /// The value last given to the plug-in (NaN: none yet).
    last: f32,
}

impl std::fmt::Debug for dyn Plugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Plugin")
    }
}

/// Where the song is, for plug-ins that follow it (tempo-synced delays, arpeggiators).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transport {
    pub playing: bool,
    /// The timeline frame at the block's start.
    pub position: u64,
    pub bpm: f64,
    /// Beats in a bar (the time signature's top; the beat is a quarter note).
    pub beats: u32,
    /// The frame where bar one starts.
    pub offset: u64,
}

impl Transport {
    /// The position in quarter notes from bar one (negative before it).
    pub fn quarters(&self) -> f64 {
        (self.position as f64 - self.offset as f64) * self.bpm / (60.0 * SAMPLE_RATE as f64)
    }

    /// Where the current bar starts, in quarter notes from bar one.
    pub fn bar_start(&self) -> f64 {
        let beats = self.beats.max(1) as f64;
        (self.quarters() / beats).floor() * beats
    }
}

/// Where a plug-in goes on a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// Plays the track's notes in place of the built-in synth (the track must be an instrument
    /// track).
    Instrument,
    /// One of the [`INSERTS`] effects, in order.
    Insert(usize),
}

/// The most note events one track can have in one block.
const EVENTS: usize = 1024;
/// The most live notes one track can take between two blocks.
const LIVE: usize = 128;
/// The most timed live notes ([`LiveInput`]) waiting between two blocks, all tracks together.
pub const LIVE_QUEUE: usize = 1024;

/// A note played live on another thread (a native MIDI input), stamped with the frame of the
/// engine's clock ([`Engine::clock`]) it is to be heard on. One already past is heard at the
/// start of the next block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveNote {
    pub track: usize,
    pub pitch: u8,
    /// 0..1; zero ends the note.
    pub velocity: f32,
    pub at: u64,
}

/// Sends timed live notes to the engine from a thread of their own (a MIDI input), through a
/// queue of their own, so they never wait on the controller. From [`Controller::live_input`].
pub struct LiveInput {
    tx: rtrb::Producer<LiveNote>,
    status: Arc<Status>,
}

impl LiveInput {
    /// Queues a note; false (and counted as refused) when the queue is full.
    pub fn send(&mut self, note: LiveNote) -> bool {
        if self.tx.push(note).is_ok() {
            true
        } else {
            self.status.refused.fetch_add(1, Ordering::Relaxed);
            false
        }
    }
}

impl std::fmt::Debug for LiveInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LiveInput")
    }
}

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
    /// How much of a track goes to a return (after its fader), as a gain.
    SetTrackSend {
        track: usize,
        send: usize,
        amount: f32,
    },
    SetTrackEq {
        track: usize,
        eq: fx::EqSettings,
    },
    SetTrackComp {
        track: usize,
        comp: fx::CompSettings,
    },
    SetTrackSaturator {
        track: usize,
        saturator: devices::SaturatorSettings,
    },
    SetTrackGate {
        track: usize,
        gate: devices::GateSettings,
    },
    SetTrackUtility {
        track: usize,
        utility: devices::UtilitySettings,
    },
    /// Sends a track's sound into a group track (another track, which then plays what its
    /// tracks send it), or to the master (`None`). Refused if it would make a loop.
    SetTrackOutput {
        track: usize,
        output: Option<usize>,
    },
    /// What a track's compressor or gate listens to: another track's sound as it leaves that
    /// track (after its fader), or with `pre` after its devices but before its fader and mute
    /// (so a muted "ghost" track can key), or its own (`None`). Refused if it would make a loop.
    SetSidechain {
        track: usize,
        device: devices::Device,
        source: Option<usize>,
        pre: bool,
    },
    /// The order a track's devices run in; a device left out is not run.
    SetTrackChain {
        track: usize,
        chain: devices::Chain,
    },
    SetReturnGain {
        ret: usize,
        gain: f32,
    },
    SetReturnPan {
        ret: usize,
        pan: f32,
    },
    SetReturnMute {
        ret: usize,
        mute: bool,
    },
    /// Return A's reverb.
    SetReverb(fx::ReverbSettings),
    /// Return B's delay.
    SetDelay(fx::DelaySettings),
    AddMidiClip {
        track: usize,
        clip: MidiClip,
    },
    RemoveMidiClip {
        track: usize,
        id: ClipId,
    },
    MoveMidiClip {
        track: usize,
        id: ClipId,
        start: u64,
    },
    /// Makes the track an instrument track playing the built-in synth, or `None` for audio.
    SetInstrument {
        track: usize,
        synth: Option<synth::SynthSettings>,
    },
    /// A note played live (a MIDI keyboard), heard from the next block on a track that is
    /// listening (armed, or monitoring In).
    NoteOn {
        track: usize,
        pitch: u8,
        velocity: f32,
    },
    /// Session view: plays `clip` on a loop on a track from timeline frame `at` (now, if that
    /// has passed), or stops it there (`None`); the transport must be rolling. From then on
    /// the track's arrangement is not heard, until [`Command::BackToArrangement`].
    Launch {
        track: usize,
        clip: Option<Box<SessionClip>>,
        at: u64,
    },
    /// Every track stops its session clip and plays the arrangement again.
    BackToArrangement,
    /// Automates parameter `id` (normalised 0..1) of the plug-in in `slot` of a track, or stops
    /// (`None`). Refused when the track already automates [`PLUGIN_AUTOS`] plug-in parameters.
    SetPluginAutomation {
        track: usize,
        slot: Slot,
        id: u32,
        envelope: Option<Arc<Envelope>>,
    },
    /// Puts a plug-in in a slot of a track, or empties it (`None`). What was there goes back
    /// to the controller.
    SetPlugin {
        track: usize,
        slot: Slot,
        plugin: Option<Box<dyn Plugin>>,
    },
    NoteOff {
        track: usize,
        pitch: u8,
    },
    /// Which built-in instrument plays an instrument track's notes (when no plug-in does): the
    /// synth, the Sampler or the Drum Rack. Held notes of the one it leaves are let go.
    SetInstrumentKind {
        track: usize,
        kind: sampler::Kind,
    },
    SetSampler {
        track: usize,
        settings: sampler::SamplerSettings,
    },
    /// The Sampler's sample, or none. The one it held goes back to the controller.
    SetSamplerSample {
        track: usize,
        sample: Option<Arc<Sample>>,
    },
    /// One Drum Rack pad's settings (`pad` 0..16, on notes 36..52).
    SetDrumPad {
        track: usize,
        pad: usize,
        settings: sampler::PadSettings,
    },
    /// One Drum Rack pad's sample, or none. The one it held goes back to the controller.
    SetDrumPadSample {
        track: usize,
        pad: usize,
        sample: Option<Arc<Sample>>,
    },
    /// Plays (velocity above 0) or lets go of a note on an instrument track's built-in
    /// instrument at once, armed or not: clicking a Drum Rack pad, or a key of the Sampler.
    Audition {
        track: usize,
        pitch: u8,
        velocity: f32,
    },
    /// The master chain, in order: EQ, glue compressor, limiter, then the master fader.
    SetMasterEq(fx::EqSettings),
    SetMasterComp(fx::CompSettings),
    SetLimiter(master::LimiterSettings),
    /// Starts the integrated loudness again (playing from stopped does too).
    ResetLoudness,
    /// Automates one of a track's parameters, or stops (`None`): while set, the envelope's
    /// value at the playhead takes the place of the set value. The old envelope goes back.
    SetAutomation {
        track: usize,
        param: Param,
        envelope: Option<Arc<Envelope>>,
    },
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
    /// The most delay compensation one track can add, frames: plug-ins that add more than
    /// this in all stay that much late. Zero (the browser: no plug-ins) keeps no room for it.
    pub max_latency: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_block: 1024,
            tracks: 128,
            clips_per_track: 512,
            queue: 4096,
            record_buffer: 8 * 2 * SAMPLE_RATE as usize,
            max_latency: 0,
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
    return_peaks: [AtomicU32; RETURNS],
    /// The deepest compressor gain reduction per track since it was last read, dB as f32 bits.
    track_reduction: Box<[AtomicU32]>,
    /// The Drum Rack pads each track started since it was last read, one bit a pad.
    track_pads: Box<[AtomicU32]>,
    /// Commands the engine had to refuse (a track's clips full, a track out of range).
    refused: AtomicU64,
    /// How late the master hears the song for the plug-ins' delays, frames.
    latency: AtomicU32,
    /// Audio the engine could not hand back because the return queue was full; leaked, never
    /// freed on the audio thread.
    leaked: AtomicU64,
    recording: AtomicBool,
    counting: AtomicU64,
    /// Recorded blocks lost because the record ring was full (collect wasn't called in time).
    record_dropped: AtomicU64,
    /// The master's glue compressor and limiter: deepest reduction since last read, dB.
    master_reduction: [AtomicU32; 2],
    /// Momentary, short-term and integrated loudness of the output, LUFS as f32 bits.
    loudness: [AtomicU32; 3],
    /// The last [`master::SCOPE`] frames of the output (left and right averaged), as f32 bits,
    /// a ring; `scope_at` counts every frame written. For the spectrum analyser.
    scope: Box<[AtomicU32]>,
    scope_at: AtomicU64,
}

impl Status {
    /// Copies the last `out.len()` frames of the output (up to [`master::SCOPE`]), oldest
    /// first. Lock-free: a frame written while copying may be newer than its neighbours.
    pub fn scope(&self, out: &mut [f32]) {
        let n = out.len().min(master::SCOPE);
        let end = self.scope_at.load(Ordering::Acquire) as usize;
        for (i, o) in out[..n].iter_mut().enumerate() {
            let at = (end + master::SCOPE - n + i) % master::SCOPE;
            *o = f32::from_bits(self.scope[at].load(Ordering::Relaxed));
        }
    }

    fn new(tracks: usize) -> Self {
        Self {
            position: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            track_peaks: (0..tracks).map(|_| AtomicU32::new(0)).collect(),
            master_peak: [AtomicU32::new(0), AtomicU32::new(0)],
            return_peaks: [AtomicU32::new(0), AtomicU32::new(0)],
            track_reduction: (0..tracks).map(|_| AtomicU32::new(0)).collect(),
            track_pads: (0..tracks).map(|_| AtomicU32::new(0)).collect(),
            refused: AtomicU64::new(0),
            latency: AtomicU32::new(0),
            leaked: AtomicU64::new(0),
            recording: AtomicBool::new(false),
            counting: AtomicU64::new(0),
            record_dropped: AtomicU64::new(0),
            master_reduction: [AtomicU32::new(0), AtomicU32::new(0)],
            loudness: [0, 1, 2].map(|_| AtomicU32::new(f32::NEG_INFINITY.to_bits())),
            scope: (0..master::SCOPE).map(|_| AtomicU32::new(0)).collect(),
            scope_at: AtomicU64::new(0),
        }
    }

    /// The master glue compressor's [0] and limiter's [1] deepest reduction since the last
    /// call (positive dB), and resets them.
    pub fn take_master_reduction(&self) -> [f32; 2] {
        [0, 1].map(|i| f32::from_bits(self.master_reduction[i].swap(0, Ordering::Relaxed)))
    }

    /// The output's loudness now: momentary, short-term and integrated (since play started or
    /// the last `ResetLoudness`), LUFS; minus infinity before there is enough to measure.
    pub fn loudness(&self) -> [f32; 3] {
        [0, 1, 2].map(|i| f32::from_bits(self.loudness[i].load(Ordering::Relaxed)))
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
    /// A return's peak level since it was last read.
    pub fn take_return_peak(&self, ret: usize) -> f32 {
        self.return_peaks
            .get(ret)
            .map_or(0.0, |p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
    }

    /// How far a track's compressor turned it down since this was last read, dB (positive).
    pub fn take_track_reduction(&self, track: usize) -> f32 {
        self.track_reduction
            .get(track)
            .map_or(0.0, |p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
    }

    /// The Drum Rack pads a track started since the last call (bit 0 the first pad, note 36),
    /// and resets them: for lighting the pads.
    pub fn take_track_pads(&self, track: usize) -> u32 {
        self.track_pads
            .get(track)
            .map_or(0, |p| p.swap(0, Ordering::Relaxed))
    }

    /// How late the master hears the song, frames: the longest path of plug-in delays, which
    /// every other path is held back to meet.
    pub fn latency(&self) -> u32 {
        self.latency.load(Ordering::Relaxed)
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
    returned: rtrb::Consumer<Garbage>,
    status: Arc<Status>,
    rec_chunks: rtrb::Consumer<RecordChunk>,
    rec_data: rtrb::Consumer<f32>,
    /// The take in progress per track.
    takes: Vec<Option<Take>>,
    finished: Vec<Take>,
    record_offset: u64,
    /// The live-note queue's sending half, until [`Controller::live_input`] hands it out.
    live: Option<rtrb::Producer<LiveNote>>,
}

/// A command the queue had no room for; try again after the next block.
#[derive(Debug)]
pub struct QueueFull(pub Command);

impl Controller {
    /// The sender for timed live notes (a native MIDI input on its own thread); handed out
    /// once.
    pub fn live_input(&mut self) -> Option<LiveInput> {
        Some(LiveInput {
            tx: self.live.take()?,
            status: self.status.clone(),
        })
    }

    pub fn send(&mut self, command: Command) -> Result<(), QueueFull> {
        let command = match command {
            Command::AddClip { track, clip } => Command::AddClip {
                track,
                clip: clip.clamped(),
            },
            // A session clip's audio is kept inside its sample the same way.
            Command::Launch {
                track,
                mut clip,
                at,
            } => {
                if let Some(c) = clip.as_deref_mut() {
                    c.audio = c.audio.take().map(Clip::clamped);
                }
                Command::Launch { track, clip, at }
            }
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
    /// interface's input plus output latency, in frames. The plug-ins' compensated delay
    /// ([`Status::latency`]) is added to it.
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
        // The player heard the song late by the plug-ins' compensated delay too.
        let offset = self.record_offset + self.status.latency() as u64;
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
    eq: fx::Eq,
    comp: fx::Compressor,
    saturator: devices::Saturator,
    gate: devices::Gate,
    utility: devices::Utility,
    chain: devices::Chain,
    sends: [f32; RETURNS],
    /// The send gains in use at the end of the last block.
    send_current: [f32; RETURNS],
    midi: Vec<MidiClip>,
    instrument: bool,
    synth: synth::Synth,
    /// Which built-in instrument plays the notes; the Sampler and Drum Rack (boxed: big, and
    /// only one of the three runs).
    kind: sampler::Kind,
    sampler: Box<sampler::Sampler>,
    drums: Box<sampler::DrumRack>,
    /// A plug-in playing the notes in place of the synth.
    player: Option<Box<dyn Plugin>>,
    inserts: [Option<Box<dyn Plugin>>; INSERTS],
    /// Holds its sound back so it lines up with later paths (plug-in delay compensation).
    pdc: dsp::Delay,
    /// Its clip in the session view.
    session: session::Session,
    /// Live notes for the player, heard at the start of the next block.
    live: Vec<NoteEvent>,
    /// Timed live notes ([`LiveNote`]): the engine clock's frame each is heard on.
    timed: Vec<(u64, NoteEvent)>,
    /// Automation, by `Param::index`.
    auto: [Option<Arc<Envelope>>; 2 + RETURNS],
    /// The devices' automation, by `DeviceParam::code` (boxed: cold).
    device_auto: Box<[Option<Arc<Envelope>>; params::DEVICE_PARAMS]>,
    /// The built-in devices' settings as set, and as last given to the devices (with
    /// automation); how many device parameters are automated, and whether the devices need
    /// their settings again (automation was taken off).
    base: Box<params::DeviceSettings>,
    applied: Box<params::DeviceSettings>,
    device_autos: u32,
    devices_dirty: bool,
    /// Boxed: rarely touched, and kept out of the track's hot fields.
    plugin_autos: Box<[PluginAuto; PLUGIN_AUTOS]>,
    /// How many of those are in use, so a track without any skips them.
    plugin_auto_count: u32,
}

/// A return track: what the sends feed, through its effect, to the master.
#[derive(Debug, Clone, Copy)]
struct Return {
    gain: f32,
    pan: f32,
    mute: bool,
    current: [f32; 2],
    /// Frames since anything was last sent to it; past its effect's tail it is skipped.
    idle: u64,
}

impl Track {
    /// Runs its devices, in the chain's order, over its sound; `comp_key` and `gate_key` are
    /// what their sidechains hear this block.
    #[inline]
    fn run_chain(
        &mut self,
        transport: &Transport,
        sl: &mut [f32],
        sr: &mut [f32],
        comp_key: Option<(&[f32], &[f32])>,
        gate_key: Option<(&[f32], &[f32])>,
    ) {
        for d in self.chain.devices() {
            match d {
                devices::Device::Plugins => {
                    for p in self.inserts.iter_mut().flatten() {
                        p.process(transport, &[], sl, sr);
                    }
                }
                devices::Device::Eq => self.eq.process(sl, sr),
                devices::Device::Comp => self.comp.process_keyed(sl, sr, comp_key),
                devices::Device::Saturator => self.saturator.process(sl, sr),
                devices::Device::Gate => self.gate.process(sl, sr, gate_key),
                devices::Device::Utility => self.utility.process(sl, sr),
            }
        }
        if !self.chain.has(devices::Device::Comp) {
            self.comp.reduction = 0.0;
        }
    }

    /// The frames its own plug-ins add: its instrument's and, while the chain runs them,
    /// its inserts'.
    fn latency(&self) -> u32 {
        let instrument = match (&self.player, self.instrument) {
            (Some(p), true) => p.latency(),
            _ => 0,
        };
        let inserts = if self.chain.has(devices::Device::Plugins) {
            self.inserts.iter().flatten().map(|p| p.latency()).sum()
        } else {
            0
        };
        instrument.saturating_add(inserts)
    }

    /// Device automation: the set values with the automated ones in their place (a device is
    /// given its settings only when they changed), read at the block's end (`from + n`; the
    /// devices glide there across the block). Then each automated plug-in parameter that
    /// moves: its value at the block's first frame (when that differs from what the plug-in
    /// last got) and at its last frame, at their offsets, so the plug-in can ramp between them.
    #[inline(never)]
    #[cold]
    fn automate_devices(&mut self, from: u64, n: usize) {
        let end = from + n as u64;
        if self.device_autos > 0 || self.devices_dirty {
            let mut d = *self.base;
            for (p, e) in params::DeviceParam::ALL.iter().zip(self.device_auto.iter()) {
                if let Some(v) = e.as_ref().and_then(|e| e.at(end)) {
                    p.apply(&mut d, v);
                }
            }
            self.devices_dirty = false;
            self.apply_devices(&d);
        }
        let last_frame = n.saturating_sub(1) as u32;
        for a in self.plugin_autos.iter_mut() {
            let (Some(slot), Some(env)) = (a.slot, &a.envelope) else {
                continue;
            };
            let points = plugin_points(env, from, n, a.last);
            if points == [None, None] {
                continue;
            }
            let plugin = match slot {
                Slot::Instrument => self.player.as_mut(),
                Slot::Insert(i) => self.inserts.get_mut(i).and_then(Option::as_mut),
            };
            if let Some(p) = plugin {
                for (v, at) in points.into_iter().zip([0, last_frame]) {
                    if let Some(v) = v {
                        p.set_param_at(a.id, at, v as f64);
                        a.last = v;
                    }
                }
            }
        }
    }

    /// Gives each built-in device its settings if they differ from what it has.
    fn apply_devices(&mut self, d: &params::DeviceSettings) {
        if d.eq != self.applied.eq {
            self.eq.set(&d.eq);
        }
        if d.comp != self.applied.comp {
            self.comp.set(&d.comp);
        }
        if d.saturator != self.applied.saturator {
            self.saturator.set(&d.saturator);
        }
        if d.gate != self.applied.gate {
            self.gate.set(&d.gate);
        }
        if d.utility != self.applied.utility {
            self.utility.set(&d.utility);
        }
        *self.applied = *d;
    }

    /// Whether its built-in instrument still sounds.
    fn builtin_active(&self) -> bool {
        match self.kind {
            sampler::Kind::Synth => self.synth.active(),
            sampler::Kind::Sampler => self.sampler.active(),
            sampler::Kind::Drums => self.drums.active(),
        }
    }

    /// A note on (velocity above 0) or off for its built-in instrument.
    fn builtin_note(&mut self, on: bool, pitch: u8, velocity: f32) {
        match (self.kind, on) {
            (sampler::Kind::Synth, true) => self.synth.note_on(pitch, velocity),
            (sampler::Kind::Synth, false) => self.synth.note_off(pitch),
            (sampler::Kind::Sampler, true) => self.sampler.note_on(pitch, velocity),
            (sampler::Kind::Sampler, false) => self.sampler.note_off(pitch),
            (sampler::Kind::Drums, true) => self.drums.note_on(pitch, velocity),
            (sampler::Kind::Drums, false) => self.drums.note_off(pitch),
        }
    }

    fn builtin_release_all(&mut self) {
        match self.kind {
            sampler::Kind::Synth => self.synth.release_all(),
            sampler::Kind::Sampler => self.sampler.release_all(),
            sampler::Kind::Drums => self.drums.release_all(),
        }
    }

    /// Adds its built-in instrument's sound for one stretch of the block.
    fn builtin_process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        match self.kind {
            sampler::Kind::Synth => self.synth.process(left, right),
            sampler::Kind::Sampler => self.sampler.process(left, right),
            sampler::Kind::Drums => self.drums.process(left, right),
        }
    }

    /// A block it isn't heard in (muted, or soloed away): live notes played meanwhile are
    /// dropped, not kept to start all at once when it is heard again, and the arrangement's
    /// notes end if the session takes it over. Note-offs still reach the instrument, so
    /// nothing hangs: a built-in one takes them now; a player's wait for it, one per key at
    /// most, so however long the track stays silent they can't fill its queue.
    fn skip_notes(&mut self, rolling: bool, from: u64, n: usize, clock: u64) {
        let mut waiting = [false; 128];
        self.live.retain(|e| {
            let keep = !e.on && !waiting[e.pitch as usize & 127];
            if keep {
                waiting[e.pitch as usize & 127] = true;
            }
            keep
        });
        let mut i = 0;
        while i < self.timed.len() {
            let (at, e) = self.timed[i];
            let p = e.pitch as usize & 127;
            let keep = if live_offset(at, clock, n).is_none() {
                true // for a later block
            } else if e.on {
                false
            } else if self.player.is_none() {
                self.builtin_note(false, e.pitch, 0.0);
                false
            } else if waiting[p] {
                false
            } else {
                waiting[p] = true;
                true
            };
            if keep {
                i += 1;
            } else {
                self.timed.remove(i);
            }
        }
        if rolling && !self.session.active && self.session.switch(from, n).is_some() {
            self.builtin_release_all();
            if let Some(p) = &mut self.player {
                p.release_all();
            }
        }
    }

    fn monitoring(&self) -> bool {
        // An instrument track hears live notes when armed (or set to In); an audio track
        // needs an input too.
        (self.instrument || self.input.is_some())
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
    returned: rtrb::Producer<Garbage>,
    status: Arc<Status>,
    tracks: Vec<Track>,
    routing: routing::Routing,
    scratch: [Vec<f32>; 2],
    returns: [Return; RETURNS],
    /// What the sends add up to, per return, for one block.
    bus: [[Vec<f32>; 2]; RETURNS],
    reverb: fx::Reverb,
    delay: fx::Delay,
    events: Vec<NoteEvent>,
    /// Whether the last block rolled: when it stops, held notes are let go.
    was_rolling: bool,
    /// A track's own latency or the routing changed: compensate again after the commands.
    pdc_dirty: bool,
    master_gain: f32,
    master_current: f32,
    master_eq: fx::Eq,
    master_comp: fx::Compressor,
    limiter: master::Limiter,
    loudness: Box<master::Loudness>,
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
    /// Timed live notes from a [`LiveInput`].
    live_in: rtrb::Consumer<LiveNote>,
    /// Frames made since the engine started (see [`Engine::clock`]).
    clock: u64,
}

/// Makes the two halves of an engine.
pub fn new(config: Config) -> (Engine, Controller) {
    let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(config.queue);
    // Room for every clip the engine can hold, plus a queue's worth in flight.
    let (ret_tx, ret_rx) =
        rtrb::RingBuffer::new(2 * config.tracks * config.clips_per_track + config.queue);
    let status = Arc::new(Status::new(config.tracks));
    let (chunk_tx, chunk_rx) =
        rtrb::RingBuffer::new(config.record_buffer / config.max_block.max(1) + config.tracks * 4);
    let (data_tx, data_rx) = rtrb::RingBuffer::new(config.record_buffer * 2);
    let (live_tx, live_rx) = rtrb::RingBuffer::new(LIVE_QUEUE);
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
            eq: fx::Eq::default(),
            comp: fx::Compressor::default(),
            saturator: devices::Saturator::default(),
            gate: devices::Gate::default(),
            utility: devices::Utility::default(),
            chain: devices::Chain::default(),
            sends: [0.0; RETURNS],
            send_current: [0.0; RETURNS],
            midi: Vec::with_capacity(config.clips_per_track),
            instrument: false,
            synth: synth::Synth::default(),
            kind: sampler::Kind::Synth,
            sampler: Box::default(),
            drums: Box::default(),
            player: None,
            inserts: Default::default(),
            live: Vec::with_capacity(LIVE),
            timed: Vec::with_capacity(LIVE),
            auto: Default::default(),
            device_auto: Default::default(),
            base: Default::default(),
            applied: Default::default(),
            device_autos: 0,
            devices_dirty: false,
            plugin_autos: Default::default(),
            plugin_auto_count: 0,
            pdc: dsp::Delay::new(config.max_latency),
            session: Default::default(),
        })
        .collect();
    let ret = Return {
        gain: 1.0,
        pan: 0.0,
        mute: false,
        current: [0.0, 0.0],
        idle: u64::MAX / 2,
    };
    let bus = || [vec![0.0; config.max_block], vec![0.0; config.max_block]];
    let engine = Engine {
        config,
        commands: cmd_rx,
        returned: ret_tx,
        status: status.clone(),
        tracks,
        routing: routing::Routing::new(config.tracks, config.max_block),
        scratch: [vec![0.0; config.max_block], vec![0.0; config.max_block]],
        returns: [ret; RETURNS],
        bus: [bus(), bus()],
        reverb: fx::Reverb::new(),
        delay: fx::Delay::new(),
        events: Vec::with_capacity(EVENTS),
        was_rolling: false,
        pdc_dirty: false,
        master_gain: 1.0,
        master_current: 0.0,
        master_eq: fx::Eq::default(),
        master_comp: fx::Compressor::default(),
        limiter: master::Limiter::default(),
        loudness: Box::default(),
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
        live_in: live_rx,
        clock: 0,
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
            live: Some(live_tx),
        },
    )
}

impl Engine {
    pub fn config(&self) -> Config {
        self.config
    }

    /// Frames made since the engine started, whatever the transport does: the clock
    /// [`LiveNote`]s are stamped with. The next block starts on this frame.
    pub fn clock(&self) -> u64 {
        self.clock
    }

    /// Where the transport is on the timeline, frames (as of the last block).
    pub fn position(&self) -> u64 {
        self.position
    }

    /// Whether the transport rolls: playing, past any count-in.
    pub fn rolling(&self) -> bool {
        self.playing && self.counting == 0
    }

    /// Fills `left` and `right` (same length) with the next block of the mix. Real-time safe.
    /// How late the master hears the song for the plug-ins' delays, frames (as of the last
    /// block): an offline render skips this much first so the song starts on time.
    pub fn latency(&self) -> u32 {
        self.routing.latency
    }

    /// The master chain, then the fader; the meters read what leaves.
    fn master_chain(&mut self, left: &mut [f32], right: &mut [f32], lookahead: bool) {
        self.master_eq.process(left, right);
        self.master_comp.process(left, right);
        raise_peak(
            &self.status.master_reduction[0],
            0.0 - self.master_comp.reduction,
        );
        self.limiter.process(left, right, lookahead);
        raise_peak(
            &self.status.master_reduction[1],
            0.0 - self.limiter.reduction,
        );
        let mg = self.master_gain;
        let peaks = dsp::ramp_in_place(left, right, self.master_current, mg);
        self.master_current = mg;
        raise_peak(&self.status.master_peak[0], peaks[0]);
        raise_peak(&self.status.master_peak[1], peaks[1]);
    }

    /// Runs a finished pre-master render (the song with the master chain off and its fader
    /// at one) through the master chain and fader, in place, as playing would. An export that
    /// tries several master settings renders the song once and only this again. Applies
    /// queued commands first. Offline only: the master's state carries on from wherever it
    /// was, so use a fresh engine for each pass.
    pub fn master_offline(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.apply_commands();
        self.master_current = self.master_gain;
        let b = self.config.max_block.max(1);
        for (l, r) in left.chunks_mut(b).zip(right.chunks_mut(b)) {
            self.master_chain(l, r, true);
        }
    }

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
            self.clock += len as u64;
            done += len;
            if let (true, Some((a, b))) = (self.playing && self.counting == 0, self.loop_range) {
                if self.position == b {
                    self.position = a;
                    self.release_all_notes();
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
        self.discard(Garbage::Sample(sample));
    }

    fn discard(&mut self, g: Garbage) {
        if let Err(rtrb::PushError::Full(g)) = self.returned.push(g) {
            // Never free on the audio thread: leak instead, and say so.
            std::mem::forget(g);
            self.status.leaked.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Files the timed live notes that came in under their tracks. A note-on is heard only on
    /// a track that is listening, as with [`Command::NoteOn`].
    fn take_live_notes(&mut self) {
        while let Ok(n) = self.live_in.pop() {
            match self.tracks.get_mut(n.track) {
                Some(t) if t.instrument && n.pitch < 128 => {
                    let on = n.velocity > 0.0;
                    if on && !t.monitoring() {
                        continue;
                    }
                    if t.timed.len() < LIVE {
                        t.timed.push((
                            n.at,
                            NoteEvent {
                                at: 0,
                                on,
                                pitch: n.pitch,
                                velocity: if on { n.velocity.min(1.0) } else { 0.0 },
                            },
                        ));
                    } else {
                        self.status.refused.fetch_add(1, Ordering::Relaxed);
                    }
                }
                _ => {
                    self.status.refused.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    fn release_all_notes(&mut self) {
        for t in &mut self.tracks {
            if t.instrument {
                t.builtin_release_all();
                if let Some(p) = &mut t.player {
                    p.release_all();
                }
            }
            for p in t.inserts.iter_mut().flatten() {
                p.release_all();
            }
        }
    }

    fn update_solo(&mut self) {
        let tracks = &self.tracks;
        self.routing.update_solo(|t| tracks[t].solo);
    }

    fn refuse(&self) {
        self.status.refused.fetch_add(1, Ordering::Relaxed);
    }

    fn apply_commands(&mut self) {
        self.take_live_notes();
        while let Ok(command) = self.commands.pop() {
            match command {
                Command::Play => {
                    if !self.playing {
                        self.counting = self.count_in;
                        self.loudness.reset();
                    }
                    self.playing = true;
                }
                Command::Stop => {
                    self.playing = false;
                    self.counting = 0;
                }
                Command::Seek(at) => {
                    self.position = at;
                    self.release_all_notes();
                    for t in &mut self.tracks {
                        t.session.seek(at);
                    }
                }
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
                    Some(t) => {
                        t.solo = solo;
                        self.update_solo();
                    }
                    None => self.refuse(),
                },
                Command::SetTrackOutput { track, output } => {
                    let n = self.tracks.len();
                    let fits = track < n && output.is_none_or(|g| g < n && g != track);
                    let was = self.routing.outputs.get(track).copied();
                    match (fits, was) {
                        (true, Some(_)) => {
                            // track -> g closes a loop when g already reaches track.
                            if output.is_some_and(|g| self.routing.reaches(g, track)) {
                                self.refuse();
                            } else {
                                self.routing.outputs[track] = output;
                                self.routing.dirty = true;
                            }
                        }
                        _ => self.refuse(),
                    }
                }
                Command::SetSidechain {
                    track,
                    device,
                    source,
                    pre,
                } => {
                    let n = self.tracks.len();
                    let slot = match device {
                        devices::Device::Comp => Some(0),
                        devices::Device::Gate => Some(1),
                        _ => None,
                    };
                    let fits = track < n && source.is_none_or(|s| s < n && s != track);
                    match (slot, fits) {
                        (Some(k), true) => {
                            // source -> track closes a loop when track already reaches source.
                            if source.is_some_and(|s| self.routing.reaches(track, s)) {
                                self.refuse();
                            } else {
                                self.routing.keys[track][k] = source;
                                self.routing.pre[track][k] = pre;
                                self.routing.dirty = true;
                            }
                        }
                        _ => self.refuse(),
                    }
                }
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
                Command::SetTrackSend {
                    track,
                    send,
                    amount,
                } => match self.tracks.get_mut(track) {
                    Some(t) if send < RETURNS => t.sends[send] = amount.max(0.0),
                    _ => self.refuse(),
                },
                Command::SetTrackEq { track, eq } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        t.base.eq = eq;
                        t.applied.eq = eq;
                        t.eq.set(&eq);
                        t.devices_dirty |= t.device_autos > 0;
                    }
                    None => self.refuse(),
                },
                Command::SetTrackComp { track, comp } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        t.base.comp = comp;
                        t.applied.comp = comp;
                        t.comp.set(&comp);
                        t.devices_dirty |= t.device_autos > 0;
                    }
                    None => self.refuse(),
                },
                Command::SetTrackSaturator { track, saturator } => {
                    match self.tracks.get_mut(track) {
                        Some(t) => {
                            t.base.saturator = saturator;
                            t.applied.saturator = saturator;
                            t.saturator.set(&saturator);
                            t.devices_dirty |= t.device_autos > 0;
                        }
                        None => self.refuse(),
                    }
                }
                Command::SetTrackGate { track, gate } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        t.base.gate = gate;
                        t.applied.gate = gate;
                        t.gate.set(&gate);
                        t.devices_dirty |= t.device_autos > 0;
                    }
                    None => self.refuse(),
                },
                Command::SetTrackUtility { track, utility } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        t.base.utility = utility;
                        t.applied.utility = utility;
                        t.utility.set(&utility);
                        t.devices_dirty |= t.device_autos > 0;
                    }
                    None => self.refuse(),
                },
                Command::SetTrackChain { track, chain } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        t.chain = chain;
                        self.pdc_dirty = true;
                    }
                    None => self.refuse(),
                },
                Command::SetReturnGain { ret, gain } => match self.returns.get_mut(ret) {
                    Some(r) => r.gain = gain.max(0.0),
                    None => self.refuse(),
                },
                Command::SetReturnPan { ret, pan } => match self.returns.get_mut(ret) {
                    Some(r) => r.pan = pan.clamp(-1.0, 1.0),
                    None => self.refuse(),
                },
                Command::SetReturnMute { ret, mute } => match self.returns.get_mut(ret) {
                    Some(r) => r.mute = mute,
                    None => self.refuse(),
                },
                Command::SetReverb(s) => self.reverb.set(&s),
                Command::SetDelay(s) => self.delay.set(&s),
                Command::AddMidiClip { track, clip } => {
                    let room = self
                        .tracks
                        .get(track)
                        .is_some_and(|t| t.midi.len() < t.midi.capacity());
                    if room {
                        self.tracks[track].midi.push(clip); // within capacity
                    } else {
                        self.refuse();
                        self.discard(Garbage::Notes(clip.notes));
                    }
                }
                Command::RemoveMidiClip { track, id } => {
                    let found = self
                        .tracks
                        .get(track)
                        .and_then(|t| t.midi.iter().position(|c| c.id == id));
                    match found {
                        Some(i) => {
                            let clip = self.tracks[track].midi.swap_remove(i);
                            self.discard(Garbage::Notes(clip.notes));
                        }
                        None => self.refuse(),
                    }
                }
                Command::MoveMidiClip { track, id, start } => {
                    match self
                        .tracks
                        .get_mut(track)
                        .and_then(|t| t.midi.iter_mut().find(|c| c.id == id))
                    {
                        Some(c) => c.start = start,
                        None => self.refuse(),
                    }
                }
                Command::SetInstrument { track, synth } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        match synth {
                            Some(s) => {
                                t.instrument = true;
                                t.synth.set(&s);
                            }
                            None => {
                                t.instrument = false;
                                t.builtin_release_all();
                            }
                        }
                        self.pdc_dirty = true;
                    }
                    None => self.refuse(),
                },
                Command::NoteOn {
                    track,
                    pitch,
                    velocity,
                } => match self.tracks.get_mut(track) {
                    // Heard only on a track that is listening (armed, or monitoring In).
                    Some(t) if t.instrument && pitch < 128 => {
                        if t.monitoring() {
                            if t.player.is_some() {
                                live_note(&mut t.live, pitch, true, velocity, &self.status);
                            } else {
                                t.builtin_note(true, pitch, velocity);
                            }
                        }
                    }
                    _ => self.refuse(),
                },
                Command::NoteOff { track, pitch } => match self.tracks.get_mut(track) {
                    Some(t) if t.instrument => {
                        if t.player.is_some() {
                            live_note(&mut t.live, pitch, false, 0.0, &self.status);
                        } else {
                            t.builtin_note(false, pitch, 0.0);
                        }
                    }
                    _ => self.refuse(),
                },
                Command::SetPluginAutomation {
                    track,
                    slot,
                    id,
                    envelope,
                } => {
                    let Some(t) = self.tracks.get_mut(track) else {
                        self.refuse();
                        if let Some(e) = envelope {
                            self.discard(Garbage::Envelope(e));
                        }
                        continue;
                    };
                    let autos = &mut t.plugin_autos;
                    let at = autos
                        .iter()
                        .position(|a| a.slot == Some(slot) && a.id == id && a.envelope.is_some())
                        .or_else(|| {
                            envelope
                                .as_ref()
                                .and(autos.iter().position(|a| a.envelope.is_none()))
                        });
                    match at {
                        Some(i) => {
                            let a = &mut autos[i];
                            let old = std::mem::replace(&mut a.envelope, envelope);
                            a.slot = a.envelope.as_ref().map(|_| slot);
                            a.id = id;
                            a.last = f32::NAN;
                            t.plugin_auto_count =
                                autos.iter().filter(|a| a.envelope.is_some()).count() as u32;
                            if let Some(old) = old {
                                self.discard(Garbage::Envelope(old));
                            }
                        }
                        None => {
                            // Nothing to stop, or no room.
                            if let Some(e) = envelope {
                                self.refuse();
                                self.discard(Garbage::Envelope(e));
                            }
                        }
                    }
                }
                Command::SetPlugin {
                    track,
                    slot,
                    plugin,
                } => {
                    if let Some(t) = self.tracks.get_mut(track) {
                        // A new plug-in in the slot is given its automated values afresh.
                        for a in t.plugin_autos.iter_mut().filter(|a| a.slot == Some(slot)) {
                            a.last = f32::NAN;
                        }
                    }
                    let place = self.tracks.get_mut(track).and_then(|t| match slot {
                        Slot::Instrument => Some(&mut t.player),
                        Slot::Insert(i) => t.inserts.get_mut(i),
                    });
                    match place {
                        Some(place) => {
                            if let Some(old) = std::mem::replace(place, plugin) {
                                self.discard(Garbage::Plugin(old));
                            }
                            self.pdc_dirty = true;
                        }
                        None => {
                            self.refuse();
                            if let Some(p) = plugin {
                                self.discard(Garbage::Plugin(p));
                            }
                        }
                    }
                }
                Command::Launch { track, clip, at } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        if let Some(old) = t.session.launch(clip, at) {
                            self.discard(Garbage::Session(old));
                        }
                    }
                    None => {
                        self.refuse();
                        if let Some(c) = clip {
                            self.discard(Garbage::Session(c));
                        }
                    }
                },
                Command::BackToArrangement => {
                    for t in 0..self.tracks.len() {
                        let track = &mut self.tracks[t];
                        let was = track.session.active || track.session.playing();
                        let [a, b] = track.session.leave();
                        if was && track.instrument {
                            // Its notes stop with it, whichever instrument plays them.
                            track.builtin_release_all();
                            if let Some(p) = &mut track.player {
                                p.release_all();
                            }
                        }
                        for c in [a, b].into_iter().flatten() {
                            self.discard(Garbage::Session(c));
                        }
                    }
                }
                Command::SetInstrumentKind { track, kind } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        if t.kind != kind {
                            t.builtin_release_all();
                            t.kind = kind;
                        }
                    }
                    None => self.refuse(),
                },
                Command::SetSampler { track, settings } => match self.tracks.get_mut(track) {
                    Some(t) => t.sampler.set(&settings),
                    None => self.refuse(),
                },
                Command::SetSamplerSample { track, sample } => {
                    let old = match self.tracks.get_mut(track) {
                        Some(t) => t.sampler.set_sample(sample),
                        None => {
                            self.refuse();
                            sample
                        }
                    };
                    if let Some(old) = old {
                        self.give_back(old);
                    }
                }
                Command::SetDrumPad {
                    track,
                    pad,
                    settings,
                } => {
                    let ok = self
                        .tracks
                        .get_mut(track)
                        .is_some_and(|t| t.drums.set_pad(pad, &settings));
                    if !ok {
                        self.refuse();
                    }
                }
                Command::SetDrumPadSample { track, pad, sample } => {
                    let old = match self.tracks.get_mut(track) {
                        Some(t) => t.drums.set_sample(pad, sample),
                        None => Err(sample),
                    };
                    let old = old.unwrap_or_else(|s| {
                        self.refuse();
                        s
                    });
                    if let Some(old) = old {
                        self.give_back(old);
                    }
                }
                Command::Audition {
                    track,
                    pitch,
                    velocity,
                } => match self.tracks.get_mut(track) {
                    Some(t) if t.instrument && pitch < 128 => {
                        if t.player.is_some() {
                            live_note(&mut t.live, pitch, velocity > 0.0, velocity, &self.status);
                        } else {
                            t.builtin_note(velocity > 0.0, pitch, velocity);
                        }
                    }
                    _ => self.refuse(),
                },
                Command::SetMasterEq(eq) => self.master_eq.set(&eq),
                Command::SetMasterComp(comp) => self.master_comp.set(&comp),
                Command::SetLimiter(l) => self.limiter.set(&l),
                Command::ResetLoudness => self.loudness.reset(),
                Command::SetAutomation {
                    track,
                    param,
                    envelope,
                } => {
                    let place = param
                        .index()
                        .and_then(|i| Some((self.tracks.get_mut(track)?, i)));
                    match place {
                        Some((t, i)) => {
                            let place = match i.checked_sub(2 + RETURNS) {
                                Some(d) => &mut t.device_auto[d],
                                None => &mut t.auto[i],
                            };
                            let old = std::mem::replace(place, envelope);
                            if matches!(param, Param::Device(_)) {
                                t.device_autos =
                                    t.device_auto.iter().filter(|a| a.is_some()).count() as u32;
                                t.devices_dirty = true;
                            }
                            if let Some(old) = old {
                                self.discard(Garbage::Envelope(old));
                            }
                        }
                        None => {
                            self.refuse();
                            if let Some(e) = envelope {
                                self.discard(Garbage::Envelope(e));
                            }
                        }
                    }
                }
                Command::RemoveAllClips => {
                    for t in 0..self.tracks.len() {
                        while let Some(clip) = self.tracks[t].clips.pop() {
                            self.give_back(clip.sample);
                        }
                        while let Some(clip) = self.tracks[t].midi.pop() {
                            self.discard(Garbage::Notes(clip.notes));
                        }
                    }
                }
            }
        }
        if self.routing.dirty {
            self.routing.dirty = false;
            let ok = self.routing.reorder();
            debug_assert!(ok, "a loop got past the check");
            self.update_solo();
            self.pdc_dirty = true;
        }
        if self.pdc_dirty {
            self.pdc_dirty = false;
            for (t, track) in self.tracks.iter().enumerate() {
                self.routing.own[t] = track.latency();
            }
            self.routing.compensate();
            for (t, track) in self.tracks.iter_mut().enumerate() {
                track.pdc.set(self.routing.comp[t] as usize);
            }
            self.status
                .latency
                .store(self.routing.latency, Ordering::Relaxed);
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
        let from = self.position;
        // Rolling: playing and past any count-in. Clips, recording and the playhead need it.
        let counting = self.playing && self.counting > 0;
        let rolling = self.playing && !counting;
        if self.was_rolling && !rolling {
            self.release_all_notes();
        }
        self.was_rolling = rolling;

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
        for [bl, br] in self.bus.iter_mut() {
            bl[..n].fill(0.0);
            br[..n].fill(0.0);
        }
        let mut sent = [false; RETURNS];
        let rt = &mut self.routing;
        rt.fed.fill(false);
        rt.tapped.fill(false);
        rt.tapped_pre.fill(false);
        let transport = Transport {
            playing: rolling,
            position: from,
            bpm: 60.0 * SAMPLE_RATE as f64 / self.tempo.beat,
            beats: self.tempo.beats,
            offset: self.tempo.offset as u64,
        };
        for oi in 0..rt.order.len() {
            let ti = rt.order[oi];
            let track = &mut self.tracks[ti];
            let allowed = !track.mute && rt.solo_ok[ti];
            let group = rt.children[ti] > 0;
            let fed = group && rt.fed[ti];
            let monitoring = track.monitoring();
            let ringing = track.instrument
                && match &track.player {
                    Some(p) => p.sounding(),
                    None => track.builtin_active(),
                };
            let audible = allowed && (rolling || monitoring || ringing || fed);
            // Automation, read where the block ends: the ramps below run from its value at the
            // block's start, so a straight line is followed exactly.
            let end = from + n as u64;
            let auto = |i: usize| track.auto[i].as_ref().and_then(|e| e.at(end));
            let gain = auto(0).map_or(track.gain, |g| g.max(0.0));
            let pan = auto(1).map_or(track.pan, |p| p.clamp(-1.0, 1.0));
            let mut sends = track.sends;
            for (s, v) in sends.iter_mut().enumerate() {
                if let Some(a) = auto(2 + s) {
                    *v = a.max(0.0);
                }
            }
            // Device and plug-in automation, out of line: most tracks have none.
            if track.device_autos > 0 || track.devices_dirty || track.plugin_auto_count > 0 {
                track.automate_devices(from, n);
            }
            let target = if audible {
                pan_gains(gain, pan)
            } else {
                [0.0, 0.0]
            };
            let send_target = if audible { sends } else { [0.0; RETURNS] };
            // A track that keys another before its fader still runs while muted or soloed away.
            let pre_keying = rt.keyed_pre[ti] > 0 && (rolling || monitoring || ringing || fed);
            if track.current == [0.0, 0.0] && target == [0.0, 0.0] && !pre_keying {
                track.send_current = send_target;
                if track.pdc.ringing() {
                    track.pdc.forget(); // its held-back tail is not to be heard later
                }
                if track.instrument {
                    track.skip_notes(rolling, from, n, self.clock);
                }
                continue;
            }
            sl.fill(0.0);
            sr.fill(0.0);
            let mut any = false;
            // Clips sound while playing, and for the one block a stopped track ramps out in.
            if rolling || !monitoring {
                if !track.session.active {
                    // Up to the frame the session takes over, if it does this block.
                    let upto = if rolling {
                        track.session.switch(from, n)
                    } else {
                        None
                    };
                    let upto = upto.unwrap_or(n);
                    for clip in &track.clips {
                        any |= dsp::mix_clip(clip, from, &mut sl[..upto], &mut sr[..upto]);
                    }
                }
                if rolling && track.session.busy(from, n) {
                    any |= track.session.mix(from, sl, sr);
                }
            }
            if track.instrument {
                let events = &mut self.events;
                events.clear();
                // The frame the session takes the track over on, if it is in this block: the
                // arrangement's held notes end there, before the session's first notes start.
                let takeover = if rolling && !track.session.active {
                    track.session.switch(from, n)
                } else {
                    None
                };
                if rolling && !track.session.active {
                    let upto = takeover.unwrap_or(n);
                    for clip in &track.midi {
                        if !note_events(clip, from, upto, events) {
                            self.status.refused.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                if rolling && track.session.busy(from, n) && !track.session.notes(from, n, events) {
                    self.status.refused.fetch_add(1, Ordering::Relaxed);
                }
                if track.player.is_some() {
                    // Live notes land at the block's start, before the timeline's.
                    for e in track.live.drain(..) {
                        if events.len() < EVENTS {
                            events.push(e);
                        }
                    }
                }
                // Timed live notes due in this block, on their frames (late ones at its start).
                if !track.timed.is_empty() {
                    let clock = self.clock;
                    track.timed.retain(|&(at, e)| {
                        let Some(offset) = live_offset(at, clock, n) else {
                            return true;
                        };
                        if events.len() < EVENTS {
                            events.push(NoteEvent { at: offset, ..e });
                        }
                        false
                    });
                }
                // In time order; at the same frame a note ends before one starts.
                events.sort_unstable_by_key(|e| (e.at, e.on));
                if let Some(p) = &mut track.player {
                    if takeover.is_some() {
                        p.release_all(); // at the block's start: a plug-in takes no frame for it
                    }
                    p.process(&transport, events, sl, sr);
                    any = true;
                }
                let mut pos = 0;
                if track.player.is_none() {
                    let mut cut = takeover;
                    for e in events.iter() {
                        let at = e.at as usize;
                        if let Some(c) = cut.filter(|&c| at >= c) {
                            if c > pos {
                                any |= track.builtin_process(&mut sl[pos..c], &mut sr[pos..c]);
                                pos = c;
                            }
                            track.builtin_release_all();
                            cut = None;
                        }
                        if at > pos {
                            any |= track.builtin_process(&mut sl[pos..at], &mut sr[pos..at]);
                            pos = at;
                        }
                        track.builtin_note(e.on, e.pitch, e.velocity);
                    }
                    if let Some(c) = cut {
                        if c > pos {
                            any |= track.builtin_process(&mut sl[pos..c], &mut sr[pos..c]);
                            pos = c;
                        }
                        track.builtin_release_all();
                    }
                    any |= track.builtin_process(&mut sl[pos..], &mut sr[pos..]);
                    if track.kind == sampler::Kind::Drums {
                        let hits = track.drums.take_hits();
                        if hits != 0 {
                            self.status.track_pads[ti].fetch_or(hits, Ordering::Relaxed);
                        }
                    }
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
            // A group plays what its tracks sent it.
            if fed {
                let (bl, br) = rt.bus_mut(ti, n);
                dsp::add(bl, sl);
                dsp::add(br, sr);
                any = true;
            }
            // Effects keep running while the track is heard, so their tails ring out.
            any |= track.chain.has(devices::Device::Plugins)
                && track.inserts.iter().any(Option::is_some);
            // A sidechain hears its source's sound this block, or silence if it made none.
            let (keys, pre) = (rt.keys[ti], rt.pre[ti]);
            let key_of = |d: usize| keys[d].map(|s| rt.tap(s, n, pre[d]));
            // What it holds back for delay compensation still comes out after its sound stops.
            let flushing = !any && track.pdc.ringing();
            let peak = if any || flushing {
                if any {
                    track.run_chain(&transport, sl, sr, key_of(0), key_of(1));
                    // 0.0 - x, not -x: a negative zero would win fetch_max on its bits.
                    raise_peak(&self.status.track_reduction[ti], 0.0 - track.comp.reduction);
                }
                track.pdc.process(sl, sr, any);
                if pre_keying {
                    rt.set_tap(ti, sl, sr, true);
                }
                let sending =
                    (0..RETURNS).any(|r| track.send_current[r] != 0.0 || send_target[r] != 0.0);
                let keying = rt.keyed[ti] > 0;
                // Where it goes: its group's bus, or the master.
                let output = rt.outputs[ti];
                if let Some(g) = output {
                    if !rt.fed[g] {
                        // The first track into this group this block: start from silence.
                        let (bl, br) = rt.bus_mut(g, n);
                        bl.fill(0.0);
                        br.fill(0.0);
                        rt.fed[g] = true;
                    }
                }
                if sending || keying {
                    // Post-fader sends: the faded signal goes to the output and to each send.
                    let p = dsp::ramp_pair_in_place(sl, sr, track.current, target);
                    if keying {
                        rt.set_tap(ti, sl, sr, false);
                    }
                    match output {
                        Some(g) => {
                            let (bl, br) = rt.bus_mut(g, n);
                            dsp::add(sl, bl);
                            dsp::add(sr, br);
                        }
                        None => {
                            dsp::add(sl, left);
                            dsp::add(sr, right);
                        }
                    }
                    for (r, [bl, br]) in self.bus.iter_mut().enumerate() {
                        let (a, b) = (track.send_current[r], send_target[r]);
                        if a != 0.0 || b != 0.0 {
                            dsp::apply_ramp_add(sl, sr, [a, a], [b, b], &mut bl[..n], &mut br[..n]);
                            sent[r] = true;
                        }
                    }
                    p
                } else if let Some(g) = output {
                    let (bl, br) = rt.bus_mut(g, n);
                    dsp::apply_ramp_add(sl, sr, track.current, target, bl, br)
                } else {
                    dsp::apply_ramp_add(sl, sr, track.current, target, left, right)
                }
            } else {
                0.0
            };
            track.current = target;
            track.send_current = send_target;
            raise_peak(&self.status.track_peaks[ti], peak);
        }

        // Session clips launched or stopped this block take over from here.
        if rolling {
            for t in 0..self.tracks.len() {
                // (The arrangement's notes were let go on the frame it took over, above.)
                let old = self.tracks[t].session.advance(from, n);
                if let Some(old) = old {
                    self.discard(Garbage::Session(old));
                }
            }
        }

        // Returns: each runs its effect while something is sent to it or its tail still sounds.
        let beat = self.tempo.beat;
        for (r, ret) in self.returns.iter_mut().enumerate() {
            let target = if ret.mute {
                [0.0, 0.0]
            } else {
                pan_gains(ret.gain, ret.pan)
            };
            ret.idle = if sent[r] {
                0
            } else {
                ret.idle.saturating_add(n as u64)
            };
            let tail = if r == 0 {
                self.reverb.tail()
            } else {
                self.delay.tail(beat)
            };
            if ret.idle > tail + n as u64 {
                ret.current = target;
                continue;
            }
            let [bl, br] = &mut self.bus[r];
            let (bl, br) = (&mut bl[..n], &mut br[..n]);
            if r == 0 {
                self.reverb.process(bl, br);
            } else {
                self.delay.process(bl, br, beat);
            }
            let peak = dsp::apply_ramp_add(bl, br, ret.current, target, left, right);
            ret.current = target;
            raise_peak(&self.status.return_peaks[r], peak);
        }

        // Reduced latency while anything monitors: no look-ahead delay on what's heard live.
        let monitoring = self.tracks.iter().any(Track::monitoring);
        self.master_chain(left, right, !monitoring);
        self.loudness.process(left, right);
        let at = self.status.scope_at.load(Ordering::Relaxed);
        for i in 0..n {
            let slot = (at as usize + i) % master::SCOPE;
            let mono = 0.5 * (left[i] + right[i]);
            self.status.scope[slot].store(mono.to_bits(), Ordering::Relaxed);
        }
        self.status.scope_at.store(at + n as u64, Ordering::Release);
        let ln = &self.loudness;
        for (slot, v) in
            self.status
                .loudness
                .iter()
                .zip([ln.momentary(), ln.short_term(), ln.integrated()])
        {
            slot.store(v.to_bits(), Ordering::Relaxed);
        }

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

/// Adds the note starts and ends of `clip` that fall in the block starting at timeline frame
/// `from` (n frames). Returns false if some didn't fit.
/// The points a plug-in parameter automated by `env` is given for the block of `n` frames from
/// timeline frame `from`, when the plug-in last got `last` (NaN: nothing yet), clamped to
/// 0..1: at offset 0 the value at the block's first frame, if it differs from `last`; at
/// offset n-1 the value at its last frame, if that differs from what the plug-in then has.
fn plugin_points(env: &Envelope, from: u64, n: usize, last: f32) -> [Option<f32>; 2] {
    let (Some(start), Some(end)) = (env.at(from), env.at(from + n.max(1) as u64 - 1)) else {
        return [None, None];
    };
    let (start, end) = (start.clamp(0.0, 1.0), end.clamp(0.0, 1.0));
    let first = (start != last).then_some(start);
    let tail = (n > 1 && end != first.unwrap_or(last)).then_some(end);
    [first, tail]
}

/// Where in the block of `n` frames starting on clock frame `clock` a live note stamped `at`
/// lands: its offset, 0 if it is late, or `None` if it is for a later block.
fn live_offset(at: u64, clock: u64, n: usize) -> Option<u32> {
    if at >= clock + n as u64 {
        None
    } else {
        Some(at.saturating_sub(clock) as u32)
    }
}

/// Queues a live note for a track's player; counts it as refused when the queue is full.
fn live_note(live: &mut Vec<NoteEvent>, pitch: u8, on: bool, velocity: f32, status: &Status) {
    if live.len() < LIVE {
        live.push(NoteEvent {
            at: 0,
            on,
            pitch,
            velocity,
        });
    } else {
        status.refused.fetch_add(1, Ordering::Relaxed);
    }
}

fn note_events(clip: &MidiClip, from: u64, n: usize, events: &mut Vec<NoteEvent>) -> bool {
    note_events_at(
        &clip.notes,
        clip.start,
        clip.len,
        from,
        from,
        from,
        from + n as u64,
        events,
    )
}

/// The same for notes placed at `start` and cut off at `start + len`, over the frames
/// `[from, to)`, events counted from `block` (the block's first frame): a session clip's loop
/// places its notes again each time round, and ends them where it stops. A note cut off at
/// the end ends on that frame, which can be the next block's first.
/// The note events of `notes` (placed at `start`, playing `len` frames) in `[from, to)`, at
/// offsets from `block`. Notes that started from `since` (at most `from`) on and still sound
/// at `from` start there (a late launch catching up).
#[allow(clippy::too_many_arguments)]
fn note_events_at(
    notes: &Notes,
    start: u64,
    len: u64,
    block: u64,
    since: u64,
    from: u64,
    to: u64,
    events: &mut Vec<NoteEvent>,
) -> bool {
    let since = since.min(from);
    if start >= to || start + len < from {
        return true;
    }
    let end = start + len;
    // Notes starting before this can't sound in the block: skip them in log time.
    let skip_to = since.saturating_sub(start + notes.longest);
    let all = notes.as_slice();
    let first = all.partition_point(|n| n.start < skip_to);
    for note in &all[first..] {
        let on = start + note.start;
        if on >= end || on >= to {
            break; // sorted by start: nothing later can start or end in this block
        }
        let off = (on + note.len).min(end);
        // Missed (since `since`) but still sounding: it starts now.
        let on = if on >= since && on < from && off > from {
            from
        } else {
            on
        };
        for (t, is_on) in [(on, true), (off, false)] {
            if t >= from && t < to {
                if events.len() == events.capacity() {
                    return false;
                }
                events.push(NoteEvent {
                    at: (t - block) as u32,
                    on: is_on,
                    pitch: note.pitch,
                    velocity: note.velocity,
                });
            }
        }
    }
    true
}

#[cfg(test)]
mod tests;
