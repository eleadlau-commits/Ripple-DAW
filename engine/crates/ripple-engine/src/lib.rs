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
pub mod chain;
pub mod clock;
pub use ripple_dsp::convolution;
pub mod cpu;
mod cue;
pub mod devices;
pub mod drift;
pub use kinds::drum_buss as drumbuss;
mod dsp;
pub use kinds::echo;
pub mod effects;
pub use ripple_device_sdk::external;
pub mod fm;
pub mod fx;
pub mod fx2;
pub use kinds::hybrid;
pub mod inserts;
pub mod instparams;
pub mod instrument;
pub mod kinds;
pub mod linphase;
pub mod manifests;
pub mod master;
pub mod midifx;
pub mod mpe;
pub mod odds;
mod offline;
pub mod racks;
pub mod relane;
pub mod rings;
pub mod session;
pub use kinds::shifter;
use ripple_dsp::simd;
pub mod splitter;
pub use clock::{Follow, FollowAction, Quant};
pub use session::{NextView, PlayingView, SessionClip, SessionView, SlotEntry, SlotInfo, SCENES};
pub mod ahead;
pub mod autowarp;
pub mod params;
pub mod parchains;
pub mod pool;
pub use kinds::roar;
pub use ripple_dsp::pvoc;
pub mod routing;
pub mod sampler;
pub mod stretch;
pub mod synth;
pub mod taps;
pub mod trackdelay;
pub use kinds::vocoder;
use routing::{Routing, RtView};
pub use routing::{Side, Source, Tap};
pub use taps::Taps;
pub mod wavetable;
// Effects rounds two and three live in kinds/; here too, where they always were.
pub use kinds::amp;
pub mod analog;
pub use kinds::auto_pan as autopan;
pub use kinds::beat_repeat as beatrepeat;
pub use kinds::corpus;
pub mod electric;
pub use kinds::grain_delay as graindelay;
pub mod modulators;
pub mod spectral;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

pub use dsp::{bar_quarters, meter_unit, Meter, TempoMap, TempoSeg};
pub use dsp::{bend_value, curve_shape, pan_gains, BEND_RANGE};
pub use dsp::{nudge_frames, NUDGE_EVERY, NUDGE_JUMP, NUDGE_STEP};
pub use dsp::{tempo_of_onsets, Onsets, FOLLOW_FASTEST, FOLLOW_SLOWEST, ONSET_HOP, ONSET_HOPS};
/// The Device SDK and the pure DSP devices are written against, re-exported so hosts need only
/// the engine (their types are also re-exported where they always were).
pub use ripple_device_sdk;
pub use ripple_device_sdk::{EventKind, NoteEvent, Sample};
pub use ripple_dsp;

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
pub const SAMPLE_RATE: u32 = ripple_dsp::STANDARD_RATE;

/// The most return tracks an engine has ([`Config::returns`]). Every track has a send to each,
/// before or after its fader; a return can send to the returns after it. Return A starts with
/// the reverb and B with the delay, as the two fixed returns of older songs had.
pub const RETURNS: usize = 8;
/// The interface's stereo pairs past the main one that tracks, returns and the cue can play to
/// ([`Command::SetTrackExtOut`], [`Command::SetCueOutput`]): pair `k` (1..=EXT_PAIRS) is outputs
/// `2k + 1` and `2k + 2` (3/4, 5/6, ...), given back by [`Engine::process_outputs`].
pub const EXT_PAIRS: usize = 8;

/// Return `r` is addressed as track `RETURN_LANE + r` in every command that names a track
/// (its gain, pan, mute, solo, sends, devices and plug-ins), and in [`Status`].
pub const RETURN_LANE: usize = 0x1000;

/// The master, in the commands that set a free chain ([`Command::SetDevice`] and the rest) and
/// in [`Command::SetAutomation`] of its devices' parameters.
pub const MASTER_TRACK: usize = 0xffff;
/// Where [`MASTER_TRACK`] lands inside the engine.
const MASTER_SLOT: usize = usize::MAX - 1;

/// The sends that always existed (A and B): their automation codes follow pan.
const FIRST_SENDS: usize = 2;

/// Where the automation codes of sends C onwards start: after the devices', with room for more.
pub const MORE_SENDS_AT: usize = 128;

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

/// One step of a MIDI clip's controller lane: from frame `at` (from the clip's start) the
/// controller has `value`. A lane drawn as a line is sent as many steps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Control {
    pub at: u64,
    /// [`EventKind::Cc`], [`EventKind::Bend`] or [`EventKind::Pressure`].
    pub kind: EventKind,
    /// The controller number, for a CC.
    pub number: u8,
    /// In the kind's range (see [`NoteEvent`]).
    pub value: f32,
}

/// A MIDI clip's notes, sorted by start, and its controller lanes. Shared like audio: the
/// engine hands it back to be freed.
#[derive(Debug, Default)]
pub struct Notes {
    notes: Vec<Note>,
    /// The longest note, so a block can binary-search past notes that ended before it.
    longest: u64,
    /// Every lane's steps together, sorted by time.
    controls: Vec<Control>,
    /// Each note's chance and velocity range ([`odds`]), beside `notes`; empty when every note
    /// is sure.
    odds: Vec<odds::Odds>,
}

impl Notes {
    pub fn new(notes: Vec<Note>) -> Self {
        Self::with_controls(notes, Vec::new())
    }

    /// Notes with controller lanes (pitch bend, CCs, pressure).
    pub fn with_controls(notes: Vec<Note>, controls: Vec<Control>) -> Self {
        Self::with_odds(notes, Vec::new(), controls)
    }

    /// Notes with their chances and velocity ranges (`odds[i]` is note `i`'s; missing ones are
    /// sure) and controller lanes.
    pub fn with_odds(
        mut notes: Vec<Note>,
        odds: Vec<odds::Odds>,
        mut controls: Vec<Control>,
    ) -> Self {
        let (notes, odds) = if odds.iter().all(odds::Odds::is_sure) {
            // Every note sure (nearly every clip): sorted in place, as before chances came
            // (the browser makes these on its audio thread; the pairs cost 6 times as much).
            notes.retain(|n| n.len > 0 && n.pitch < 128);
            notes.sort_by_key(|n| n.start);
            (notes, Vec::new())
        } else {
            let mut both: Vec<(Note, odds::Odds)> = notes
                .into_iter()
                .enumerate()
                .map(|(i, n)| (n, odds.get(i).copied().unwrap_or_default()))
                .filter(|(n, _)| n.len > 0 && n.pitch < 128)
                .collect();
            both.sort_by_key(|(n, _)| n.start);
            let odds: Vec<odds::Odds> = if both.iter().all(|(_, o)| o.is_sure()) {
                Vec::new()
            } else {
                both.iter().map(|(_, o)| *o).collect()
            };
            (both.into_iter().map(|(n, _)| n).collect(), odds)
        };
        let longest = notes.iter().map(|n| n.len).max().unwrap_or(0);
        controls.retain(|c| c.kind != EventKind::Note && c.number < 128 && c.value.is_finite());
        for c in &mut controls {
            c.value = c.kind.clamp(c.value);
        }
        controls.sort_by_key(|c| c.at);
        Self {
            notes,
            longest,
            controls,
            odds,
        }
    }

    /// Note `i`'s velocity this pass (placed at `place`), or `None` when its chance skips it.
    fn velocity_of(&self, i: usize, place: u64) -> Option<f32> {
        let v = self.notes[i].velocity;
        match self.odds.get(i) {
            Some(o) if !o.is_sure() => odds::roll(*o, v, place, i as u64),
            _ => Some(v),
        }
    }

    pub fn as_slice(&self) -> &[Note] {
        &self.notes
    }

    pub fn controls(&self) -> &[Control] {
        &self.controls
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
    /// Float `index` of the device in slot `slot` of the free chain ([`chain::FreeChain`]), in
    /// its own unit.
    Unit { slot: u16, index: u16 },
}

/// Where the free chain's parameters start among the automation codes: slot `s`, float `i`
/// is `UNIT_PARAMS_AT + s * chain::FLOATS + i`.
pub const UNIT_PARAMS_AT: usize = 0x10000;

/// Every automation code is below this (see [`Param::index`]).
pub const PARAMS: usize = MORE_SENDS_AT + RETURNS - FIRST_SENDS;

const _: () = assert!(2 + FIRST_SENDS + params::DEVICE_PARAMS <= MORE_SENDS_AT);

impl Param {
    /// Its code across the engine's boundaries (wasm, the desktop's messages, saved songs):
    /// 0 fader, 1 pan, 2 and 3 sends A and B, then the devices' parameters, then sends C
    /// onwards from [`MORE_SENDS_AT`]. Songs saved with two returns keep their codes.
    pub fn index(self) -> Option<usize> {
        match self {
            Param::Gain => Some(0),
            Param::Pan => Some(1),
            Param::Send(s) if s < FIRST_SENDS => Some(2 + s),
            Param::Send(s) if s < RETURNS => Some(MORE_SENDS_AT + s - FIRST_SENDS),
            Param::Send(_) => None,
            Param::Device(p) => Some(2 + FIRST_SENDS + p.code()),
            Param::Unit { slot, index } if (index as usize) < chain::FLOATS => {
                Some(UNIT_PARAMS_AT + slot as usize * chain::FLOATS + index as usize)
            }
            Param::Unit { .. } => None,
        }
    }

    pub fn from_index(i: usize) -> Option<Self> {
        match i {
            0 => Some(Param::Gain),
            1 => Some(Param::Pan),
            s if s < 2 + FIRST_SENDS => Some(Param::Send(s - 2)),
            s if (MORE_SENDS_AT..PARAMS).contains(&s) => {
                Some(Param::Send(s - MORE_SENDS_AT + FIRST_SENDS))
            }
            u if u >= UNIT_PARAMS_AT => {
                let k = u - UNIT_PARAMS_AT;
                Some(Param::Unit {
                    slot: u16::try_from(k / chain::FLOATS).ok()?,
                    index: (k % chain::FLOATS) as u16,
                })
            }
            d => params::DeviceParam::from_code(d - 2 - FIRST_SENDS).map(Param::Device),
        }
    }

    /// Its place in a track's own automation slots (fader, pan, sends); devices have theirs.
    fn slot(self) -> Option<usize> {
        match self {
            Param::Gain => Some(0),
            Param::Pan => Some(1),
            Param::Send(s) if s < RETURNS => Some(2 + s),
            _ => None,
        }
    }
}

/// Automation: a parameter's value over the timeline, as points (frame, value) joined by
/// straight lines, or by curves where a segment has one ([`dsp::curve_shape`]). Shared like
/// notes: the engine hands it back to be freed.
#[derive(Debug, Default)]
pub struct Envelope {
    points: Vec<(u64, f32)>,
    /// The curve of the segment from each point to the next, -1..1; empty when all are straight.
    curves: Vec<f32>,
}

impl Envelope {
    pub fn new(points: Vec<(u64, f32)>) -> Self {
        Self::with_curves(points.into_iter().map(|(f, v)| (f, v, 0.0)).collect())
    }

    /// Points (frame, value, curve): the curve bends the segment from that point to the next.
    pub fn with_curves(mut points: Vec<(u64, f32, f32)>) -> Self {
        points.retain(|p| p.1.is_finite());
        points.sort_by_key(|p| p.0);
        let curves: Vec<f32> = if points.iter().any(|p| p.2.is_finite() && p.2 != 0.0) {
            points
                .iter()
                .map(|p| {
                    if p.2.is_finite() {
                        p.2.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        Self {
            points: points.into_iter().map(|p| (p.0, p.1)).collect(),
            curves,
        }
    }

    pub fn points(&self) -> &[(u64, f32)] {
        &self.points
    }

    /// Each segment's curve (empty when every segment is straight).
    pub fn curves(&self) -> &[f32] {
        &self.curves
    }

    /// The value at `frame`, or `None` if it has no points.
    pub fn at(&self, frame: u64) -> Option<f32> {
        dsp::envelope_curve_at(&self.points, &self.curves, frame)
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
    #[allow(dead_code)]
    Slot(Box<SlotEntry>),
    #[allow(dead_code)]
    Memory(effects::Memory),
    #[allow(dead_code)]
    TempoMap(Arc<TempoMap>),
    #[allow(dead_code)]
    Shape(Arc<ClipShape>),
    #[allow(dead_code)]
    Taps(Box<Taps>),
    #[allow(dead_code)]
    Wavetable(Arc<wavetable::Wavetable>),
    #[allow(dead_code)]
    Settings(Box<wavetable::WavetableSettings>),
    /// A warped clip's warp (and the windows of one warped as it plays).
    #[allow(dead_code)]
    Warp(Box<stretch::ClipWarp>),
    #[allow(dead_code)]
    Device(Box<chain::Instance>),
    #[allow(dead_code)]
    DeviceParams(Box<chain::DeviceParams>),
    #[allow(dead_code)]
    Layout(Box<chain::RackLayout>),
    /// Anything else boxed that the engine is done with (the Drift and FM synths' settings, a
    /// device's buffers).
    #[allow(dead_code)]
    Any(Box<dyn std::any::Any + Send>),
    #[allow(dead_code)]
    Instrument(Box<dyn instrument::Instrument>),
}

impl From<chain::Freed> for Garbage {
    fn from(f: chain::Freed) -> Self {
        match f {
            chain::Freed::Instance(i) => Garbage::Device(i),
            chain::Freed::Params(p) => Garbage::DeviceParams(p),
            chain::Freed::Layout(l) => Garbage::Layout(l),
            chain::Freed::Envelope(e) => Garbage::Envelope(e),
        }
    }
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
    /// compensation. Read on the audio thread when it is installed and after
    /// [`Command::LatencyChanged`]: keep it a plain getter.
    fn latency(&self) -> u32 {
        0
    }
    /// It must run inside the audio callback: its track is never rendered ahead ([`ahead`]).
    /// (A plug-in in another process, `ripple_vst3::sandbox`, no longer says so since the M24
    /// referee: its waits are timed against the callback wherever it runs.)
    fn live_only(&self) -> bool {
        false
    }
    /// A plug-in that can run a run of its own kind at once (M25): the ones next to it in a
    /// chain, with nothing between them, handed to the first's [`Plugin::process_run`]. `Some`
    /// with itself, for that one to recognise; `None` (the default) runs alone.
    fn run_member(&mut self) -> Option<&mut dyn std::any::Any> {
        None
    }
    /// Processes itself, then each of `rest` in order, over the block, exactly as one
    /// [`Plugin::process`] after another would (`rest` are the plug-ins after it whose
    /// [`Plugin::run_member`] is `Some`; inserts hear no notes). Whether it did: if not, nothing
    /// was touched and the engine processes them one by one. Same rules as `process`.
    fn process_run(
        &mut self,
        rest: &mut [Option<&mut (dyn Plugin + 'static)>],
        transport: &Transport,
        left: &mut [f32],
        right: &mut [f32],
    ) -> bool {
        let _ = (rest, transport, left, right);
        false
    }
    /// Its sidechain input (a VST3 plug-in's first aux input bus, W1): the key it hears in the
    /// next [`Plugin::process`] (or [`Plugin::process_run`]), `None` for silence. Called on the
    /// audio thread before each block of an insert keyed with [`Command::SetPluginKey`]; copy
    /// what it needs (the slices last only for the call). A plug-in not called hears silence.
    fn set_key(&mut self, key: Option<(&[f32], &[f32])>) {
        let _ = key;
    }
    /// Its extra stereo outputs past the main one (a multi-output instrument's outs 3-4,
    /// 5-6 and so on: its aux output buses, W1). At most [`PLUGIN_OUTS`] are heard.
    fn extra_outs(&self) -> usize {
        0
    }
    /// Extra output `k` (0: outs 3-4) as its last [`Plugin::process`] left it, `n` frames, if
    /// it has one and made it (a track whose Audio From is it hears it,
    /// [`Command::SetPluginOut`]). Real-time safe: a getter.
    fn extra_out(&self, k: usize, n: usize) -> Option<(&[f32], &[f32])> {
        let _ = (k, n);
        None
    }
}

/// The most extra outputs of one plug-in other tracks can hear ([`Plugin::extra_out`]): outs
/// 3-4 up to 31-32.
pub const PLUGIN_OUTS: usize = 15;

/// Processes the plug-ins of insert slots `slots` (in that order, empty slots skipped) over a
/// block: runs of plug-ins that can go together ([`Plugin::process_run`]) at once, the rest one
/// by one, each slot's time added to its total in the CPU row (a run's shared evenly).
/// Real-time safe.
pub(crate) fn run_inserts(
    inserts: &mut [Option<Box<dyn Plugin>>],
    slots: &[usize],
    transport: &Transport,
    left: &mut [f32],
    right: &mut [f32],
    cpu: Option<&[AtomicU64]>,
) {
    let mut lent: [Option<&mut (dyn Plugin + 'static)>; INSERTS] = Default::default();
    for (s, p) in inserts.iter_mut().enumerate().take(INSERTS) {
        lent[s] = p.as_deref_mut();
    }
    let mut i = 0;
    while i < slots.len() {
        let s = slots[i];
        i += 1;
        let Some(first) = lent.get_mut(s).and_then(Option::take) else {
            continue;
        };
        // The run after it: the next plug-ins that can join (empty slots between don't count).
        let mut rest: [Option<&mut (dyn Plugin + 'static)>; INSERTS] = Default::default();
        let mut run = [0usize; INSERTS];
        let mut k = 0;
        if first.run_member().is_some() {
            while i < slots.len() && k < INSERTS {
                let Some(slot) = lent.get_mut(slots[i]) else {
                    i += 1;
                    continue;
                };
                let joins = match slot.as_deref_mut() {
                    None => {
                        i += 1;
                        continue;
                    }
                    Some(p) => p.run_member().is_some(),
                };
                if !joins {
                    break;
                }
                rest[k] = slot.take();
                run[k] = slots[i];
                k += 1;
                i += 1;
            }
        }
        let t0 = cpu.map(|_| cpu::now());
        let ran = k > 0 && first.process_run(&mut rest[..k], transport, left, right);
        if !ran {
            if k > 0 {
                // One by one after all: each its own time.
                chain::timed(cpu, cpu::insert(s), || {
                    first.process(transport, &[], left, right)
                });
                for (p, &slot) in rest[..k].iter_mut().zip(&run) {
                    if let Some(p) = p {
                        chain::timed(cpu, cpu::insert(slot), || {
                            p.process(transport, &[], left, right)
                        });
                    }
                }
                continue;
            }
            first.process(transport, &[], left, right);
        }
        if let (Some(row), Some(t0)) = (cpu, t0) {
            let each = cpu::now().wrapping_sub(t0) / (k as u64 + 1);
            for slot in std::iter::once(s).chain(run[..k].iter().copied()) {
                if let Some(total) = row.get(cpu::insert(slot)) {
                    cpu::add(total, each);
                }
            }
        }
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
    /// The tempo at the block's start.
    pub bpm: f64,
    /// The current bar's time signature: `beats` notes of 1/`unit` (the beat counted in
    /// [`Transport::quarters`] is a quarter note whatever the unit).
    pub beats: u32,
    pub unit: u32,
    /// The frame where bar one starts.
    pub offset: u64,
    /// A frame and the beat on it (quarter notes from bar one) that the beat at `position` is
    /// counted from at `bpm`: bar one with a steady tempo, the block's start under a tempo map.
    pub anchor: (u64, f64),
    /// A beat a bar starts on, at or before `position`; bars are `beats`/`unit` long from there.
    pub bar_from: f64,
}

impl Transport {
    /// At `position` with one steady tempo from bar one.
    pub fn steady(playing: bool, position: u64, bpm: f64, beats: u32, offset: u64) -> Self {
        Self {
            playing,
            position,
            bpm,
            beats,
            unit: 4,
            offset,
            anchor: (offset, 0.0),
            bar_from: 0.0,
        }
    }

    /// The same, in `beats`/`unit` (7/8: 7 and 8).
    pub fn with_unit(self, unit: u32) -> Self {
        Self {
            unit: dsp::meter_unit(unit),
            ..self
        }
    }

    /// The position in quarter notes from bar one (negative before it).
    pub fn quarters(&self) -> f64 {
        self.anchor.1
            + (self.position as f64 - self.anchor.0 as f64) * self.bpm / (60.0 * SAMPLE_RATE as f64)
    }

    /// Where the current bar starts, in quarter notes from bar one.
    pub fn bar_start(&self) -> f64 {
        let bar = dsp::bar_quarters(self.beats, self.unit);
        self.bar_from + ((self.quarters() - self.bar_from) / bar).floor() * bar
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
    /// The note, or a CC's controller number.
    pub pitch: u8,
    /// 0..1; zero ends the note. A controller's value (see [`EventKind`]).
    pub velocity: f32,
    pub at: u64,
    /// A note, or a controller moving.
    pub kind: EventKind,
    /// Its MPE channel, plus one; 0 for none ([`NoteEvent::channel`]).
    pub channel: u8,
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
    /// Its clip envelopes and the curve of its fades, if it has either: made on the control
    /// side and handed back with the clip. `None` plays straight fades at a steady level.
    pub shape: Option<Arc<ClipShape>>,
}

/// How a clip's level and pan move over its length (Ableton's clip volume and pan envelopes)
/// and the curve of its fades (equal-power where it crossfades with the clip it meets).
#[derive(Debug, Default)]
pub struct ClipShape {
    /// Equal-power fades in place of straight ones, at its start and at its end.
    pub power_in: bool,
    pub power_out: bool,
    /// Gain (linear, times the clip's gain) and pan (balance, -1..1) over the clip, as points
    /// at frames from where it starts playing. A session clip's start again each loop.
    pub gain: Option<Envelope>,
    pub pan: Option<Envelope>,
}

impl ClipShape {
    /// Whether it changes anything (else a clip plays without one).
    pub fn is_plain(&self) -> bool {
        !self.power_in && !self.power_out && self.gain.is_none() && self.pan.is_none()
    }

    /// A clip's shape from its fade curves and envelope points (frames from its start; none:
    /// no envelope), or `None` when it would change nothing.
    pub fn make(
        power_in: bool,
        power_out: bool,
        gain: Vec<(u64, f32)>,
        pan: Vec<(u64, f32)>,
    ) -> Option<Arc<Self>> {
        let env = |p: Vec<(u64, f32)>| (!p.is_empty()).then(|| Envelope::new(p));
        let shape = Self {
            power_in,
            power_out,
            gain: env(gain),
            pan: env(pan),
        };
        (!shape.is_plain()).then(|| Arc::new(shape))
    }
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
            shape: None,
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
    /// Move the playhead by this many frames while it plays, to bring its beat in phase with
    /// an outside clock (MIDI clock in, Ableton Link) without a seek: a small nudge goes at
    /// most [`dsp::NUDGE_STEP`] every [`dsp::NUDGE_EVERY`] frames (each step declicked, notes
    /// held: the playhead slews, as Live's sync does), a large one at once. Each
    /// nudge replaces what is left of the last (it is a fresh measure of the error, so
    /// repeated measures never add up); it waits while recording (a gap would split the takes)
    /// and through a count-in, and a stop or seek drops it.
    NudgePhase(i64),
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
    /// Plays a track into its sends only: its own output (to its group's bus or the master) is
    /// left out, its sends as they are. A frozen group's tracks that send to returns play
    /// their own frozen recordings this way, since the group's recording holds what they gave
    /// its bus (the page's `frozen.sends`, core/lite.js).
    SetTrackSendsOnly {
        track: usize,
        on: bool,
    },
    SetTrackSolo {
        track: usize,
        solo: bool,
    },
    /// Track Delay ([`trackdelay`]): the track (or return) heard `frames` later (positive) or
    /// earlier (negative, through delay compensation) than the rest. `line`: left `None` by
    /// the page; [`Controller::send`] puts in a line with room for a longer delay than the
    /// track has, and the engine hands back the one it lets go of.
    SetTrackDelay {
        track: usize,
        frames: i32,
        line: Option<Box<trackdelay::Line>>,
    },
    /// Switches a track (or return) on or off ([`rings`]): off, it makes no sound and costs
    /// nothing, its voices let go of. `rings`: left `None` by the page; [`Controller::send`]
    /// puts in the track's delay-compensation rings to swap in (empty ones going off, full
    /// ones coming back on), and the engine hands the old ones back.
    SetTrackActive {
        track: usize,
        active: bool,
        rings: Option<Box<rings::Rings>>,
    },
    AddClip {
        track: usize,
        clip: Clip,
    },
    /// A warped clip: [`Command::AddClip`] with how its warp follows the tempo. A render
    /// ([`stretch::ClipWarp::rendered`]) moves with its beat when the tempo changes; one warped
    /// as it plays ([`stretch::ClipWarp::live`]) plays its sample (the recording) placed by
    /// beats, so the tempo is heard at once. Its warp goes back with the clip.
    AddWarpedClip {
        track: usize,
        clip: Clip,
        warp: Box<stretch::ClipWarp>,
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
    /// A mark the controller numbers its requests with ([`Status::ack`]): stored once every
    /// command sent before it has been applied, so a status read afterwards is known to show
    /// them (a seek's new position, not the old one).
    Ack(u64),
    /// Playback wraps from `end` back to `start` (frames) while set; `None` turns looping off.
    SetLoop(Option<(u64, u64)>),
    /// The tempo grid the metronome follows: beats (quarter notes) per minute, the time
    /// signature (`beats`/`unit`: 7 and 8 for 7/8; `unit` 4 for every song before
    /// denominators), and where beat one of bar one falls (frames).
    SetTempo {
        bpm: f32,
        beats: u32,
        unit: u32,
        offset: u64,
    },
    /// The tempo as it changes (steps, ramps, time signatures), which then takes the place of
    /// [`Command::SetTempo`]'s grid for the metronome and for what follows the tempo; `None`
    /// goes back to that grid. The old map goes back to be freed.
    SetTempoMap(Option<Arc<TempoMap>>),
    /// Taps on tracks, groups and returns after their faders (stems in one pass, for an
    /// export); `None` takes them off. The old taps go back to be freed.
    SetTaps(Option<Box<Taps>>),
    SetMetronome(bool),
    /// Frames of count-in (clicks only) before playback starts on the next `Play`. 0 for none.
    SetCountIn(u64),
    /// How much of a track goes to a return, as a gain. A return sends only to later returns.
    SetTrackSend {
        track: usize,
        send: usize,
        amount: f32,
    },
    /// Whether a send is taken before the track's fader and pan (`pre`) or after them (the
    /// default). Both are after its devices and its mute.
    SetSendPre {
        track: usize,
        send: usize,
        pre: bool,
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
    /// The first source of sidechain 0 (the compressor) or 1 (the gate): see
    /// [`Command::SetSidechainSource`].
    SetSidechain {
        track: usize,
        device: devices::Device,
        source: Option<usize>,
        pre: bool,
    },
    /// One of a track's (a group's, a return's) Reverb, Delay, Auto Filter, Chorus, Phaser or
    /// Multiband settings. [`Controller::send`] hands a track's Reverb or Delay buffers over
    /// first, the first time one is switched on (a return has them from the start).
    SetTrackEffect {
        track: usize,
        effect: effects::Effect,
    },
    /// Buffers for a track's Reverb or Delay, made on the control side (sent by
    /// [`Controller::send`]; any it had go back to be freed).
    SetTrackEffectMemory {
        track: usize,
        memory: effects::Memory,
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
    /// A plug-in's latency changed (VST3's restartComponent): compensate again.
    LatencyChanged,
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
    /// A note on or off, or a controller, played live as [`Command::NoteOn`],
    /// [`Command::NoteOff`] and [`Command::Control`] are, with its MPE channel
    /// ([`NoteEvent::channel`]): two fingers on one pitch on two channels are two notes, each
    /// bent and ended by its own channel. `event.at` is not used.
    Played {
        track: usize,
        event: NoteEvent,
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
    /// The song's tempo all at once: the grid of [`Command::SetTempo`] and the map of
    /// [`Command::SetTempoMap`]. With `keep` the music keeps its place, as in Live: the
    /// transport, the loop and every frame the session holds move to the frame of the same
    /// beat under the new tempo, in one step. With `at` it happens as the rolling playhead
    /// reaches that frame (a scene's tempo, on its launch frame); a later one with `at`
    /// replaces one waiting, and stopping drops it. Old maps go back to be freed.
    Retime {
        bpm: f32,
        beats: u32,
        unit: u32,
        offset: u64,
        map: Option<Arc<TempoMap>>,
        keep: bool,
        at: Option<u64>,
    },
    /// Session view: the clip in slot `scene` (0..[`SCENES`]) of a track's table, with its
    /// follow action, legato and loop in beats, or none. The engine launches from the table
    /// on its own (follow actions, Repeat, an edited slot taking over at its next loop). What
    /// was there goes back; a clip that plays from it plays on.
    SetSlot {
        track: usize,
        scene: usize,
        slot: Option<Box<SlotEntry>>,
    },
    /// Session view: plays the clip in slot `scene` of the track's table from frame `at`, as
    /// [`Command::Launch`] does, its loop counted from `origin` (legato) if given. Refused
    /// for an empty slot.
    LaunchSlot {
        track: usize,
        scene: u16,
        at: u64,
        origin: Option<u64>,
    },
    /// Session view: Repeat held on a slot (launched again on each line of the quantisation
    /// once it has started), or let go (`None`).
    Repeat {
        track: usize,
        repeat: Option<(u16, Quant)>,
    },
    /// Seeds the dice of the follow actions.
    SeedSession(u64),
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
    /// A controller moved live (pitch bend, the mod wheel, the sustain pedal...), heard from
    /// the next block on a track that is listening, as [`Command::NoteOn`]. `value` is in the
    /// kind's range (see [`EventKind`]); `number` is a CC's controller.
    Control {
        track: usize,
        kind: EventKind,
        number: u8,
        value: f32,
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
    /// One of the Sampler's key/velocity zones (`zone` 0..[`sampler::ZONES`]).
    SetSamplerZone {
        track: usize,
        zone: usize,
        settings: sampler::ZoneSettings,
    },
    /// One Sampler zone's sample, or none. The one it held goes back to the controller.
    SetSamplerZoneSample {
        track: usize,
        zone: usize,
        sample: Option<Arc<Sample>>,
    },
    /// The Wavetable synth's settings (an instrument track playing [`sampler::Kind::Wavetable`]).
    /// Boxed, so they don't make every command in the queue as big as they are (268 bytes); the
    /// box goes back to the controller to be freed.
    SetWavetable {
        track: usize,
        settings: Box<wavetable::WavetableSettings>,
    },
    /// The Drift synth's settings (an instrument track playing [`sampler::Kind::Drift`]); the
    /// box goes back to the controller.
    SetDrift {
        track: usize,
        settings: Box<drift::DriftSettings>,
    },
    /// The FM synth's settings ([`sampler::Kind::Fm`]); the box goes back to the controller.
    SetFm {
        track: usize,
        settings: Box<fm::FmSettings>,
    },
    /// Settings as numbers for the built-in instruments of round four
    /// ([`instrument::Builtin::set_synth3`]): `kind` 1 the Sampler's mode and slices, 6 the
    /// Analog synth, 7 the Electric piano. The box goes back to the controller.
    SetSynth3 {
        track: usize,
        kind: u8,
        floats: Box<[f32; instrument::SYNTH3_FLOATS]>,
    },
    /// One of the Wavetable synth's oscillators' tables (`osc` 0 or 1), made on the control
    /// side, or none. The one it held goes back to the controller.
    SetWavetableTable {
        track: usize,
        osc: usize,
        table: Option<Arc<wavetable::Wavetable>>,
    },
    /// A registered instrument's sample (the Granulator's: `code` its
    /// [`instrument::InstrumentInfo`] code), or none. The one it held goes back to the
    /// controller.
    SetInstrumentSample {
        track: usize,
        code: u8,
        sample: Option<Arc<Sample>>,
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
    /// A track's MIDI effects (Arpeggiator, Chord, Scale, Note Length, Random, Velocity),
    /// before its instrument: on its clips' notes and on live input.
    SetMidiFx {
        track: usize,
        settings: midifx::MidiFxSettings,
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
    /// Puts a device in slot `slot` of a track's (a return's, the master's: track
    /// [`MASTER_TRACK`]) free chain, or empties it. Make one with [`Controller::device`]. What was
    /// there goes back to be freed.
    SetDevice {
        track: usize,
        slot: usize,
        device: Option<Box<chain::Instance>>,
    },
    /// New settings for the device in a slot (on, and its numbers); the box goes back.
    SetDeviceParams {
        track: usize,
        slot: usize,
        params: Box<chain::DeviceParams>,
    },
    /// The order the top of a free chain runs in. The first one makes the owner run its free
    /// chain in place of its fixed devices.
    SetDeviceOrder {
        track: usize,
        order: chain::Order,
    },
    /// New buffers for the device in a slot, made on the control side ([`Controller::send`]
    /// sends them ahead of the settings that need them: a Hybrid Reverb's impulse response);
    /// the ones it held go back.
    SetDeviceMemory {
        track: usize,
        slot: usize,
        memory: Box<dyn std::any::Any + Send>,
    },
    /// A rack's chains and macro mappings; the old layout goes back.
    /// The chains of an Instrument Rack, a Drum Rack or a MIDI Effect Rack in slot `slot`:
    /// what each runs, its zones, mix, choke group and sends, and a Drum Rack's return chains
    /// ([`racks::ChainLayout`]). The old layout goes back to be freed.
    SetChainLayout {
        track: usize,
        slot: usize,
        layout: Box<racks::ChainLayout>,
    },
    /// The built-in instruments of a rack's chain (`track` is a chain lane,
    /// [`racks::chain_lane`]), or none. Sent by the [`Controller`] on its own ahead of the first
    /// [`Command::SetInstrument`] for a chain lane, and in place of turning one off.
    SetChainInstrument {
        track: usize,
        inst: Option<Box<instrument::Builtin>>,
    },
    /// A registered instrument ([`instrument::instruments`], at `index`) for a track's or a
    /// rack chain's built-in instrument, made on the control side. Sent by the [`Controller`]
    /// on its own ahead of the first command that needs it ([`Command::SetInstrumentKind`],
    /// [`Command::SetSynth3`], [`Command::SetInstrumentSample`]), so a track holds only the
    /// kinds it has played. One already there, or one with no place, goes back.
    SetUnitInstrument {
        track: usize,
        index: u8,
        unit: Box<dyn instrument::Instrument>,
    },
    /// Buffers for a track's (a rack chain's) registered instrument `code` that follow its
    /// settings (a Patch Instrument's loaded patch: [`chain::instrument_memory`]), made on the
    /// control side. Sent by the [`Controller`] on its own ahead of the [`Command::SetSynth3`]
    /// that needs them; what it held goes back.
    SetInstrumentMemory {
        track: usize,
        code: u8,
        memory: Box<dyn std::any::Any + Send>,
    },
    SetRackLayout {
        track: usize,
        slot: usize,
        layout: Box<chain::RackLayout>,
    },
    /// Automates one of a track's parameters, or stops (`None`): while set, the envelope's
    /// value at the playhead takes the place of the set value. The old envelope goes back.
    SetAutomation {
        track: usize,
        param: Param,
        envelope: Option<Arc<Envelope>>,
    },
    /// Source `index` (0..[`routing::KEY_SOURCES`]) of one of a track's sidechains (`key`,
    /// 0..[`routing::SIDECHAINS`]): what the sources make at their taps is summed into the key,
    /// which the compressors and gates that name it hear (the fixed chain's compressor key 0,
    /// its gate key 1). Refused if it would make a loop.
    SetSidechainSource {
        track: usize,
        key: usize,
        index: usize,
        source: Option<usize>,
        tap: Tap,
    },
    /// Audio From: what a track records and monitors in place of the interface's input:
    /// another track or group at one of its taps, a return (`RETURN_LANE + r`; heard a block
    /// late, and the track's own sends stay off so nothing feeds back), or the master
    /// ([`MASTER_TRACK`], resampling: recorded, not played on, so nothing feeds back); `None`
    /// for the interface again. Refused if it would make a loop.
    SetAudioFrom {
        track: usize,
        from: Option<(usize, Tap)>,
    },
    /// W1: with an Audio From naming a track (not a return or the master), whether the track
    /// hears that track's instrument plug-in's extra output `out` (0: outs 3-4,
    /// [`Plugin::extra_out`]; up to [`PLUGIN_OUTS`]) in place of the track at its tap, as
    /// Live's "Audio From: <track> | <plug-in> 3/4". `None`: the track itself again.
    SetPluginOut {
        track: usize,
        out: Option<usize>,
    },
    /// W1: which of a track's sidechains (0..[`routing::SIDECHAINS`]) the plug-in in insert
    /// `slot` hears on its sidechain input ([`Plugin::set_key`]), or none (silence).
    SetPluginKey {
        track: usize,
        slot: usize,
        key: Option<usize>,
    },
    /// MIDI From: an instrument track also plays what another track's notes (its clips and its
    /// live input, after its MIDI effects) while it listens (armed, or monitoring In). Refused
    /// if it would make a loop, or a track would hear more than [`routing::MIDI_INS`] tracks.
    SetMidiFrom {
        track: usize,
        from: Option<usize>,
    },
    /// MIDI To: a track's notes go to another track (heard there while it listens) in place of
    /// its own instrument, which falls silent. Refused as [`Command::SetMidiFrom`].
    SetMidiTo {
        track: usize,
        to: Option<usize>,
    },
    /// A track's (a group's, a return's) side of the crossfader, or none.
    SetCrossfade {
        track: usize,
        side: Option<Side>,
    },
    /// Where the crossfader is: -1 all A, 0 the middle (both full), 1 all B.
    SetCrossfader(f32),
    /// The punch-in and punch-out locators (frames): armed tracks record only from `start`
    /// and before `end`; either may be off.
    SetPunch {
        start: Option<u64>,
        end: Option<u64>,
    },
    /// The cue bus: plays `sample` once from its start straight to the output, after the master
    /// and its meters (a browser preview), at `gain`; `None` stops it. The one it held goes
    /// back to the controller.
    SetCue {
        sample: Option<Arc<Sample>>,
        gain: f32,
    },
    /// Where a track (or a return, by its lane) that feeds the master plays instead, as Live's
    /// Audio To "Ext. Out": 0 the master, `k` in 1..=[`EXT_PAIRS`] the interface's pair `k`
    /// (after its fader, pan, mute and solo; the master and its meters never hear it). Only
    /// [`Engine::process_outputs`] gives those pairs out: a render hears the master alone.
    SetTrackExtOut {
        track: usize,
        pair: u8,
    },
    /// Where the cue (a browser preview) and the metronome play, as Live's Cue Out: 0 the main
    /// out, `k` the interface's pair `k` (see [`Command::SetTrackExtOut`]).
    SetCueOutput(u8),
    /// Renumbers the tracks ([`relane`]): each moves, as it is, to its new lane, and every
    /// route naming a lane follows. Sent by [`Controller::relane`], which renumbers the
    /// control side's own bookkeeping with it. It waits for a callback with nothing rendered
    /// ahead ([`ahead::reshapes`]).
    Relane(Box<relane::Relane>),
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
    /// How many return tracks there are (up to [`RETURNS`]); each keeps its reverb and delay.
    pub returns: usize,
    /// Voices of each track's Wavetable synth.
    pub voices: usize,
    /// Worker threads that run independent tracks side by side (the desktop app: one fewer
    /// than the cores, [`pool::default_workers`]). Zero runs everything on the audio thread,
    /// as the browser's AudioWorklet does. The mix is bit for bit the same either way.
    pub workers: usize,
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
            returns: RETURNS,
            voices: 16,
            workers: 0,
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
    /// N7f: the power of what each track (then each return) sent on since it was last read: the
    /// sum over its frames of the two channels' mean square, in [`POWER_ONE`]ths (a true RMS
    /// meter's input); the master's per channel; the frames those sums cover.
    track_power: Box<[AtomicU64]>,
    master_power: [AtomicU64; 2],
    power_frames: AtomicU64,
    /// How many of the track slots are tracks; return r's meters follow at `tracks + r`.
    tracks: usize,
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
    /// Blocks an armed track couldn't record because its input channel isn't on the
    /// interface (opened without inputs, or with fewer than it listens to).
    record_missed: AtomicU64,
    /// The last [`Command::Ack`] applied.
    ack: AtomicU64,
    /// Whether the cue bus is playing a preview.
    cue: AtomicBool,
    /// Where the transport is in beats (quarter notes from bar one) and the tempo there, as of
    /// the last block, with the position they go with (f64 bits): for MIDI clock and Link.
    beat: AtomicU64,
    bpm: AtomicU64,
    beat_at: AtomicU64,
    /// The master's glue compressor and limiter: deepest reduction since last read, dB.
    master_reduction: [AtomicU32; 2],
    /// Momentary, short-term and integrated loudness of the output, LUFS as f32 bits.
    loudness: [AtomicU32; 3],
    /// The last [`master::SCOPE`] frames of the output (left and right averaged), as f32 bits,
    /// a ring; `scope_at` counts every frame written. For the spectrum analyser.
    scope: Box<[AtomicU32]>,
    scope_at: AtomicU64,
    /// Each track's session, as [`SessionView`] packs it (see [`Status::session`]).
    session: Box<[SessionWords]>,
    /// Tempo changes that waited for their frame ([`Command::Retime`] with `at`) and came.
    retimed: AtomicU32,
    /// The CPU meters ([`cpu`]): ticks the timed callbacks took, and per lane (tracks,
    /// returns, the master) a row of [`cpu::ROW`] running totals.
    cpu_ticks: AtomicU64,
    cpu: Box<[AtomicU64]>,
    /// Frames since a callback was last timed, whether this one is ([`cpu::sampled`]), and
    /// the frames the timed ones played.
    cpu_since: AtomicU64,
    cpu_on: AtomicBool,
    cpu_sampled: AtomicU64,
}

/// A track's [`SessionView`] in words, behind a sequence number: odd while it is written, so
/// a reader on another thread sees one whole view.
#[derive(Debug, Default)]
struct SessionWords {
    seq: AtomicU32,
    w: [AtomicU64; 7],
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

    fn new(tracks: usize, returns: usize) -> Self {
        let all = tracks + returns;
        Self {
            position: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            track_peaks: (0..all).map(|_| AtomicU32::new(0)).collect(),
            master_peak: [AtomicU32::new(0), AtomicU32::new(0)],
            track_power: (0..all).map(|_| AtomicU64::new(0)).collect(),
            master_power: [AtomicU64::new(0), AtomicU64::new(0)],
            power_frames: AtomicU64::new(0),
            tracks,
            track_reduction: (0..all).map(|_| AtomicU32::new(0)).collect(),
            track_pads: (0..all).map(|_| AtomicU32::new(0)).collect(),
            refused: AtomicU64::new(0),
            latency: AtomicU32::new(0),
            leaked: AtomicU64::new(0),
            recording: AtomicBool::new(false),
            counting: AtomicU64::new(0),
            record_dropped: AtomicU64::new(0),
            record_missed: AtomicU64::new(0),
            ack: AtomicU64::new(0),
            cue: AtomicBool::new(false),
            beat: AtomicU64::new(0),
            bpm: AtomicU64::new(120f64.to_bits()),
            beat_at: AtomicU64::new(0),
            master_reduction: [AtomicU32::new(0), AtomicU32::new(0)],
            loudness: [0, 1, 2].map(|_| AtomicU32::new(f32::NEG_INFINITY.to_bits())),
            scope: (0..master::SCOPE).map(|_| AtomicU32::new(0)).collect(),
            scope_at: AtomicU64::new(0),
            session: (0..all).map(|_| SessionWords::default()).collect(),
            retimed: AtomicU32::new(0),
            cpu_ticks: AtomicU64::new(0),
            cpu_since: AtomicU64::new(cpu::EVERY),
            cpu_on: AtomicBool::new(false),
            cpu_sampled: AtomicU64::new(0),
            cpu: (0..(all + 1) * cpu::ROW)
                .map(|_| AtomicU64::new(0))
                .collect(),
        }
    }

    /// How many lanes the CPU meters have: the tracks, the returns, then the master.
    pub fn cpu_lanes(&self) -> usize {
        self.cpu.len() / cpu::ROW
    }

    /// Where a lane (a track, `RETURN_LANE + r`, [`MASTER_TRACK`]) is in the CPU meters.
    pub fn cpu_slot(&self, lane: usize) -> Option<usize> {
        if lane == MASTER_TRACK {
            return Some(self.cpu_lanes() - 1);
        }
        Some(self.slot(lane)).filter(|&i| i < self.cpu_lanes() - 1)
    }

    /// Running total `j` ([`cpu::ROW`]) of the CPU meters' lane `i` ([`Status::cpu_slot`]).
    pub fn cpu_total(&self, i: usize, j: usize) -> u64 {
        self.cpu
            .get(i * cpu::ROW + j)
            .map_or(0, |a| a.load(Ordering::Relaxed))
    }

    /// The running totals of a lane's row, for the audio side to add to.
    fn cpu_row(&self, lane: usize) -> Option<&[AtomicU64]> {
        self.cpu_at(self.cpu_slot(lane)?)
    }

    /// The row of the engine's lane `i` (tracks, then returns: the engine's own order), while
    /// this block times its tracks and devices.
    fn cpu_at(&self, i: usize) -> Option<&[AtomicU64]> {
        if !self.cpu_on.load(Ordering::Relaxed) {
            return None;
        }
        self.cpu.get(i * cpu::ROW..(i + 1) * cpu::ROW)
    }

    /// Starts a callback of `frames`: whether it times its tracks and devices (the audio
    /// thread's).
    fn cpu_begin(&self, frames: usize) -> bool {
        let since = self.cpu_since.load(Ordering::Relaxed);
        let (on, next) = cpu::sampled(since, frames as u64);
        self.cpu_since.store(next, Ordering::Relaxed);
        self.cpu_on.store(on, Ordering::Relaxed);
        on
    }

    /// Writes a track's session view (the audio thread, once a block).
    fn write_session(&self, track: usize, v: &SessionView) {
        let Some(r) = self.session.get(track) else {
            return;
        };
        let p = v.playing.unwrap_or_default();
        let n = v.next.unwrap_or_default();
        let scene = |s: Option<u16>| s.map_or(0, |s| s as u64 + 1);
        let flags = v.active as u64
            | (n.stop as u64) << 1
            | (n.auto as u64) << 2
            | (n.follow as u64) << 3
            | (v.playing.is_some() as u64) << 4
            | (v.next.is_some() as u64) << 5
            | (v.launches as u64) << 32;
        let words = [
            flags,
            scene(p.scene) | scene(n.scene) << 16,
            p.base,
            p.start,
            p.loop_start,
            p.loop_len,
            n.at,
        ];
        let s = r.seq.load(Ordering::Relaxed);
        r.seq.store(s.wrapping_add(1), Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Release);
        for (a, w) in r.w.iter().zip(words) {
            a.store(w, Ordering::Relaxed);
        }
        r.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    /// How many tempo changes that waited for their frame have come (a scene's tempo landed).
    pub fn retimed(&self) -> u32 {
        self.retimed.load(Ordering::Relaxed)
    }

    /// What a track's session does: what plays (from which slot, its loop's base and the
    /// time round it is in) and what waits, as of the last block. Readable from any thread.
    /// A return's (its envelope clips) is at `RETURN_LANE + r`.
    pub fn session(&self, track: usize) -> SessionView {
        let Some(r) = self.session.get(self.slot(track)) else {
            return SessionView::default();
        };
        let mut w = [0u64; 7];
        for _ in 0..64 {
            let s1 = r.seq.load(Ordering::Acquire);
            for (x, a) in w.iter_mut().zip(&r.w) {
                *x = a.load(Ordering::Relaxed);
            }
            std::sync::atomic::fence(Ordering::Acquire);
            if s1 % 2 == 0 && r.seq.load(Ordering::Relaxed) == s1 {
                break;
            }
            std::hint::spin_loop();
        }
        let flag = |b: u32| w[0] >> b & 1 == 1;
        let scene = |x: u64| (x & 0xffff).checked_sub(1).map(|s| s as u16);
        SessionView {
            active: flag(0),
            launches: (w[0] >> 32) as u32,
            playing: flag(4).then(|| PlayingView {
                scene: scene(w[1]),
                base: w[2],
                start: w[3],
                loop_start: w[4],
                loop_len: w[5],
            }),
            next: flag(5).then(|| NextView {
                scene: scene(w[1] >> 16),
                stop: flag(1),
                at: w[6],
                auto: flag(2),
                follow: flag(3),
            }),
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
    /// Where a track's meters are: return r (`RETURN_LANE + r`) after the tracks.
    fn slot(&self, track: usize) -> usize {
        match track.checked_sub(RETURN_LANE) {
            Some(r) => self.tracks + r,
            None if track < self.tracks => track,
            None => usize::MAX,
        }
    }

    /// The track's peak level since the last call, and resets it (a return's at
    /// `RETURN_LANE + r`).
    pub fn take_track_peak(&self, track: usize) -> f32 {
        self.track_peaks
            .get(self.slot(track))
            .map_or(0.0, |p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
    }
    /// N7f: the frames the power sums cover since the last call, and resets them. Read it
    /// before the sums ([`Status::take_track_power`]): a block that lands between the reads
    /// is counted in the next read's.
    pub fn take_power_frames(&self) -> u64 {
        self.power_frames.swap(0, Ordering::Relaxed)
    }
    /// N7f: a track's (a return's at `RETURN_LANE + r`) power since the last call, the sum
    /// over its frames of its two channels' mean square, and resets it; divided by
    /// [`Status::take_power_frames`] it is the mean square a true RMS meter shows.
    pub fn take_track_power(&self, track: usize) -> f64 {
        self.track_power
            .get(self.slot(track))
            .map_or(0.0, |p| p.swap(0, Ordering::Relaxed) as f64 / POWER_ONE)
    }
    /// N7f: the master's left and right power since the last call (sums of squares).
    pub fn take_master_power(&self) -> [f64; 2] {
        [0, 1].map(|c| self.master_power[c].swap(0, Ordering::Relaxed) as f64 / POWER_ONE)
    }
    /// The master's left and right peaks since the last call, and resets them.
    pub fn take_master_peak(&self) -> [f32; 2] {
        [0, 1].map(|c| f32::from_bits(self.master_peak[c].swap(0, Ordering::Relaxed)))
    }
    /// A return's peak level since it was last read.
    pub fn take_return_peak(&self, ret: usize) -> f32 {
        self.track_peaks
            .get(self.tracks + ret)
            .map_or(0.0, |p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
    }

    /// How far a track's compressor turned it down since this was last read, dB (positive).
    pub fn take_track_reduction(&self, track: usize) -> f32 {
        self.track_reduction
            .get(self.slot(track))
            .map_or(0.0, |p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
    }

    /// The Drum Rack pads a track started since the last call (bit 0 the first pad, note 36),
    /// and resets them: for lighting the pads.
    pub fn take_track_pads(&self, track: usize) -> u32 {
        self.track_pads
            .get(self.slot(track))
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
    /// The timeline frame, beat (quarter notes from bar one) and tempo of the transport as of
    /// the last block, read together.
    pub fn beat(&self) -> (u64, f64, f64) {
        loop {
            let at = self.beat_at.load(Ordering::Acquire);
            let beat = f64::from_bits(self.beat.load(Ordering::Acquire));
            let bpm = f64::from_bits(self.bpm.load(Ordering::Acquire));
            if at != u64::MAX && self.beat_at.load(Ordering::Acquire) == at {
                return (at, beat, bpm);
            }
        }
    }

    /// Whether the cue bus is playing a preview ([`Command::SetCue`]).
    pub fn cue_playing(&self) -> bool {
        self.cue.load(Ordering::Relaxed)
    }

    pub fn record_dropped(&self) -> u64 {
        self.record_dropped.load(Ordering::Relaxed)
    }

    /// Blocks armed tracks couldn't record for want of their input channel. Should be 0.
    pub fn record_missed(&self) -> u64 {
        self.record_missed.load(Ordering::Relaxed)
    }

    /// The last [`Command::Ack`] the engine applied: every command sent before it is in effect
    /// in what the status shows (0 before any).
    pub fn ack(&self) -> u64 {
        self.ack.load(Ordering::Acquire)
    }
}

/// The header of one block of recorded audio in the record ring; `frames` stereo frames
/// (interleaved left, right) follow it in the data ring.
#[derive(Debug, Clone, Copy)]
struct RecordChunk {
    track: usize,
    start: u64,
    frames: usize,
    /// Recorded from inside the engine (Audio From): already in place, so the interface's
    /// latency is not taken off.
    internal: bool,
}

/// A recording in progress on the control side.
struct Take {
    track: usize,
    internal: bool,
    start: u64,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Take {
    fn end(&self) -> u64 {
        self.start + self.left.len() as u64
    }
}

/// Copies one block of a track's recording, starting at timeline frame `start`, into the record
/// ring (only what the punch locators let through), or counts it as dropped.
fn record_block(
    (data, chunks, status): (
        &mut rtrb::Producer<f32>,
        &mut rtrb::Producer<RecordChunk>,
        &Status,
    ),
    track: usize,
    start: u64,
    l: &[f32],
    r: &[f32],
    punch: (Option<u64>, Option<u64>),
    internal: bool,
) {
    let Some((at, frames)) = routing::punch_span(start, l.len(), punch.0, punch.1) else {
        return;
    };
    if data.slots() < frames * 2 || chunks.slots() == 0 {
        status.record_dropped.fetch_add(1, Ordering::Relaxed);
        return;
    }
    for i in at..at + frames {
        let _ = data.push(l[i]);
        let _ = data.push(r[i]);
    }
    let _ = chunks.push(RecordChunk {
        track,
        start: start + at as u64,
        frames,
        internal,
    });
}

/// Sends `g` back to be freed; never frees on the audio thread: leaks instead, and says so.
fn give_back(returned: &mut rtrb::Producer<Garbage>, status: &Status, g: Garbage) {
    if let Err(rtrb::PushError::Full(g)) = returned.push(g) {
        std::mem::forget(g);
        status.leaked.fetch_add(1, Ordering::Relaxed);
    }
}

/// A session clip let go of: its box goes back (a slot reference has none).
fn discard_held(returned: &mut rtrb::Producer<Garbage>, status: &Status, h: session::Held) {
    match h {
        session::Held::Own(c) => give_back(returned, status, Garbage::Session(c)),
        session::Held::Retired(e) => give_back(returned, status, Garbage::Slot(e)),
        session::Held::Slot(_) => {}
    }
}

/// The fixed point the power sums are kept in (a sum of squares of 1.0 is `POWER_ONE`).
pub const POWER_ONE: f64 = 4_294_967_296.0;
/// The most one block adds to a power sum (a runaway level can't wrap it).
const POWER_BLOCK_MAX: f64 = 1.0e8;

/// Adds one block's sum of squares to a power sum (fixed point: no float atomics).
fn add_power(slot: &AtomicU64, sum: f32) {
    if sum > 0.0 && sum.is_finite() {
        let v = (sum as f64).min(POWER_BLOCK_MAX) * POWER_ONE;
        slot.fetch_add(v as u64, Ordering::Relaxed);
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
    /// How many tracks and returns the engine has, to place `RETURN_LANE + r` after the tracks.
    tracks: usize,
    returns: usize,
    /// Per track and return, the insert buffers handed over: 1 the Reverb's, 2 the Delay's.
    fx_memory: Vec<u8>,
    /// What a free chain's devices are made with.
    make: chain::MakeCtx,
    /// The devices in free-chain slots whose buffers follow their settings (a Hybrid Reverb's
    /// impulse response), by owner and slot: their kind and what their buffers were made for.
    renewals: std::collections::HashMap<(usize, usize), (u16, u64)>,
    /// The rack chain lanes whose instruments have been made ([`Command::SetChainInstrument`]).
    chain_made: std::collections::HashSet<usize>,
    /// The registered instruments made for each lane's built-in instrument, by lane and place
    /// ([`Command::SetUnitInstrument`]).
    units_made: std::collections::HashSet<(usize, u8)>,
    /// What each lane's registered instruments' buffers were made for
    /// ([`Command::SetInstrumentMemory`]), by lane and instrument code.
    unit_renewals: std::collections::HashMap<(usize, u8), u64>,
    /// Voices per instrument, for the chains' instruments.
    voices: usize,
    /// The most delay compensation a track can add ([`Config::max_latency`]): its rings' room.
    max_latency: usize,
    /// Per track and return, the room of the Track Delay line handed over ([`trackdelay`]).
    delay_room: Vec<usize>,
}

/// A command the queue had no room for; try again after the next block.
#[derive(Debug)]
pub struct QueueFull(pub Command);

impl Controller {
    /// A device of kind `code` ([`chain::KINDS`]) with these settings, on or bypassed, for
    /// [`Command::SetDevice`]: made here, with its buffers. `None` for a code that is no kind.
    /// Gives the Hybrid Reverb in `slot` of `track` a response of the song's own (a sample at
    /// 48 kHz; see [`hybrid::HybridMemory::user`]), made here. The device keeps it until its
    /// kind leaves User or the device is made again.
    #[allow(clippy::result_large_err)]
    pub fn device_ir(&mut self, track: usize, slot: usize, ir: &Sample) -> Result<(), QueueFull> {
        let memory = Box::new(hybrid::HybridMemory::user(&ir.left, &ir.right, track));
        self.send(Command::SetDeviceMemory {
            track,
            slot,
            memory,
        })
    }

    /// The lane and registered instrument a command needs made first, if not made yet: a
    /// track's or a return's own, or a rack chain's whose instrument is made.
    fn unit_needed(&self, command: &Command) -> Option<(usize, u8)> {
        let (track, index) = match command {
            Command::SetInstrumentKind {
                track,
                kind: sampler::Kind::Unit(i),
            } => (*track, *i),
            Command::SetSynth3 { track, kind, .. } => {
                (*track, instrument::instrument_index(*kind)?)
            }
            Command::SetInstrumentSample { track, code, .. } => {
                (*track, instrument::instrument_index(*code)?)
            }
            _ => return None,
        };
        let has_builtin = match racks::chain_of(track) {
            Some(_) => self.chain_made.contains(&track),
            None => track < self.tracks + self.returns,
        };
        (has_builtin
            && (index as usize) < instrument::instruments().count()
            && !self.units_made.contains(&(track, index)))
        .then_some((track, index))
    }

    /// Renumbers the tracks: lane `i` (`i < to.len()`) becomes lane `to[i]`, with all it
    /// holds ([`Command::Relane`], [`relane`]). `to` must be a permutation of `0..to.len()`
    /// and no longer than the engine's tracks: otherwise nothing is sent and it returns
    /// `Ok(false)`. This side's own per-lane bookkeeping (insert buffers handed over, rack
    /// chains and registered instruments made, takes in progress) is renumbered with it.
    #[allow(clippy::result_large_err)]
    pub fn relane(&mut self, to: &[u32]) -> Result<bool, QueueFull> {
        let Some(r) = relane::Relane::new(to).filter(|r| r.len() <= self.tracks) else {
            return Ok(false);
        };
        if r.is_identity() {
            return Ok(true);
        }
        self.send(Command::Relane(Box::new(r.clone())))?;
        r.apply(&mut self.fx_memory[..self.tracks]);
        r.apply(&mut self.delay_room[..self.tracks]);
        r.apply(&mut self.takes[..]);
        let lane = |l: usize| r.lane(l);
        self.renewals = self
            .renewals
            .drain()
            .map(|((t, s), v)| ((lane(t), s), v))
            .collect();
        self.chain_made = self.chain_made.drain().map(lane).collect();
        self.units_made = self.units_made.drain().map(|(t, i)| (lane(t), i)).collect();
        self.unit_renewals = self
            .unit_renewals
            .drain()
            .map(|((t, i), v)| ((lane(t), i), v))
            .collect();
        Ok(true)
    }

    pub fn device(&self, code: u16, on: bool, floats: &[f32]) -> Option<Box<chain::Instance>> {
        chain::make(code, on, floats, &self.make)
    }

    /// The sender for timed live notes (a native MIDI input on its own thread); handed out
    /// once.
    pub fn live_input(&mut self) -> Option<LiveInput> {
        Some(LiveInput {
            tx: self.live.take()?,
            status: self.status.clone(),
        })
    }

    // A refused command comes back whole (no allocation on either side), so the error is as
    // big as the largest command (the Wavetable's settings).
    #[allow(clippy::result_large_err)]
    pub fn send(&mut self, command: Command) -> Result<(), QueueFull> {
        let command = self.place_returns(command);
        // A registered instrument a lane plays or is given settings for: made here the first
        // time, and sent ahead.
        if let Some((track, index)) = self.unit_needed(&command) {
            if self.commands.slots() < 2 {
                return Err(QueueFull(command));
            }
            if let Some(info) = instrument::instruments().nth(index as usize) {
                let unit = (info.make)(&instrument::InstrumentCtx::standard(self.voices));
                let _ = self
                    .commands
                    .push(Command::SetUnitInstrument { track, index, unit });
                self.units_made.insert((track, index));
                self.unit_renewals.retain(|&(lane, _), _| lane != track);
            }
        }
        // A registered instrument's settings that need new buffers (a Patch Instrument's
        // patch): made here, and sent ahead of the settings.
        if let Command::SetSynth3 {
            track,
            kind,
            floats,
        } = &command
        {
            let (track, kind) = (*track, *kind);
            let made = instrument::instrument_index(kind)
                .is_some_and(|i| self.units_made.contains(&(track, i)));
            let renew = chain::instrument_memory_key(kind, &floats[..])
                .filter(|k| made && self.unit_renewals.get(&(track, kind)) != Some(k));
            if let Some(key) = renew {
                if self.commands.slots() < 2 {
                    return Err(QueueFull(command));
                }
                if let Some(memory) = chain::instrument_memory(kind, &floats[..]) {
                    let _ = self.commands.push(Command::SetInstrumentMemory {
                        track,
                        code: kind,
                        memory,
                    });
                }
                self.unit_renewals.insert((track, kind), key);
            }
        }
        let command = match command {
            // A rack chain's instrument: made here the first time it is set, and handed back
            // (in place of switching it off) when it goes.
            Command::SetInstrument { track, synth } if racks::chain_of(track).is_some() => {
                match synth {
                    None => {
                        self.chain_made.remove(&track);
                        self.units_made.retain(|&(lane, _)| lane != track);
                        self.unit_renewals.retain(|&(lane, _), _| lane != track);
                        Command::SetChainInstrument { track, inst: None }
                    }
                    Some(s) => {
                        if !self.chain_made.contains(&track) {
                            if self.commands.slots() < 2 {
                                return Err(QueueFull(Command::SetInstrument {
                                    track,
                                    synth: Some(s),
                                }));
                            }
                            let inst = instrument::Builtin::new(
                                self.voices,
                                wavetable::Wavetable::shared(0),
                            );
                            let _ = self.commands.push(Command::SetChainInstrument {
                                track,
                                inst: Some(Box::new(inst)),
                            });
                            self.chain_made.insert(track);
                        }
                        Command::SetInstrument {
                            track,
                            synth: Some(s),
                        }
                    }
                }
            }
            // Track Delay: a later delay than the track's line has room for gets a longer line,
            // made here; an earlier one is no more than delay compensation can hold.
            Command::SetTrackDelay {
                track,
                frames,
                line: None,
            } if track < self.delay_room.len() => {
                let frames = frames.clamp(
                    -(self.max_latency.min(i32::MAX as usize) as i32),
                    trackdelay::MAX_FRAMES as i32,
                );
                let need = trackdelay::split(frames).0;
                let line = (need > self.delay_room[track]).then(|| {
                    let room = trackdelay::room_for(need, trackdelay::MAX_FRAMES);
                    self.delay_room[track] = room;
                    Box::new(trackdelay::Line::new(room))
                });
                Command::SetTrackDelay {
                    track,
                    frames,
                    line,
                }
            }
            // A track's delay rings, made here: none while it is off, the room again when it
            // comes back (a return keeps its own).
            Command::SetTrackActive {
                track,
                active,
                rings: None,
            } if track < self.tracks && self.max_latency > 0 => Command::SetTrackActive {
                track,
                active,
                rings: Some(Box::new(rings::Rings::new(if active {
                    self.max_latency
                } else {
                    0
                }))),
            },
            Command::AddClip { track, clip } => Command::AddClip {
                track,
                clip: clip.clamped(),
            },
            Command::AddWarpedClip { track, clip, warp } => Command::AddWarpedClip {
                track,
                clip: clip.clamped(),
                warp,
            },
            Command::SetTaps(Some(mut taps)) => {
                taps.place(self.tracks + self.returns, |l| self.lane(l));
                Command::SetTaps(Some(taps))
            }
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
            Command::SetSlot {
                track,
                scene,
                mut slot,
            } => {
                if let Some(e) = slot.as_deref_mut() {
                    e.clip.audio = e.clip.audio.take().map(Clip::clamped);
                }
                Command::SetSlot { track, scene, slot }
            }
            Command::SetDevice {
                track,
                slot,
                device,
            } => {
                // A device whose buffers follow its settings: remember what they were made for.
                match device
                    .as_deref()
                    .and_then(|d| chain::memory_key(d.kind, d.values()).map(|k| (d.kind, k)))
                {
                    Some(v) => self.renewals.insert((track, slot), v),
                    None => self.renewals.remove(&(track, slot)),
                };
                Command::SetDevice {
                    track,
                    slot,
                    device,
                }
            }
            Command::SetDeviceParams {
                track,
                slot,
                params,
            } => {
                // New settings that need new buffers (a Hybrid Reverb's impulse response):
                // made here, and sent ahead of the settings.
                let renew = self.renewals.get(&(track, slot)).and_then(|&(kind, was)| {
                    chain::memory_key(kind, &params.floats)
                        .filter(|k| *k != was)
                        .map(|k| (kind, k))
                });
                if let Some((kind, key)) = renew {
                    if self.commands.slots() < 2 {
                        return Err(QueueFull(Command::SetDeviceParams {
                            track,
                            slot,
                            params,
                        }));
                    }
                    if let Some(memory) = chain::memory(kind, &params.floats) {
                        let _ = self.commands.push(Command::SetDeviceMemory {
                            track,
                            slot,
                            memory,
                        });
                    }
                    self.renewals.insert((track, slot), (kind, key));
                }
                Command::SetDeviceParams {
                    track,
                    slot,
                    params,
                }
            }
            Command::SetTrackEffect { track, effect } => {
                // A Reverb or Delay switched on for the first time needs its buffers: they are
                // made here, and go ahead of the settings.
                let need = match effect {
                    effects::Effect::Reverb(r) if r.on => 1,
                    effects::Effect::Delay(d) if d.on => 2,
                    _ => 0,
                };
                if let Some(given) = self.fx_memory.get_mut(track).filter(|g| need & **g == 0) {
                    if need != 0 {
                        let memory = if need == 1 {
                            effects::Memory::reverb()
                        } else {
                            effects::Memory::delay()
                        };
                        if self.commands.slots() < 2 {
                            return Err(QueueFull(Command::SetTrackEffect { track, effect }));
                        }
                        let _ = self
                            .commands
                            .push(Command::SetTrackEffectMemory { track, memory });
                        *given |= need;
                    }
                }
                Command::SetTrackEffect { track, effect }
            }
            other => other,
        };
        self.commands
            .push(command)
            .map_err(|rtrb::PushError::Full(c)| QueueFull(c))
    }

    /// Where a track named in a command is inside the engine: return r (`RETURN_LANE + r`)
    /// after the tracks; a number past the tracks that isn't a return names nothing.
    fn lane(&self, track: usize) -> usize {
        if track == MASTER_TRACK {
            return MASTER_SLOT;
        }
        // A rack chain's lane stays one, of a track the engine has.
        if let Some((t, _)) = racks::chain_of(track) {
            return if t < self.tracks { track } else { usize::MAX };
        }
        match track.checked_sub(RETURN_LANE) {
            Some(r) if r < self.returns => self.tracks + r,
            Some(_) => usize::MAX,
            None if track < self.tracks => track,
            None => usize::MAX,
        }
    }

    fn place_returns(&self, mut command: Command) -> Command {
        use Command as C;
        match &mut command {
            C::SetTrackGain { track, .. }
            | C::SetTrackPan { track, .. }
            | C::SetTrackMute { track, .. }
            | C::SetTrackSendsOnly { track, .. }
            | C::SetTrackSolo { track, .. }
            | C::SetTrackDelay { track, .. }
            | C::SetTrackActive { track, .. }
            | C::AddClip { track, .. }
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
            | C::SetTrackChain { track, .. }
            | C::SetTrackEffect { track, .. }
            | C::SetTrackEffectMemory { track, .. }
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
            | C::Played { track, .. }
            | C::SetInstrumentKind { track, .. }
            | C::SetSampler { track, .. }
            | C::SetWavetable { track, .. }
            | C::SetSamplerZone { track, .. }
            | C::SetSamplerZoneSample { track, .. }
            | C::SetWavetableTable { track, .. }
            | C::SetDrift { track, .. }
            | C::SetFm { track, .. }
            | C::SetSynth3 { track, .. }
            | C::SetSamplerSample { track, .. }
            | C::SetInstrumentSample { track, .. }
            | C::SetDrumPad { track, .. }
            | C::SetDrumPadSample { track, .. }
            | C::Audition { track, .. }
            | C::SetMidiFx { track, .. }
            | C::SetDevice { track, .. }
            | C::SetDeviceParams { track, .. }
            | C::SetDeviceOrder { track, .. }
            | C::SetRackLayout { track, .. }
            | C::SetChainLayout { track, .. }
            | C::SetChainInstrument { track, .. }
            | C::SetUnitInstrument { track, .. }
            | C::SetInstrumentMemory { track, .. }
            | C::SetDeviceMemory { track, .. }
            | C::SetAutomation { track, .. }
            | C::SetSidechainSource { track, .. }
            | C::SetMidiFrom { track, .. }
            | C::SetMidiTo { track, .. }
            | C::SetCrossfade { track, .. }
            | C::SetPluginOut { track, .. }
            | C::SetPluginKey { track, .. }
            | C::SetTrackExtOut { track, .. } => *track = self.lane(*track),
            C::SetAudioFrom { track, from } => {
                *track = self.lane(*track);
                if let Some((lane, _)) = from {
                    *lane = self.lane(*lane);
                }
            }
            _ => {}
        }
        command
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
                let (start, skip) = dsp::compensate(t.start, if t.internal { 0 } else { offset });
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
            if take
                .as_ref()
                .is_some_and(|t| t.end() != chunk.start || t.internal != chunk.internal)
            {
                self.finished.extend(take.take());
            }
            let t = take.get_or_insert_with(|| Take {
                track: chunk.track,
                internal: chunk.internal,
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
    /// Heard only through its sends ([`Command::SetTrackSendsOnly`]).
    sends_only: bool,
    solo: bool,
    /// Off ([`Command::SetTrackActive`]): skipped whole once its fader has ramped out.
    active: bool,
    /// Frames its let-go voices may still ring out (unheard) while it is off ([`rings`]).
    wind: u32,
    /// The left and right gains in use at the end of the last block, ramped towards the target.
    current: [f32; 2],
    clips: Vec<ArrClip>,
    input: Option<TrackInput>,
    /// It records and monitors another track (Audio From) in place of the interface's input.
    routed: bool,
    arm: bool,
    monitor: Monitor,
    /// The interface's pair it plays to instead of the master (0: the master).
    ext_out: u8,
    eq: fx::Eq,
    comp: fx::Compressor,
    saturator: devices::Saturator,
    gate: devices::Gate,
    utility: devices::Utility,
    chain: devices::Chain,
    /// The Reverb, Delay, Auto Filter, Chorus, Phaser and Multiband (boxed: cold, and
    /// the chorus's lines are 16 kB).
    fx: Box<effects::Effects>,
    /// Frames its devices still ring after its sound stopped (their tails keep it running).
    fx_tail: u64,
    /// Which of those devices are on ([`params::DeviceSettings::effects_on`]): the rest are
    /// skipped without touching their (cold) state.
    fx_on: u16,
    sends: [f32; RETURNS],
    /// The send gains in use at the end of the last block.
    send_current: [f32; RETURNS],
    /// Which sends are taken before the fader.
    send_pre: [bool; RETURNS],
    /// One past the highest send ever turned up or automated: the block looks no further.
    /// It only grows, so a send turned down still ramps out.
    send_hi: usize,
    /// The fader's left and right gains as post-fader sends last used them (the same as
    /// `current` unless a soloed return silences the track's own sound).
    fader_current: [f32; 2],
    /// Holds its sends back so they reach the returns with every other track's.
    send_delay: dsp::Delay,
    /// Holds its sidechain keys back to line up with what it hears.
    key_delay: [dsp::Delay; routing::SIDECHAINS],
    /// A return track's input delays (boxed: only returns have them).
    ret_in: Option<Box<ReturnIn>>,
    /// A return: frames since anything was last sent to it; past its effects' tails it rests.
    idle: u64,
    midi: Vec<ArrMidi>,
    instrument: bool,
    /// The built-in instruments, and which one plays the notes.
    inst: instrument::Builtin,
    /// The built-in instruments of its Instrument Rack's or Drum Rack's chains, by chain
    /// ([`racks::CHAINS`]; made on the control side, by [`Command::SetChainInstrument`]).
    chain_insts: Box<[Option<Box<instrument::Builtin>>]>,
    /// Its racks' chains' VST3 instruments ([`Command::SetPlugin`] with [`Slot::Instrument`]
    /// on a chain's lane), each playing in place of its chain's built-in instrument.
    chain_players: Box<[Option<Box<dyn Plugin>>]>,
    /// How many of `chain_players` there are, so a rack without any skips looking through
    /// them every block.
    chain_player_count: u8,
    /// A plug-in playing the notes in place of the synth.
    player: Option<Box<dyn Plugin>>,
    inserts: [Option<Box<dyn Plugin>>; INSERTS],
    /// Per insert: the sidechain its plug-in's sidechain input hears, plus one (0: none;
    /// [`Command::SetPluginKey`]).
    insert_keys: [u8; INSERTS],
    /// Holds its sound back so it lines up with later paths (plug-in delay compensation).
    pdc: dsp::Delay,
    /// Track Delay ([`trackdelay`]): later in its own line, earlier through compensation.
    delay: trackdelay::TrackDelay,
    /// Smooths its clips' audio over a jump of the playhead.
    declick: dsp::Declick,
    /// Its clip in the session view.
    session: session::Session,
    /// Live notes for the player (or the MIDI effects), heard at the start of the next block.
    live: Vec<NoteEvent>,
    /// The MIDI effects before the instrument (boxed: cold, and its pitch maps are 2 kB).
    midifx: Box<midifx::MidiFx>,
    /// Timed live notes ([`LiveNote`]): the engine clock's frame each is heard on.
    timed: Vec<(u64, NoteEvent)>,
    /// The transport jumped (or started): the MIDI clips' controller lanes send where they
    /// stand at the next block that plays them.
    chase: bool,
    /// Automation of the fader, pan and sends, by `Param::slot`.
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
    /// A playing session clip's envelopes moved its devices last block.
    slot_devices: bool,
    /// Boxed: rarely touched, and kept out of the track's hot fields.
    plugin_autos: Box<[PluginAuto; PLUGIN_AUTOS]>,
    /// How many of those are in use, so a track without any skips them.
    plugin_auto_count: u32,
    /// Its free device chain (boxed: cold until used), run in place of the fixed devices once
    /// it has an order.
    units: Box<chain::FreeChain>,
}

/// An arrangement audio clip as its track holds it: warped ones with their warp.
struct ArrClip {
    clip: Clip,
    warp: Option<Box<stretch::ClipWarp>>,
    /// A render swapping in or out on a bar line (see [`stretch::ClipWarp::swapping`]).
    swap: Swap,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Swap {
    None,
    /// Comes in from this frame (crossfading), silent before it.
    In(u64),
    /// Goes out from this frame (crossfading), then is let go of.
    Out(u64),
}

impl ArrClip {
    fn new(clip: Clip, warp: Option<Box<stretch::ClipWarp>>) -> Self {
        Self {
            clip,
            warp,
            swap: Swap::None,
        }
    }

    /// Adds what it plays in the block starting at timeline frame `from`.
    fn mix(
        &mut self,
        tl: &clock::Timeline,
        from: u64,
        left: &mut [f32],
        right: &mut [f32],
    ) -> bool {
        let (at, out) = match self.swap {
            Swap::None => return self.mix_plain(tl, from, left, right),
            Swap::In(at) => (at, false),
            Swap::Out(at) => (at, true),
        };
        let n = left.len().min(right.len());
        if (!out && from + n as u64 <= at) || (out && from >= at + dsp::SWAP) {
            return false;
        }
        // Through a buffer on the stack, a gain a frame across the crossfade.
        const K: usize = 256;
        let mut buf = [[0.0f32; K]; 2];
        let mut any = false;
        let mut o = 0;
        while o < n {
            let k = (n - o).min(K);
            let [bl, br] = &mut buf;
            let (bl, br) = (&mut bl[..k], &mut br[..k]);
            bl.fill(0.0);
            br.fill(0.0);
            let f = from + o as u64;
            if self.mix_plain(tl, f, bl, br) {
                any = true;
                for i in 0..k {
                    let g = dsp::swap_gain(f + i as u64, at, out);
                    left[o + i] += bl[i] * g;
                    right[o + i] += br[i] * g;
                }
            }
            o += k;
        }
        any
    }

    fn mix_plain(
        &mut self,
        tl: &clock::Timeline,
        from: u64,
        left: &mut [f32],
        right: &mut [f32],
    ) -> bool {
        match &mut self.warp {
            Some(w) if w.is_live() => w.mix(&self.clip, tl, from, left, right),
            _ => dsp::mix_clip(&self.clip, from, left, right),
        }
    }
}

/// An arrangement MIDI clip as its track holds it: with the tempo its frames were worked out
/// under, when that is not the tempo playing now (it changed, and the page has not sent the
/// clip again), so it plays by its beats.
struct ArrMidi {
    clip: MidiClip,
    base: Option<clock::Base>,
}

/// What a return track has that other tracks don't: the delays that line up what reaches it
/// from tracks and from earlier returns. (Its reverb and delay are the tracks' devices.)
struct ReturnIn {
    /// Holds the tracks' sends back to meet earlier returns' sends.
    input: dsp::Delay,
    /// Holds its own send to each later return back.
    pair: [dsp::Delay; RETURNS],
}

impl ReturnIn {
    fn new(max_latency: usize) -> Self {
        Self {
            input: dsp::Delay::new(max_latency),
            pair: std::array::from_fn(|_| dsp::Delay::new(max_latency)),
        }
    }
}

impl Track {
    /// Plays its Instrument or Drum Rack (in free-chain slot `slot`) over the block's events,
    /// adding its sound; whether it made any, and the pads hit. Its chains' effects hear no
    /// sidechains.
    #[allow(clippy::too_many_arguments)]
    fn play_rack(
        &mut self,
        slot: usize,
        transport: &Transport,
        beat: f64,
        events: &[NoteEvent],
        cut: Option<usize>,
        sl: &mut [f32],
        sr: &mut [f32],
        cpu: Option<&[AtomicU64]>,
        io: external::Io,
    ) -> (bool, u32) {
        let ctx = chain::Ctx {
            clock: effects::Clock {
                playing: transport.playing,
                quarters: transport.quarters(),
                frames_per_beat: beat,
            },
            keys: [None; routing::SIDECHAINS],
            lookahead: self.fx.limiter.lookahead,
            cpu,
            io,
            sample_rate: crate::SAMPLE_RATE as f32,
        };
        let mut play = racks::Play {
            inserts: &mut self.inserts,
            transport,
            ctx: &ctx,
            cut,
            hits: 0,
            players: &mut self.chain_players,
        };
        let made = self
            .units
            .play_rack(slot, &mut self.chain_insts, events, &mut play, sl, sr);
        (made, play.hits)
    }

    /// Runs its devices, in the chain's order, over its sound; `keys` are what its sidechains
    /// hear this block (the fixed chain's compressor hears the first, its gate the second).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn run_chain(
        &mut self,
        transport: &Transport,
        beat: f64,
        sl: &mut [f32],
        sr: &mut [f32],
        keys: [Option<(&[f32], &[f32])>; routing::SIDECHAINS],
        cpu: Option<&[AtomicU64]>,
        io: external::Io,
    ) {
        // Keyed plug-ins hear their sidechain (W1): before either chain runs them.
        if self.insert_keys != [0; INSERTS] {
            for (p, &k) in self.inserts.iter_mut().zip(&self.insert_keys) {
                if let (Some(p), Some(d)) = (p.as_mut(), (k as usize).checked_sub(1)) {
                    p.set_key(keys.get(d).copied().flatten());
                }
            }
        }
        if self.units.on {
            let ctx = chain::Ctx {
                clock: effects::Clock {
                    playing: transport.playing,
                    quarters: transport.quarters(),
                    frames_per_beat: beat,
                },
                keys,
                lookahead: self.fx.limiter.lookahead,
                cpu,
                io,
                sample_rate: crate::SAMPLE_RATE as f32,
            };
            self.units
                .process(&mut self.inserts, transport, sl, sr, &ctx);
            // The meter shows the deepest reduction of its compressors (and the like).
            self.comp.reduction = self.units.reduction(false);
            return;
        }
        for d in self.chain.devices() {
            match d {
                devices::Device::Plugins => {
                    const ALL: [usize; INSERTS] = {
                        let mut a = [0; INSERTS];
                        let mut i = 0;
                        while i < INSERTS {
                            a[i] = i;
                            i += 1;
                        }
                        a
                    };
                    run_inserts(&mut self.inserts, &ALL, transport, sl, sr, cpu);
                }
                devices::Device::Eq => self.eq.process(sl, sr),
                devices::Device::Comp => self.comp.process_keyed(sl, sr, keys[0]),
                devices::Device::Saturator => self.saturator.process(sl, sr),
                devices::Device::Gate => self.gate.process(sl, sr, keys[1]),
                devices::Device::Utility => self.utility.process(sl, sr),
                d => {
                    let bit = (*d as u8).wrapping_sub(devices::Device::Reverb as u8);
                    if self.fx_on & (1 << bit.min(15)) == 0 {
                        continue;
                    }
                    let clock = effects::Clock {
                        playing: transport.playing,
                        quarters: transport.quarters(),
                        frames_per_beat: beat,
                    };
                    self.fx.run(*d, sl, sr, &clock);
                }
            }
        }
        if !self.chain.has(devices::Device::Comp) {
            self.comp.reduction = 0.0;
        }
    }

    /// A return: whether its devices still ring, `n` frames into a block (`idle` counts the
    /// frames since anything was sent to it).
    fn fx_ringing(&self, beat: f64, n: usize) -> bool {
        if self.units.on {
            return self.units.any_on()
                && self.idle <= self.units.tail(beat).saturating_add(n as u64);
        }
        self.fx_on != 0 && self.idle <= self.fx.tail(&self.chain, beat).saturating_add(n as u64)
    }

    /// The frames its own plug-ins add: its instrument's and, while the chain runs them,
    /// its inserts'.
    fn latency(&self) -> u32 {
        let instrument = match (&self.player, self.instrument) {
            (Some(p), true) => p.latency(),
            (None, true) if self.rack().is_none() => self.inst.latency() as u32,
            _ => 0,
        };
        if self.units.on {
            let order = *self.units.order();
            let inserts: u32 = order
                .entries()
                .iter()
                .filter(|&&e| e >= chain::INSERT_BASE)
                .filter_map(|&e| self.inserts.get((e - chain::INSERT_BASE) as usize))
                .flatten()
                .map(|p| p.latency())
                .sum();
            return instrument
                .saturating_add(inserts)
                .saturating_add(self.units.latency() as u32);
        }
        let inserts = if self.chain.has(devices::Device::Plugins) {
            self.inserts.iter().flatten().map(|p| p.latency()).sum()
        } else {
            0
        };
        // The built-in devices that look ahead or oversample.
        let mut own = 0;
        if self.chain.has(devices::Device::Limiter) {
            own += self.fx.limiter.latency();
        }
        if self.chain.has(devices::Device::Saturator) {
            own += self.saturator.latency();
        }
        instrument
            .saturating_add(inserts)
            .saturating_add(own as u32)
    }

    /// Device automation: the set values with the automated ones in their place (a device is
    /// given its settings only when they changed), read at the block's end (`from + n`; the
    /// devices glide there across the block). Then each automated plug-in parameter that
    /// moves: its value at the block's first frame (when that differs from what the plug-in
    /// last got) and at its last frame, at their offsets, so the plug-in can ramp between them.
    #[inline(never)]
    #[cold]
    /// `slot` and `slot_units`: a playing session clip's envelope values (on the fixed devices
    /// and on the free chain's), over the track's automation.
    fn automate_devices(
        &mut self,
        from: u64,
        n: usize,
        slot: &[(params::DeviceParam, f32)],
        slot_units: &[(u16, u16, f32)],
    ) {
        let end = from + n as u64;
        if self.units.moving() {
            self.units.drive_over(end, &mut self.inserts, slot_units);
        }
        if self.device_autos > 0 || self.devices_dirty {
            let mut d = *self.base;
            for (p, e) in params::DeviceParam::ALL.iter().zip(self.device_auto.iter()) {
                if let Some(v) = e.as_ref().and_then(|e| e.at(end)) {
                    p.apply(&mut d, v);
                }
            }
            for (p, v) in slot {
                p.apply(&mut d, *v);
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
        if d.auto_filter != self.applied.auto_filter {
            self.fx.auto_filter.set(&d.auto_filter);
        }
        if d.chorus != self.applied.chorus {
            self.fx.chorus.set(&d.chorus);
        }
        if d.phaser != self.applied.phaser {
            self.fx.phaser.set(&d.phaser);
        }
        if d.reverb != self.applied.reverb {
            self.fx.reverb.set(&d.reverb);
        }
        if d.delay != self.applied.delay {
            self.fx.delay.set(&d.delay);
        }
        if d.multiband != self.applied.multiband {
            self.fx.multiband.set(&d.multiband);
        }
        if d.midi != self.applied.midi {
            self.midifx.set(&d.midi);
        }
        if d.glue != self.applied.glue {
            self.fx.glue.set(&d.glue);
        }
        if d.limiter != self.applied.limiter {
            self.fx.limiter.set(&d.limiter);
        }
        if d.eq8 != self.applied.eq8 {
            self.fx.eq8.set(&d.eq8);
        }
        if d.redux != self.applied.redux {
            self.fx.redux.set(&d.redux);
        }
        self.fx_on = d.effects_on();
        *self.applied = *d;
    }

    /// Whether its MIDI effects (fixed or free) have anything to do this block.
    fn midi_active(&self) -> bool {
        if self.units.on {
            self.units.midi_active()
        } else {
            self.midifx.active()
        }
    }

    /// Whether its built-in instrument still sounds.
    fn builtin_active(&self) -> bool {
        self.inst.active()
    }

    /// A note on (velocity above 0) or off for its built-in instrument.
    fn builtin_note(&mut self, on: bool, pitch: u8, velocity: f32) {
        self.inst.note(on, pitch, velocity);
    }

    /// One event for its built-in instrument.
    fn builtin_event(&mut self, e: &NoteEvent) {
        self.inst.event(e);
    }

    /// Pitch bend, mod wheel and pedal back to rest, on every built-in instrument (its racks'
    /// chains' too).
    fn builtin_reset_controls(&mut self) {
        self.inst.reset_controls();
        for b in self.chain_insts.iter_mut().flatten() {
            b.reset_controls();
        }
    }

    /// Lets every held note go, on its instrument and its racks' chains.
    fn builtin_release_all(&mut self) {
        self.inst.release_all();
        for b in self.chain_insts.iter_mut().flatten() {
            b.release_all();
        }
        for p in self.chain_players.iter_mut().flatten() {
            p.release_all();
        }
    }

    /// Lays the parameters its free chain's instrument holders changed over its instruments
    /// (its own, its rack's chains'; crate::instparams). Cheap when none changed.
    fn apply_inst_params(&mut self) {
        let (inst, chains) = (&mut self.inst, &mut self.chain_insts);
        self.units.take_params(|chain, code, eff, base| {
            let v = instparams::moved(eff, base);
            match chain {
                None => inst.set_params(code, &v),
                Some(c) => {
                    if let Some(b) = chains.get_mut(c).and_then(|b| b.as_deref_mut()) {
                        b.set_params(code, &v);
                    }
                }
            }
        });
    }

    /// The instrument a parameter holder in `slot` of its free chain stood for lets go of its
    /// parameters (the holder went).
    fn drop_inst_params(&mut self, slot: usize) {
        let Some(k) = slot.checked_sub(self.units.slots()) else {
            return;
        };
        let b = match k.checked_sub(1) {
            None => Some(&mut self.inst),
            Some(c) => self.chain_insts.get_mut(c).and_then(|b| b.as_deref_mut()),
        };
        if let Some(b) = b {
            b.clear_params();
        }
    }

    /// Adds its built-in instrument's sound for one stretch of the block.
    fn builtin_process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        self.inst.process(left, right)
    }

    /// The Instrument Rack or Drum Rack that plays its notes in place of the built-in
    /// instrument and a plug-in, if its free chain has one.
    fn rack(&self) -> Option<usize> {
        if self.units.on {
            self.units.instrument_rack()
        } else {
            None
        }
    }

    /// Whether its notes go through the block's events (MIDI effects, a plug-in or a rack
    /// hear them there) rather than straight to the built-in instrument.
    fn queued(&self) -> bool {
        self.player.is_some() || self.midi_active() || self.rack().is_some()
    }

    /// A block it isn't heard in (muted, or soloed away): live notes played meanwhile are
    /// dropped, not kept to start all at once when it is heard again, and the arrangement's
    /// notes end if the session takes it over. Note-offs still reach the instrument, so
    /// nothing hangs: a built-in one takes them now; a player's wait for it, one per key at
    /// most, so however long the track stays silent they can't fill its queue.
    fn skip_notes(&mut self, rolling: bool, from: u64, n: usize, clock: u64) {
        // Per pitch, the channels (MPE, bit `channel`) with a note-off waiting.
        let mut waiting = [0u32; 128];
        let bit = |e: &NoteEvent| 1u32 << (e.channel & 31);
        self.live.retain(|e| {
            // A player's controllers are dropped; its note-offs wait.
            let w = &mut waiting[e.pitch as usize & 127];
            let keep = e.is_note() && !e.on && *w & bit(e) == 0;
            if keep {
                *w |= bit(e);
            }
            keep
        });
        let mut i = 0;
        while i < self.timed.len() {
            let (at, e) = self.timed[i];
            let p = e.pitch as usize & 127;
            let keep = if live_offset(at, clock, n).is_none() {
                true // for a later block
            } else if !e.is_note() {
                // A built-in instrument takes its controllers now (a pedal let go lets go).
                if self.player.is_none() && self.rack().is_none() {
                    self.builtin_event(&e);
                }
                false
            } else if e.on {
                false
            } else if self.player.is_none() && self.rack().is_none() {
                self.builtin_event(&e);
                false
            } else if waiting[p] & bit(&e) != 0 {
                false
            } else {
                waiting[p] |= bit(&e);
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

    /// Swaps its delay-compensation rings for `r`'s (they start from silence; the next
    /// block sets their delays again).
    fn swap_rings(&mut self, r: &mut rings::Rings) {
        std::mem::swap(&mut self.pdc, &mut r.pdc);
        std::mem::swap(&mut self.send_delay, &mut r.send);
        for (a, b) in self.key_delay.iter_mut().zip(r.keys.iter_mut()) {
            std::mem::swap(a, b);
        }
    }

    /// While it (or its instrument) is off: its let-go built-in voices ring out into `l`, `r`
    /// (unheard), at most
    /// [`rings::WIND_OUT`] frames, so nothing still sounds when it comes back on.
    fn wind_out(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.wind == 0 {
            return;
        }
        let sounding = self.inst.active() || self.chain_insts.iter().flatten().any(|b| b.active());
        if sounding {
            l.fill(0.0);
            r.fill(0.0);
            self.inst.process(l, r);
            for b in self.chain_insts.iter_mut().flatten() {
                b.process(l, r);
            }
        }
        self.wind = rings::wind_left(self.wind, l.len(), sounding);
    }

    /// Its compensation delays drop what they hold.
    fn forget_delays(&mut self) {
        self.pdc.forget();
        self.delay.forget();
        self.send_delay.forget();
        for d in &mut self.key_delay {
            d.forget();
        }
        if let Some(r) = &mut self.ret_in {
            r.input.forget();
            for d in &mut r.pair {
                d.forget();
            }
        }
    }

    fn monitoring(&self) -> bool {
        // An instrument track hears live notes when armed (or set to In); an audio track
        // needs an input too. One switched off hears nothing.
        self.active
            && (self.instrument || self.input.is_some() || self.routed)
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
    /// It plays on an audio interface ([`Engine::set_interface`]): devices reach the
    /// interface's channels ([`external`]).
    io_on: bool,
    commands: rtrb::Consumer<Command>,
    returned: rtrb::Producer<Garbage>,
    status: Arc<Status>,
    tracks: Vec<Track>,
    /// Boxed: the tracks rendered ahead read it between callbacks ([`ahead`]).
    routing: Box<routing::Routing>,
    /// Anticipative processing: tracks rendered a block ahead on the workers.
    ahead: Box<ahead::Ahead>,
    /// Each thread's working room (the audio thread's first, then each worker's).
    scratch: Vec<Scratch>,
    /// Each track's sound and send source as it leaves the track: one shared by every track
    /// on one thread, one per track (and return) with workers.
    lanes: Vec<LaneBuf>,
    /// What each track left for its sum this block.
    pending: Vec<Pending>,
    /// A track's sound after its fader, for its post-fader sends.
    post_buf: [Vec<f32>; 2],
    /// The worker threads (none in the browser, or with `Config::workers` 0).
    pool: Option<pool::Pool>,
    /// Whether the last block rolled: when it stops, held notes are let go.
    was_rolling: bool,
    /// A track's own latency or the routing changed: compensate again after the commands.
    pdc_dirty: bool,
    master_gain: f32,
    /// The master fader's automation (its devices' is their free chain's).
    master_gain_auto: Option<Arc<Envelope>>,
    /// How far [`Engine::master_offline`] has gone.
    offline_at: u64,
    master_current: f32,
    master_eq: fx::Eq,
    master_comp: fx::Compressor,
    limiter: master::Limiter,
    loudness: Box<master::Loudness>,
    /// The master's free chain, run in place of its EQ, compressor and limiter once it has an
    /// order.
    master_units: Box<chain::FreeChain>,
    position: u64,
    playing: bool,
    recording: bool,
    /// The last [`Command::Ack`] applied (the status shows it as the callback ends).
    acked: u64,
    loop_range: Option<(u64, u64)>,
    tempo: dsp::Grid,
    tempo_map: Option<Arc<TempoMap>>,
    metronome: bool,
    /// Frames since the click now sounding began, and whether it's a bar's first beat.
    click: Option<(u32, bool)>,
    count_in: u64,
    /// Frames of phase nudge still to apply ([`Command::NudgePhase`]).
    nudge: i64,
    /// Frames played since the last small nudge step (steps come [`dsp::NUDGE_EVERY`] apart).
    nudge_since: usize,
    /// Count-in frames still to play before the transport rolls.
    counting: u64,
    rec_chunks: rtrb::Producer<RecordChunk>,
    rec_data: rtrb::Producer<f32>,
    /// Timed live notes from a [`LiveInput`].
    live_in: rtrb::Consumer<LiveNote>,
    /// Frames made since the engine started (see [`Engine::clock`]).
    clock: u64,
    /// The follow actions' dice.
    rng: clock::Rng,
    /// A tempo change waiting for its frame ([`Command::Retime`] with `at`): the frame, the
    /// grid, the map, and whether the music keeps its place.
    retime_at: Option<(u64, dsp::Grid, Option<Arc<TempoMap>>, bool)>,
    /// Renders crossfading with the ones they replace ([`Swap`]): how many are under way.
    swapping: usize,
    /// Stems being tapped (an export), if any.
    taps: Option<Box<Taps>>,
    /// The punch-in and punch-out locators ([`Command::SetPunch`]).
    punch: (Option<u64>, Option<u64>),
    /// The cue bus: a preview playing to the output.
    cue: cue::Cue,
    /// What plays to the interface's other pairs this block ([`EXT_PAIRS`]), which of them
    /// anything played to (the rest are silence), and the cue's and click's pair.
    ext: Box<[[Vec<f32>; 2]]>,
    ext_used: u16,
    cue_out: u8,
}

/// Makes the two halves of an engine.
pub fn new(config: Config) -> (Engine, Controller) {
    let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(config.queue);
    // Room for every clip the engine can hold, plus a queue's worth in flight.
    let (ret_tx, ret_rx) =
        rtrb::RingBuffer::new(2 * config.tracks * config.clips_per_track + config.queue);
    let config = Config {
        voices: 16,
        returns: config.returns.min(RETURNS),
        ..config
    };
    let all = config.tracks + config.returns;
    // Every track's Wavetable synth starts on the same built-in table.
    let basic_table = wavetable::Wavetable::shared(0);
    let status = Arc::new(Status::new(config.tracks, config.returns));
    let (chunk_tx, chunk_rx) =
        rtrb::RingBuffer::new(config.record_buffer / config.max_block.max(1) + config.tracks * 4);
    let (data_tx, data_rx) = rtrb::RingBuffer::new(config.record_buffer * 2);
    let (live_tx, live_rx) = rtrb::RingBuffer::new(LIVE_QUEUE);
    // A return's reverb and delay start on and all wet.
    let settings = |i: usize| {
        let mut d = params::DeviceSettings::default();
        if i >= config.tracks {
            d.reverb = effects::ReverbFxSettings::send();
            d.delay = effects::DelayFxSettings::send();
        }
        d
    };
    let tracks = (0..all)
        .map(|i| Track {
            gain: 1.0,
            pan: 0.0,
            mute: false,
            sends_only: false,
            solo: false,
            active: true,
            wind: 0,
            current: [0.0, 0.0],
            clips: Vec::with_capacity(config.clips_per_track),
            input: None,
            routed: false,
            arm: false,
            monitor: Monitor::Auto,
            ext_out: 0,
            eq: fx::Eq::default(),
            comp: fx::Compressor::default(),
            saturator: devices::Saturator::default(),
            gate: devices::Gate::default(),
            utility: devices::Utility::default(),
            chain: match i.checked_sub(config.tracks) {
                // Returns A, B, C...: reverb, delay, reverb..., as the two fixed returns were.
                Some(r) => devices::Chain::new(&[
                    devices::Device::Plugins,
                    if r % 2 == 0 {
                        devices::Device::Reverb
                    } else {
                        devices::Device::Delay
                    },
                ])
                .expect("a valid chain"),
                None => devices::Chain::default(),
            },
            fx: Box::new({
                let mut fx = match i.checked_sub(config.tracks) {
                    // A return's reverb and delay are all wet, and have their buffers from the
                    // start.
                    Some(_) => effects::Effects::send(),
                    None => effects::Effects::default(),
                };
                // The Limiter looks ahead only where its latency can be compensated.
                fx.limiter.lookahead = config.max_latency >= master::LOOKAHEAD;
                fx
            }),
            fx_tail: 0,
            fx_on: settings(i).effects_on(),
            sends: [0.0; RETURNS],
            send_current: [0.0; RETURNS],
            send_hi: 0,
            send_pre: [false; RETURNS],
            fader_current: [0.0; 2],
            send_delay: dsp::Delay::new(config.max_latency),
            key_delay: std::array::from_fn(|_| dsp::Delay::new(config.max_latency)),
            ret_in: (i >= config.tracks).then(|| Box::new(ReturnIn::new(config.max_latency))),
            idle: u64::MAX / 2,
            midi: Vec::with_capacity(config.clips_per_track),
            instrument: false,
            inst: instrument::Builtin::new(config.voices, basic_table.clone()),
            chain_insts: (0..racks::CHAINS).map(|_| None).collect(),
            chain_players: (0..racks::CHAINS).map(|_| None).collect(),
            chain_player_count: 0,
            player: None,
            inserts: Default::default(),
            insert_keys: [0; INSERTS],
            live: Vec::with_capacity(LIVE),
            midifx: Box::default(),
            timed: Vec::with_capacity(LIVE),
            chase: false,
            auto: Default::default(),
            device_auto: Box::new(std::array::from_fn(|_| None)),
            base: Box::new(settings(i)),
            applied: Box::new(settings(i)),
            device_autos: 0,
            devices_dirty: false,
            slot_devices: false,
            plugin_autos: Default::default(),
            plugin_auto_count: 0,
            units: Box::new(chain::FreeChain::new(chain::SLOTS)),
            pdc: dsp::Delay::new(config.max_latency),
            delay: Default::default(),
            declick: Default::default(),
            session: Default::default(),
        })
        .collect();
    let buf = || [vec![0.0; config.max_block], vec![0.0; config.max_block]];
    // The workers start now, on the control side; the audio thread only hands them tracks.
    let pool = pool::Pool::new(config.workers);
    let workers = pool.as_ref().map_or(0, pool::Pool::workers);
    let engine = Engine {
        config,
        commands: cmd_rx,
        returned: ret_tx,
        status: status.clone(),
        tracks,
        routing: Box::new(routing::Routing::new(
            config.tracks,
            config.returns,
            config.max_block,
        )),
        // Rings for the tracks rendered ahead, with workers to render them.
        ahead: Box::new(ahead::Ahead::new(
            all,
            config.tracks,
            if pool.is_some() {
                ahead::ring_frames(config.max_block)
            } else {
                0
            },
        )),
        scratch: (0..=workers)
            .map(|_| Scratch::new(config.max_block))
            .collect(),
        lanes: (0..if pool.is_some() { all } else { 1 })
            .map(|_| LaneBuf::new(config.max_block))
            .collect(),
        pending: vec![Pending::RESTED; all],
        post_buf: buf(),
        pool,
        was_rolling: false,
        pdc_dirty: false,
        master_gain: 1.0,
        master_gain_auto: None,
        offline_at: 0,
        master_current: 0.0,
        master_eq: fx::Eq::default(),
        master_comp: fx::Compressor::default(),
        limiter: master::Limiter::default(),
        loudness: Box::default(),
        master_units: Box::new(chain::FreeChain::new(chain::SLOTS)),
        position: 0,
        playing: false,
        recording: false,
        acked: 0,
        loop_range: None,
        tempo: dsp::Grid::default(),
        tempo_map: None,
        metronome: false,
        click: None,
        count_in: 0,
        nudge: 0,
        nudge_since: dsp::NUDGE_EVERY,
        counting: 0,
        rec_chunks: chunk_tx,
        rec_data: data_tx,
        live_in: live_rx,
        clock: 0,
        io_on: false,
        rng: clock::Rng::default(),
        retime_at: None,
        swapping: 0,
        taps: None,
        punch: (None, None),
        cue: cue::Cue::default(),
        ext: (0..EXT_PAIRS)
            .map(|_| [vec![0.0; config.max_block], vec![0.0; config.max_block]])
            .collect(),
        ext_used: 0,
        cue_out: 0,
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
            // A return's reverb and delay have theirs from the start.
            fx_memory: (0..all)
                .map(|i| if i < config.tracks { 0 } else { 3 })
                .collect(),
            renewals: std::collections::HashMap::new(),
            chain_made: std::collections::HashSet::new(),
            units_made: std::collections::HashSet::new(),
            unit_renewals: std::collections::HashMap::new(),
            voices: config.voices,
            max_latency: config.max_latency,
            delay_room: vec![0; all],
            finished: Vec::new(),
            record_offset: 0,
            live: Some(live_tx),
            tracks: config.tracks,
            returns: config.returns,
            make: chain::MakeCtx {
                max_block: config.max_block,
                lookahead: config.max_latency >= master::LOOKAHEAD,
                sample_rate: crate::SAMPLE_RATE as f32,
            },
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

    /// Puts the running clock ([`Engine::clock`]) at `frame`, between blocks: a render
    /// played in step with the live engine's callbacks (`ripple_native::export::
    /// render_realtime`) so its devices meet the audio interface on the callbacks' frames
    /// ([`external::Io::frame`]). Not with anticipative processing on. Real-time safe.
    pub fn set_clock(&mut self, frame: u64) {
        debug_assert!(
            !self.ahead.on,
            "the tracks ahead are stamped with the clock"
        );
        self.clock = frame;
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
    /// `end`: the timeline frame the block ends on (the master's automation is read there).
    fn master_chain(&mut self, left: &mut [f32], right: &mut [f32], lookahead: bool, end: u64) {
        let row = self.status.cpu_row(MASTER_TRACK).is_some();
        let started = if row { cpu::now() } else { 0 };
        self.master_lane(left, right, lookahead, end);
        if let Some(total) = self
            .status
            .cpu_row(MASTER_TRACK)
            .and_then(|r| r.get(cpu::LANE))
        {
            cpu::add(total, cpu::now().wrapping_sub(started));
        }
    }

    /// [`Engine::master_chain`]'s work.
    fn master_lane(&mut self, left: &mut [f32], right: &mut [f32], lookahead: bool, end: u64) {
        if self.master_units.on {
            self.master_free(left, right, lookahead, end);
            return;
        }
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
        let mg = self.master_gain_at(end);
        let (peaks, power) = dsp::ramp_in_place_power(left, right, self.master_current, mg);
        self.master_current = mg;
        raise_peak(&self.status.master_peak[0], peaks[0]);
        raise_peak(&self.status.master_peak[1], peaks[1]);
        add_power(&self.status.master_power[0], power[0]);
        add_power(&self.status.master_power[1], power[1]);
        self.status
            .power_frames
            .fetch_add(left.len() as u64, Ordering::Relaxed);
    }

    /// The master fader at timeline frame `frame`: its automation's value there, if any.
    fn master_gain_at(&self, frame: u64) -> f32 {
        self.master_gain_auto
            .as_ref()
            .and_then(|e| e.at(frame))
            .map_or(self.master_gain, |g| g.max(0.0))
    }

    /// The stems being tapped ([`Command::SetTaps`]): each holds the last call to
    /// [`Engine::process`].
    pub fn taps(&self) -> Option<&Taps> {
        self.taps.as_deref()
    }

    /// Where the song is at timeline frame `from`, for the devices and plug-ins.
    fn transport_at(&self, rolling: bool, from: u64) -> Transport {
        match self.tempo_map.as_deref() {
            None => Transport::steady(
                rolling,
                from,
                60.0 * SAMPLE_RATE as f64 / self.tempo.beat,
                self.tempo.beats,
                self.tempo.offset as u64,
            )
            .with_unit(self.tempo.unit),
            Some(map) => {
                let beat = map.beat_at(from as f64);
                let (_, bar_from, _) = map.bar_at(beat);
                let m = map.meter_of(beat);
                Transport {
                    playing: rolling,
                    position: from,
                    bpm: map.bpm_at(from as f64),
                    beats: m.beats,
                    unit: m.unit,
                    offset: map.frame_at(0.0).max(0.0) as u64,
                    anchor: (from, map.beat_at(from as f64)),
                    bar_from,
                }
            }
        }
    }

    /// The master's free chain, then the fader (out of line: most songs use the fixed one).
    #[inline(never)]
    fn master_free(&mut self, left: &mut [f32], right: &mut [f32], lookahead: bool, end: u64) {
        let transport = self.transport_at(self.rolling(), self.position);
        let beat = 60.0 * SAMPLE_RATE as f64 / transport.bpm.max(1.0);
        let mg = self.master_gain_at(end);
        let units = &mut self.master_units;
        if units.moving() {
            units.drive(end, &mut []);
        }
        let ctx = chain::Ctx {
            clock: effects::Clock {
                playing: transport.playing,
                quarters: transport.quarters(),
                frames_per_beat: beat,
            },
            keys: [None; routing::SIDECHAINS],
            lookahead,
            cpu: self.status.cpu_row(MASTER_TRACK),
            io: external::Io::at(self.clock, self.io_on),
            sample_rate: crate::SAMPLE_RATE as f32,
        };
        units.process(&mut [], &transport, left, right, &ctx);
        raise_peak(
            &self.status.master_reduction[0],
            0.0 - units.reduction(false),
        );
        raise_peak(
            &self.status.master_reduction[1],
            0.0 - units.reduction(true),
        );
        let (peaks, power) = dsp::ramp_in_place_power(left, right, self.master_current, mg);
        self.master_current = mg;
        raise_peak(&self.status.master_peak[0], peaks[0]);
        raise_peak(&self.status.master_peak[1], peaks[1]);
        add_power(&self.status.master_power[0], power[0]);
        add_power(&self.status.master_power[1], power[1]);
        self.status
            .power_frames
            .fetch_add(left.len() as u64, Ordering::Relaxed);
    }

    /// Runs a finished pre-master render (the song with the master chain off and its fader
    /// at one) through the master chain and fader, in place, as playing would. An export that
    /// tries several master settings renders the song once and only this again. Applies
    /// queued commands first. Offline only: the master's state carries on from wherever it
    /// was, so use a fresh engine for each pass. The master's automation is read as if the
    /// render started at frame 0; calls one after another carry on from where the last ended.
    pub fn master_offline(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.ahead_settle();
        self.apply_commands();
        let (mut left, mut right) = (left, right);
        if self.offline_at == 0 && !left.is_empty() {
            self.master_current = self.master_gain_at(0);
            // A first block of one frame, as a render's: automated devices start where their
            // automation does instead of gliding there over a whole block.
            let (l0, l) = left.split_at_mut(1);
            let (r0, r) = right.split_at_mut(1);
            self.offline_at = 1;
            self.master_chain(l0, r0, true, 1);
            (left, right) = (l, r);
        }
        let b = self.config.max_block.max(1);
        for (l, r) in left.chunks_mut(b).zip(right.chunks_mut(b)) {
            self.offline_at += l.len() as u64;
            self.master_chain(l, r, true, self.offline_at);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_with_input(Input::NONE, left, right);
    }

    /// Turns anticipative processing on or off ([`ahead`]): with workers, the tracks nothing
    /// live reaches are rendered ahead between callbacks (one block deep, unless
    /// [`Engine::set_anticipative_depth`] asks for more). For a live audio device (whose
    /// callbacks keep one length), not for offline renders. The mix is bit for bit the same; a
    /// command to a track is heard as many blocks later as it has rendered ahead.
    pub fn set_anticipative(&mut self, on: bool) {
        self.ahead_settle();
        // Blocks waiting are not heard: the tracks go on from where they rendered.
        self.ahead.drop_all();
        self.ahead.on = on;
    }

    /// How many blocks ahead (1 to [`ahead::MAX_DEPTH`]) the tracks are rendered while
    /// anticipative processing is on; fewer where a track's ring can't hold them (blocks
    /// over [`ahead::RING_FRAMES`] / depth frames), one for a track with an audio input, and
    /// one for every track while any is armed or monitoring. Real-time safe.
    pub fn set_anticipative_depth(&mut self, blocks: usize) {
        self.ahead.depth = blocks.clamp(1, ahead::MAX_DEPTH);
    }

    /// Sizes the tracks' rings for blocks of `block` frames, `depth` deep and its growth
    /// ([`ahead::ring_for`], M25: rather than [`ahead::ring_frames`] of `max_block`, which
    /// the engine starts with), and asks for that depth. On the control side, before the
    /// engine plays (it allocates the rings and frees the old ones); what was rendered ahead
    /// is dropped. Callbacks of another length go ahead as their ring allows, or run live.
    pub fn size_ahead(&mut self, depth: usize, block: usize) {
        self.set_anticipative_depth(depth);
        if self.pool.is_none() || self.ahead.batch.done.is_empty() {
            return;
        }
        self.ahead_settle();
        self.ahead.drop_all();
        let ring = ahead::ring_for(depth, block, self.config.max_block);
        self.ahead.batch.resize(ring);
    }

    /// The bytes the tracks' rings take (each track's four channels).
    pub fn ahead_ring_bytes(&self) -> usize {
        self.ahead.batch.rings.len() * std::mem::size_of::<f32>()
    }

    /// Whether it plays on an audio interface (the desktop app's callback sets it): devices
    /// then reach the interface's own channels ([`external`]). Off in the browser, offline
    /// renders and tests, where the External devices pass their sound through.
    pub fn set_interface(&mut self, on: bool) {
        self.io_on = on;
    }

    /// Whether it plays on an audio interface ([`Engine::set_interface`]).
    pub fn on_interface(&self) -> bool {
        self.io_on
    }

    /// How anticipative processing has gone so far.
    pub fn ahead_stats(&self) -> ahead::AheadStats {
        self.ahead.stats
    }

    /// The most blocks one track has rendered (or is rendering) ahead of the block the next
    /// callback plays, now.
    pub fn ahead_depth_now(&self) -> u64 {
        let head = self.ahead.head;
        self.ahead
            .batch
            .done
            .iter()
            .map(|d| d.load(Ordering::Acquire).saturating_sub(head))
            .max()
            .unwrap_or(0)
    }

    /// Waits for the tracks the workers are rendering ahead (rendering the ones they haven't
    /// reached on this thread).
    fn ahead_settle(&mut self) {
        if let Some(p) = &self.pool {
            p.finish();
        }
        self.ahead.batch.view = None;
        self.ahead.taken = false;
    }

    /// At a callback's start: stops the workers rendering ahead (each finishes the block it
    /// is on; the rest wait for the next gap) and sees which tracks have this block.
    fn ahead_pause(&mut self) {
        // The depth adapts (M25): it grows when the workers fell behind or a plug-in rendered
        // ahead missed blocks.
        if self.ahead.on {
            let behind = self.ahead.behind();
            self.ahead.stats.behind += behind as u64;
            let a = &mut *self.ahead;
            a.adapt.update(self.clock, behind, ahead::late_count());
            a.stats.depth = a.adapt.depth(a.depth) as u64;
        }
        self.ahead.launched = false;
        if let Some(p) = &self.pool {
            p.pause(self.ahead.batch.first);
        }
        self.ahead.batch.view = None;
        self.ahead.take_ready();
    }

    /// After a callback of `n` frames: hands the workers the next blocks of the tracks that
    /// nothing live reaches, as many as are predictable ([`ahead::predict`]) up to the depth,
    /// each track's in order, block by block.
    fn ahead_launch(&mut self, n: usize) {
        let Some(pool) = self.pool.as_ref() else {
            return;
        };
        let a = &mut *self.ahead;
        let cap = ahead::ring_depth(n, a.batch.ring);
        let rolling = self.playing && self.counting == 0;
        if !a.on
            || a.batch.done.is_empty()
            || self.lanes.len() <= 1
            || !rolling
            || self.swapping > 0
            || cap == 0
            // The rings are laid out for one length: with blocks of another waiting, none
            // are added until they are heard.
            || (a.batch.out && a.batch.n != n)
            || self.commands.peek().is_ok_and(ahead::reshapes)
            || pd_on_caller()
        {
            return;
        }
        let nt = self.config.tracks.min(a.batch.done.len());
        // One block while anything listens live (armed or monitoring).
        let live_input = self.tracks[..nt]
            .iter()
            .any(|t| t.active && (t.arm || t.monitoring()));
        let depth = if live_input {
            1
        } else {
            a.adapt.depth(a.depth)
        }
        .min(cap);
        let mut starts = [0u64; ahead::MAX_DEPTH];
        let h = ahead::predict(
            n,
            self.config.max_block,
            self.position,
            self.loop_range,
            self.nudge,
            self.retime_at.as_ref().map(|r| r.0),
            &mut starts[..depth],
        );
        if h == 0 {
            return;
        }
        let (clock, head) = (self.clock, a.head);
        // The tracks that go ahead; one starting afresh starts at this block. A track with an
        // audio input goes one block ahead, so arming it is heard in the next block; so does
        // one whose devices send to the interface (a CV device's levels, a CV Instrument,
        // [`external`]): no more than a block before it is heard, as with one block ahead.
        a.live.clear();
        for (ti, t) in self.tracks.iter().enumerate().take(nt) {
            if !a.untouched(ti, clock) || !ahead_eligible(t, &self.routing, ti) {
                continue;
            }
            // The interface's devices only matter on one: without it the External devices
            // pass their sound through, CV In hears silence and nothing is sent.
            let (live_io, sends_io) = match self.io_on {
                false => (false, false),
                true => {
                    let (live, always) = if t.units.on {
                        t.units.io_use()
                    } else {
                        (false, false)
                    };
                    let inst = t.instrument;
                    (
                        live || (inst && t.inst.live_only()),
                        always || (inst && t.inst.sends_io()),
                    )
                }
            };
            // Devices hearing the interface's inputs run in the callback ([`external`]).
            if live_io {
                continue;
            }
            a.live.push(ti);
            a.shallow[ti] = h > 1 && (t.input.is_some() || sends_io);
            let d = &a.batch.done[ti];
            if d.load(Ordering::Relaxed) < head {
                d.store(head, Ordering::Relaxed);
            }
        }
        // Block by block, so every track's next block comes before any track's one after.
        let mut count = 0;
        for k in 0..h as u64 {
            if k == 1 {
                a.batch.first = count;
            }
            let number = head + k;
            for &ti in &a.live {
                let deep = if a.shallow[ti] { 1 } else { h as u64 };
                if k < deep && a.batch.done[ti].load(Ordering::Relaxed) <= number {
                    a.batch.list[count] = (ti as u32, number);
                    count += 1;
                }
            }
        }
        if h == 1 {
            a.batch.first = count;
        }
        a.batch.count = count;
        if count == 0 {
            return;
        }
        for (k, &from) in starts[..h].iter().enumerate() {
            let transport = self.transport_at(true, from);
            let beat = match self.tempo_map {
                None => self.tempo.beat,
                Some(_) => 60.0 * SAMPLE_RATE as f64 / transport.bpm,
            };
            let number = self.ahead.head + k as u64;
            self.ahead.batch.plans[(number % ahead::MAX_DEPTH as u64) as usize] = ahead::Plan {
                n,
                from,
                transport,
                beat,
                clock: clock + (k * n) as u64,
            };
        }
        let b = &mut *self.ahead.batch;
        b.n = n;
        b.cap = cap;
        b.tempo = self.tempo;
        b.map = self
            .tempo_map
            .as_deref()
            .map_or(std::ptr::null(), |m| m as *const TempoMap);
        b.io_on = self.io_on;
        b.nt = self.config.tracks;
        b.returns = self.config.returns;
        b.status = Arc::as_ptr(&self.status);
        b.jobs = Some(Jobs {
            tracks: self.tracks.as_mut_ptr(),
            lanes: self.lanes.as_mut_ptr(),
            pending: self.pending.as_mut_ptr(),
            scratch: self.scratch.as_mut_ptr(),
            all: self
                .tracks
                .len()
                .min(self.lanes.len())
                .min(self.pending.len()),
            threads: self.scratch.len(),
        });
        // SAFETY: the routing is boxed and nothing touches it until `ahead_pause` (or
        // `ahead_settle`) drops this view, at the start of the next callback (or as the
        // engine goes).
        b.view = Some(RtView::new(unsafe {
            &mut *(&mut *self.routing as *mut routing::Routing)
        }));
        b.arm();
        b.out = true;
        self.ahead.launched = true;
        let ctx = b as *const ahead::AheadBatch as *const ();
        // SAFETY: the batch, the tracks, rings, slots and scratches it points at live in the
        // engine, which pauses the workers (`ahead_pause`) before it touches any of them
        // again, or waits for them before it drops them.
        unsafe { pool.start(count, ctx, ahead::AheadBatch::job) };
    }

    /// Like [`Engine::process`], with the interface's input for the same block: armed tracks
    /// record it and monitoring tracks play it through. Real-time safe.
    pub fn process_with_input(&mut self, input: Input<'_>, left: &mut [f32], right: &mut [f32]) {
        self.process_outputs(input, left, right, &mut []);
    }

    /// Like [`Engine::process_with_input`], also giving out the interface's other stereo pairs
    /// ([`EXT_PAIRS`]): `outs[k - 1]` is pair `k`, as long as `left` (a shorter pair is left
    /// alone), silence where nothing plays to it. Real-time safe.
    pub fn process_outputs(
        &mut self,
        input: Input<'_>,
        left: &mut [f32],
        right: &mut [f32],
        outs: &mut [[&mut [f32]; 2]],
    ) {
        debug_assert_eq!(left.len(), right.len());
        // The CPU meter: the whole call against the time its audio lasts (cpu), the wait for
        // the tracks rendered ahead included.
        let waited = self.ahead.batch.out.then(cpu::now);
        if let Some(p) = self.pool.as_ref().filter(|_| !pd_on_caller()) {
            p.enter();
        }
        // What the workers rendered ahead for this block is finished first (a track they
        // haven't reached is rendered here), before any command changes a track, and before
        // the meters decide whether this block is timed: a worker still rendering ahead then
        // times all of its track or none of it. With tracks several blocks ahead, the workers
        // only finish the block each is on; the rest go on after this callback.
        self.ahead_pause();
        let sampled = self.status.cpu_begin(left.len().min(right.len()));
        let started = match (sampled, waited) {
            (false, _) => 0,
            (true, Some(t)) => t,
            (true, None) => cpu::now(),
        };
        self.apply_commands();
        let n = left.len().min(right.len());
        if let Some(t) = self.taps.as_deref_mut() {
            t.begin(n);
        }
        let mut done = 0;
        while done < n {
            // A scene's tempo on its frame.
            if self.playing && self.counting == 0 {
                if let Some(at) = self.retime_at.as_ref().map(|r| r.0) {
                    if self.position >= at {
                        if let Some((at, grid, map, keep)) = self.retime_at.take() {
                            self.retime_landing(grid, map, keep, Some(at));
                            self.status.retimed.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
            // A step of the phase nudge on its frame, and the block split at the next.
            self.apply_nudge();
            let mut len = (n - done).min(self.config.max_block);
            if self.nudge != 0 && self.nudge_since < dsp::NUDGE_EVERY {
                len = len.min(dsp::NUDGE_EVERY - self.nudge_since);
            }
            // Split at the count-in's end and at the loop's end, so each wraps on its frame.
            if self.playing && self.counting > 0 {
                len = len.min(self.counting as usize);
            } else if let (true, Some((_, b))) = (self.playing, self.loop_range) {
                if self.position < b {
                    len = len.min((b - self.position) as usize);
                }
            }
            if let (true, Some((at, ..))) = (self.playing && self.counting == 0, &self.retime_at) {
                if *at > self.position {
                    len = len.min((*at - self.position) as usize);
                }
            }
            self.process_block(
                input,
                done,
                &mut left[done..done + len],
                &mut right[done..done + len],
            );
            for (k, [ol, or]) in outs.iter_mut().enumerate().take(EXT_PAIRS) {
                if ol.len() < done + len || or.len() < done + len {
                    continue;
                }
                let (ol, or) = (&mut ol[done..done + len], &mut or[done..done + len]);
                if self.ext_used & (1 << k) != 0 {
                    ol.copy_from_slice(&self.ext[k][0][..len]);
                    or.copy_from_slice(&self.ext[k][1][..len]);
                } else {
                    ol.fill(0.0);
                    or.fill(0.0);
                }
            }
            self.clock += len as u64;
            done += len;
            self.nudge_since = self.nudge_since.saturating_add(len);
            if let (true, Some((a, b))) = (self.playing && self.counting == 0, self.loop_range) {
                if self.position == b {
                    self.position = a;
                    // As a seek: held notes go, and bend, mod wheel and the sustain pedal come
                    // back to rest (a lane under the playhead is chased at the loop's start),
                    // so a pedal pressed late in the loop doesn't hold its start's notes.
                    self.release_all_notes();
                    for t in &mut self.tracks {
                        t.builtin_reset_controls();
                    }
                }
            }
        }
        self.status.position.store(self.position, Ordering::Relaxed);
        self.status.playing.store(self.playing, Ordering::Relaxed);
        // Each track's session for the page, while it has one (and once more as it ends).
        let tl = clock::Timeline::new(self.tempo, self.tempo_map.as_deref());
        let at = self.position as f64;
        let bpm = match self.tempo_map.as_deref() {
            Some(m) => m.bpm_at(at),
            None => 60.0 * SAMPLE_RATE as f64 / self.tempo.beat,
        };
        let st = &self.status;
        st.beat_at.store(u64::MAX, Ordering::Release);
        st.beat.store(tl.beat_at(at).to_bits(), Ordering::Release);
        st.bpm.store(bpm.to_bits(), Ordering::Release);
        st.beat_at.store(self.position, Ordering::Release);
        // (A return's envelope clips are in its session too: its row is after the tracks'.)
        let lanes = self.config.tracks + self.config.returns;
        for (t, track) in self.tracks.iter_mut().take(lanes).enumerate() {
            let s = &mut track.session;
            let idle = s.idle();
            if idle && !s.shown {
                continue;
            }
            s.shown = !idle;
            self.status.write_session(t, &s.view(self.position, &tl));
        }
        self.status
            .recording
            .store(self.recording, Ordering::Relaxed);
        self.status.counting.store(self.counting, Ordering::Relaxed);
        // Last: what the status holds now includes every command up to this mark.
        self.status.ack.store(self.acked, Ordering::Release);
        if sampled {
            cpu::add(&self.status.cpu_ticks, cpu::now().wrapping_sub(started));
            cpu::add(&self.status.cpu_sampled, n as u64);
        }
        // The next block's tracks that nothing live reaches, on the workers until it comes.
        self.ahead_launch(n);
        pool::leave();
    }

    fn give_back(&mut self, sample: Arc<Sample>) {
        self.discard(Garbage::Sample(sample));
    }

    /// Hands back an arrangement clip and its warp.
    fn give_back_arr(&mut self, c: ArrClip) {
        if let Some(w) = c.warp {
            self.discard(Garbage::Warp(w));
        }
        self.give_back_clip(c.clip);
    }

    /// Hands back an arrangement MIDI clip and the tempo it keeps.
    fn give_back_midi(&mut self, c: ArrMidi) {
        self.discard(Garbage::Notes(c.clip.notes));
        if let Some(map) = c.base.and_then(|b| b.map) {
            self.discard(Garbage::TempoMap(map));
        }
    }

    /// Hands back everything a clip holds.
    fn give_back_clip(&mut self, clip: Clip) {
        self.discard(Garbage::Sample(clip.sample));
        if let Some(shape) = clip.shape {
            self.discard(Garbage::Shape(shape));
        }
    }

    fn discard(&mut self, g: Garbage) {
        give_back(&mut self.returned, &self.status, g);
    }

    /// The built-in instrument a command names: a track's, or (at [`racks::CHAIN_LANE`] and
    /// past) one of its rack's chains'.
    fn builtin_mut(&mut self, track: usize) -> Option<&mut instrument::Builtin> {
        match racks::chain_of(track) {
            Some((t, c)) => self.tracks.get_mut(t)?.chain_insts[c].as_deref_mut(),
            None => self.tracks.get_mut(track).map(|t| &mut t.inst),
        }
    }

    /// The free chain of a track, a return or the master ([`MASTER_SLOT`]).
    fn units_mut(&mut self, track: usize) -> Option<&mut chain::FreeChain> {
        if track == MASTER_SLOT {
            return Some(&mut self.master_units);
        }
        self.tracks.get_mut(track).map(|t| &mut *t.units)
    }

    /// The device commands, on any owner's free chain.
    fn device_command(&mut self, c: Command) {
        match c {
            Command::SetDevice {
                track,
                slot,
                device,
            } => {
                let returned = &mut self.returned;
                let status = &self.status;
                let mut free = |f: chain::Freed| give_back(returned, status, f.into());
                let emptied = device.is_none();
                let ok = if track == MASTER_SLOT {
                    self.master_units.set(slot, device, free)
                } else if let Some(t) = self.tracks.get_mut(track) {
                    let ok = t.units.set(slot, device, free);
                    if ok && emptied {
                        t.drop_inst_params(slot);
                    }
                    ok
                } else {
                    if let Some(d) = device {
                        free(chain::Freed::Instance(d));
                    }
                    false
                };
                if ok {
                    self.pdc_dirty = true;
                } else {
                    self.refuse();
                }
            }
            Command::SetDeviceParams {
                track,
                slot,
                params,
            } => {
                let done = match self.units_mut(track) {
                    Some(u) => {
                        let was = u.latency();
                        let ok = u.set_params(slot, &params);
                        (ok, was != u.latency())
                    }
                    None => (false, false),
                };
                self.pdc_dirty |= done.1;
                self.discard(Garbage::DeviceParams(params));
                if !done.0 {
                    self.refuse();
                }
            }
            Command::SetDeviceOrder { track, order } => match self.units_mut(track) {
                Some(u) => {
                    u.set_order(order);
                    self.pdc_dirty = true;
                }
                None => self.refuse(),
            },
            Command::SetDeviceMemory {
                track,
                slot,
                memory,
            } => {
                let r = match self.units_mut(track) {
                    Some(u) => u.give(slot, memory),
                    None => Err(memory),
                };
                match r {
                    Ok(old) => {
                        if let Some(old) = old {
                            self.discard(Garbage::Any(old));
                        }
                    }
                    Err(m) => {
                        self.discard(Garbage::Any(m));
                        self.refuse();
                    }
                }
            }
            Command::SetRackLayout {
                track,
                slot,
                layout,
            } => {
                let r = match self.units_mut(track) {
                    Some(u) => u.set_layout(slot, layout),
                    None => Err(layout),
                };
                match r {
                    Ok(old) => {
                        self.discard(Garbage::Layout(old));
                        self.pdc_dirty = true;
                    }
                    Err(l) => {
                        self.discard(Garbage::Layout(l));
                        self.refuse();
                    }
                }
            }
            Command::SetChainLayout {
                track,
                slot,
                layout,
            } => {
                let r = match self.units_mut(track) {
                    Some(u) => u.set_chain_layout(slot, layout),
                    None => Err(layout),
                };
                match r {
                    Ok(old) => {
                        self.discard(Garbage::Any(old));
                        self.pdc_dirty = true;
                    }
                    Err(l) => {
                        self.discard(Garbage::Any(l));
                        self.refuse();
                    }
                }
            }
            Command::SetAutomation {
                track,
                param: Param::Unit { slot, index },
                envelope,
            } => {
                let r = match self.units_mut(track) {
                    Some(u) => u.set_auto(slot, index, envelope),
                    None => Err(envelope),
                };
                match r {
                    Ok(old) => {
                        if let Some(old) = old {
                            self.discard(Garbage::Envelope(old));
                        }
                    }
                    Err(e) => {
                        if let Some(e) = e {
                            self.discard(Garbage::Envelope(e));
                        }
                        self.refuse();
                    }
                }
            }
            _ => {}
        }
    }

    fn discard_held(&mut self, h: session::Held) {
        discard_held(&mut self.returned, &self.status, h);
    }

    /// The tempo becomes `grid` and `map`; with `keep`, everything that runs on the timeline
    /// keeps its beat (see [`Command::Retime`]).
    fn retime(&mut self, grid: dsp::Grid, map: Option<Arc<TempoMap>>, keep: bool) {
        self.retime_landing(grid, map, keep, None);
    }

    /// A step of the pending phase nudge ([`Command::NudgePhase`]), if one is due: a small one
    /// [`dsp::NUDGE_EVERY`] frames after the last, bent over by each track's declick so audio
    /// clips don't click; a large one at once, as a seek.
    fn apply_nudge(&mut self) {
        if self.nudge == 0 || !self.playing || self.counting > 0 || self.recording {
            return;
        }
        let step = dsp::nudge_step(self.nudge);
        let jump = step.abs() > dsp::NUDGE_STEP;
        if !jump && self.nudge_since < dsp::NUDGE_EVERY {
            return;
        }
        let Some(p) = dsp::nudged(self.position, step, self.loop_range) else {
            return;
        };
        self.position = p;
        self.nudge -= step;
        self.nudge_since = 0;
        if jump {
            // A jump, as a seek (the sessions keep their loops on the bars).
            self.release_all_notes();
            for t in &mut self.tracks {
                t.session.seek(p);
            }
        }
        for t in &mut self.tracks {
            t.declick.jump();
        }
    }

    /// [`Engine::retime`]; `landing`: the frame a scene's tempo was waiting for (clips launched
    /// for that frame were made at the new tempo already).
    fn retime_landing(
        &mut self,
        grid: dsp::Grid,
        map: Option<Arc<TempoMap>>,
        keep: bool,
        landing: Option<u64>,
    ) {
        let old_grid = std::mem::replace(&mut self.tempo, grid);
        let old_map = std::mem::replace(&mut self.tempo_map, map);
        let mut moved = false;
        if keep {
            let old = clock::Timeline::new(old_grid, old_map.as_deref());
            let new = clock::Timeline::new(self.tempo, self.tempo_map.as_deref());
            if !old.same(&new) {
                let to = |f: u64| clock::remap(&old, &new, f);
                let was = self.position;
                let p = to(was);
                moved = p != was;
                self.position = p;
                self.loop_range = self
                    .loop_range
                    .map(|(a, b)| (to(a), to(b)))
                    .filter(|(a, b)| b > a);
                let (returned, status) = (&mut self.returned, &self.status);
                for t in &mut self.tracks {
                    t.session.retime(&old, &new, landing);
                    // MIDI clips play by their beats until the page sends them again.
                    for c in &mut t.midi {
                        let back = match &c.base {
                            None => true,
                            Some(b) => b.timeline().same(&new),
                        };
                        if c.base.is_none() {
                            c.base = Some(clock::Base {
                                grid: old_grid,
                                map: old_map.clone(),
                            });
                        } else if back {
                            // Back to the tempo they were made at.
                            if let Some(map) = c.base.take().and_then(|b| b.map) {
                                give_back(returned, status, Garbage::TempoMap(map));
                            }
                        }
                    }
                    // Rendered warped clips keep their beat; the one under the playhead carries
                    // on from where it is (its audio is still the old tempo's), so it doesn't
                    // jump. Clips warped as they play are placed by beats already; unwarped
                    // audio stays where it is in time.
                    for c in &mut t.clips {
                        c.swap = match c.swap {
                            Swap::In(at) => Swap::In(to(at)),
                            Swap::Out(at) => Swap::Out(to(at)),
                            Swap::None => Swap::None,
                        };
                        if let Some(w) = c.warp.as_deref_mut().filter(|w| w.is_live()) {
                            w.shift(p as i64 - was as i64);
                            continue;
                        }
                        if c.warp.is_some() {
                            let (s, e) = (c.clip.start, c.clip.start + c.clip.len);
                            c.clip.start = if s <= was && was < e {
                                (s + p).saturating_sub(was)
                            } else {
                                to(s)
                            };
                        }
                    }
                }
            }
        }
        if moved && self.playing && self.counting == 0 {
            // The notes sounding carry on (they end on their beats, above), as in Live. What
            // the clips' audio jumps by is bent over.
            for t in &mut self.tracks {
                t.declick.jump();
            }
        }
        if let Some(old) = old_map {
            self.discard(Garbage::TempoMap(old));
        }
    }

    /// Files the timed live notes that came in under their tracks. A note-on is heard only on
    /// a track that is listening, as with [`Command::NoteOn`].
    fn take_live_notes(&mut self) {
        while let Ok(n) = self.live_in.pop() {
            match self.tracks.get_mut(n.track) {
                Some(t) if t.instrument && n.pitch < 128 => {
                    let e = if n.kind == EventKind::Note {
                        let on = n.velocity > 0.0;
                        if on && !t.monitoring() {
                            continue;
                        }
                        NoteEvent::note(0, on, n.pitch, if on { n.velocity.min(1.0) } else { 0.0 })
                    } else {
                        if !hears_control(t.monitoring(), n.kind, n.pitch, n.velocity) {
                            continue;
                        }
                        NoteEvent::control(0, n.kind, n.pitch, n.kind.clamp(n.velocity))
                    };
                    if t.timed.len() < LIVE {
                        t.timed.push((n.at, e.on_channel(n.channel)));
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
            t.chase = true;
            t.midifx.reset();
            t.units.midi_reset();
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

    /// Moves every track to its new lane ([`Command::Relane`]). With nothing rendered ahead
    /// (the command waits for that): the tracks, their routing, and what rendering ahead keeps
    /// per track. At most `len - 1` swaps per list; never allocates.
    fn relane(&mut self, r: &relane::Relane) {
        let n = self.config.tracks;
        if r.len() > n {
            self.refuse();
            return;
        }
        if r.is_identity() {
            return;
        }
        r.apply(&mut self.tracks[..n]);
        self.routing.relane(r);
        let a = &mut *self.ahead;
        r.apply(&mut a.ready);
        r.apply(&mut a.live_until);
        r.apply(&mut a.shallow);
        let done = &a.batch.done;
        r.apply_with(done.len(), |x, y| {
            let v = done[x].load(Ordering::Relaxed);
            done[x].store(done[y].load(Ordering::Relaxed), Ordering::Relaxed);
            done[y].store(v, Ordering::Relaxed);
        });
        if let Some(taps) = &mut self.taps {
            taps.relane(r);
        }
        self.update_solo();
        self.pdc_dirty = true;
    }

    fn update_solo(&mut self) {
        let tracks = &self.tracks;
        self.routing.update_solo(|t| tracks[t].solo);
    }

    /// Return `r`'s track.
    fn return_mut(&mut self, r: usize) -> Option<&mut Track> {
        if r < self.config.returns {
            self.tracks.get_mut(self.config.tracks + r)
        } else {
            None
        }
    }

    /// One of a track's sidechain sources ([`Command::SetSidechainSource`]); refused if it
    /// names nothing or would make a loop.
    fn set_key(&mut self, track: usize, key: usize, index: usize, source: Option<usize>, tap: Tap) {
        let n = self.config.tracks;
        let fits = track < n
            && key < routing::SIDECHAINS
            && index < routing::KEY_SOURCES
            && source.is_none_or(|s| s < n && s != track);
        // source -> track closes a loop when track already reaches source.
        if !fits || source.is_some_and(|s| self.routing.reaches(track, s)) {
            self.refuse();
        } else {
            let k = key * routing::KEY_SOURCES + index;
            self.routing.hearing(track, |r| r.keys[track][k] = source);
            self.routing.key_tap[track][k] = tap;
            self.routing.dirty = true;
        }
    }

    fn refuse(&self) {
        self.status.refused.fetch_add(1, Ordering::Relaxed);
    }

    /// Ends the swaps whose crossfade is over: the old render goes, the new one plays on.
    fn end_swaps(&mut self) {
        let now = self.position;
        let mut left = 0;
        for ti in 0..self.tracks.len() {
            let mut i = 0;
            while i < self.tracks[ti].clips.len() {
                match self.tracks[ti].clips[i].swap {
                    Swap::Out(at) if now >= at + dsp::SWAP => {
                        let gone = self.tracks[ti].clips.swap_remove(i);
                        self.give_back_arr(gone);
                        continue;
                    }
                    Swap::In(at) if now >= at + dsp::SWAP => {
                        self.tracks[ti].clips[i].swap = Swap::None;
                    }
                    Swap::In(_) | Swap::Out(_) => left += 1,
                    Swap::None => {}
                }
                i += 1;
            }
        }
        self.swapping = left;
    }

    fn apply_commands(&mut self) {
        if self.swapping > 0 {
            self.end_swaps();
        }
        self.take_live_notes();
        loop {
            // With tracks rendered for this block, a command that would reshape it waits for
            // the next callback (which then runs live), and so does everything after it.
            if self.ahead.pending && self.commands.peek().is_ok_and(ahead::reshapes) {
                break;
            }
            let Ok(command) = self.commands.pop() else {
                break;
            };
            self.ahead.touch(&command, self.clock);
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
                    self.nudge = 0;
                    if let Some((_, _, Some(map), _)) = self.retime_at.take() {
                        self.discard(Garbage::TempoMap(map));
                    }
                    for t in &mut self.tracks {
                        t.builtin_reset_controls();
                    }
                }
                Command::NudgePhase(frames) => {
                    if self.playing {
                        let most = 8 * SAMPLE_RATE as i64;
                        self.nudge = frames.clamp(-most, most);
                    }
                }
                Command::Seek(at) => {
                    self.position = at;
                    self.nudge = 0;
                    self.release_all_notes();
                    for t in &mut self.tracks {
                        t.builtin_reset_controls();
                        // What the delays held is from where the playhead was: a delay that
                        // changes later has no history from there to fade from.
                        t.forget_delays();
                    }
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
                Command::SetTrackDelay {
                    track,
                    frames,
                    line,
                } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        let early = t.delay.early();
                        let old = t.delay.set(frames, line);
                        self.pdc_dirty |= early != t.delay.early();
                        if let Some(old) = old {
                            self.discard(Garbage::Any(old));
                        }
                    }
                    None => {
                        if let Some(l) = line {
                            self.discard(Garbage::Any(l));
                        }
                        self.refuse();
                    }
                },
                Command::SetTrackSendsOnly { track, on } => match self.tracks.get_mut(track) {
                    Some(t) => t.sends_only = on,
                    None => self.refuse(),
                },
                Command::SetTrackActive {
                    track,
                    active,
                    rings,
                } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        if t.active != active {
                            t.active = active;
                            // Off: what it holds is let go of now (its voices ring out unheard
                            // for a moment, then it is not run at all).
                            t.wind = if active { 0 } else { rings::WIND_OUT };
                            if !active {
                                t.builtin_release_all();
                                if let Some(p) = &mut t.player {
                                    p.release_all();
                                }
                            }
                            self.pdc_dirty = true;
                        }
                        if let Some(mut r) = rings {
                            t.swap_rings(&mut r);
                            self.discard(Garbage::Any(r));
                        }
                    }
                    None => {
                        self.refuse();
                        if let Some(r) = rings {
                            self.discard(Garbage::Any(r));
                        }
                    }
                },
                Command::SetTrackSolo { track, solo } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        t.solo = solo;
                        self.update_solo();
                    }
                    None => self.refuse(),
                },
                Command::SetTrackOutput { track, output } => {
                    // Only tracks route; returns go to the master.
                    let n = self.config.tracks;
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
                    let tap = if pre { Tap::PostFx } else { Tap::PostMixer };
                    match device {
                        devices::Device::Comp => self.set_key(track, 0, 0, source, tap),
                        devices::Device::Gate => self.set_key(track, 1, 0, source, tap),
                        _ => self.refuse(),
                    }
                }
                Command::SetSidechainSource {
                    track,
                    key,
                    index,
                    source,
                    tap,
                } => self.set_key(track, key, index, source, tap),
                Command::SetAudioFrom { track, from } => {
                    let (n, all) = (self.config.tracks, self.tracks.len());
                    let source = from.map(|(lane, tap)| {
                        let src = if lane == MASTER_SLOT {
                            Source::Master
                        } else {
                            Source::Lane(lane)
                        };
                        (src, tap)
                    });
                    let fits = track < n
                        && match source {
                            Some((Source::Lane(s), _)) => s < all && s != track,
                            _ => true,
                        };
                    // A track (not a return) it hears in the same block: s -> track closes a
                    // loop when track already reaches s.
                    let loops = matches!(source, Some((Source::Lane(s), _)) if s < n && self.routing.reaches(track, s));
                    if !fits || loops {
                        self.refuse();
                    } else {
                        self.routing.hearing(track, |r| r.from[track] = source);
                        self.tracks[track].routed = source.is_some();
                        self.routing.dirty = true;
                    }
                }
                Command::SetPluginOut { track, out } => {
                    let fits = track < self.config.tracks && out.is_none_or(|k| k < PLUGIN_OUTS);
                    if fits {
                        self.routing.from_out[track] = out.map(|k| k as u8);
                        self.routing.dirty = true;
                    } else {
                        self.refuse();
                    }
                }
                Command::SetPluginKey { track, slot, key } => {
                    let fits = slot < INSERTS && key.is_none_or(|k| k < routing::SIDECHAINS);
                    match self.tracks.get_mut(track) {
                        Some(t) if fits => t.insert_keys[slot] = key.map_or(0, |k| k as u8 + 1),
                        _ => self.refuse(),
                    }
                }
                Command::SetMidiFrom { track, from } => {
                    let n = self.config.tracks;
                    let fits = track < n && from.is_none_or(|s| s < n && s != track);
                    let was = self.routing.midi_from.get(track).copied().flatten();
                    let full = fits
                        && from.is_some()
                        && was.is_none()
                        && self.routing.midi_sources(track) >= routing::MIDI_INS;
                    if !fits || full || from.is_some_and(|s| self.routing.reaches(track, s)) {
                        self.refuse();
                    } else {
                        self.routing.hearing(track, |r| r.midi_from[track] = from);
                        self.routing.dirty = true;
                    }
                }
                Command::SetMidiTo { track, to } => {
                    let n = self.config.tracks;
                    let fits = track < n && to.is_none_or(|d| d < n && d != track);
                    let full = to.is_some_and(|d| {
                        fits && self.routing.midi_to[track] != Some(d)
                            && self.routing.midi_sources(d) >= routing::MIDI_INS
                    });
                    if !fits || full || to.is_some_and(|d| self.routing.reaches(d, track)) {
                        self.refuse();
                    } else {
                        self.routing.midi_to[track] = to;
                        self.routing.dirty = true;
                        // Its own instrument falls silent: what it held is let go.
                        let t = &mut self.tracks[track];
                        if let Some(p) = &mut t.player {
                            p.release_all();
                        }
                        t.builtin_release_all();
                    }
                }
                Command::SetCrossfade { track, side } => match self.routing.side.get_mut(track) {
                    Some(s) => *s = side,
                    None => self.refuse(),
                },
                Command::SetCrossfader(pos) => {
                    self.routing.crossfader = if pos.is_finite() {
                        pos.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    };
                }
                Command::SetPunch { start, end } => self.punch = (start, end),
                Command::SetCue { sample, gain } => {
                    if let Some(old) = self.cue.set(sample, gain) {
                        self.give_back(old);
                    }
                }
                Command::SetTrackExtOut { track, pair } => match self.tracks.get_mut(track) {
                    Some(t) => t.ext_out = pair.min(EXT_PAIRS as u8),
                    None => self.refuse(),
                },
                Command::SetCueOutput(pair) => self.cue_out = pair.min(EXT_PAIRS as u8),
                Command::Relane(r) => {
                    self.relane(&r);
                    self.discard(Garbage::Any(r));
                }
                Command::AddClip { track, clip } => {
                    let room = self
                        .tracks
                        .get(track)
                        .is_some_and(|t| t.clips.len() < t.clips.capacity());
                    if room {
                        // within capacity: no allocation
                        self.tracks[track].clips.push(ArrClip::new(clip, None));
                    } else {
                        self.refuse();
                        self.give_back_clip(clip);
                    }
                }
                Command::AddWarpedClip { track, clip, warp } => {
                    let room = self
                        .tracks
                        .get(track)
                        .is_some_and(|t| t.clips.len() < t.clips.capacity());
                    if room {
                        let swap = warp.swaps();
                        let mut c = ArrClip::new(clip, Some(warp));
                        // A new render of a clip playing: the two crossfade on the next bar.
                        let rolling = self.playing && self.counting == 0;
                        let id = c.clip.id;
                        let tl = clock::Timeline::new(self.tempo, self.tempo_map.as_deref());
                        let bar = clock::next_line(&tl, self.position + 1, Quant::Bars(1));
                        let old = self.tracks[track]
                            .clips
                            .iter_mut()
                            .find(|o| o.clip.id == id && o.swap == Swap::None);
                        match (swap && rolling, old, bar) {
                            (true, Some(old), Some(at)) => {
                                old.swap = Swap::Out(at);
                                c.swap = Swap::In(at);
                                self.swapping += 1;
                            }
                            _ => {
                                // At once: the old one goes.
                                if let Some(i) = self.tracks[track]
                                    .clips
                                    .iter()
                                    .position(|o| o.clip.id == id && swap)
                                {
                                    let gone = self.tracks[track].clips.swap_remove(i);
                                    self.give_back_arr(gone);
                                }
                            }
                        }
                        self.tracks[track].clips.push(c);
                    } else {
                        self.refuse();
                        self.give_back_arr(ArrClip::new(clip, Some(warp)));
                    }
                }
                Command::RemoveClip { track, id } => {
                    // Both halves of a swap under way, if it is in one.
                    let mut found = false;
                    while let Some(i) = self
                        .tracks
                        .get(track)
                        .and_then(|t| t.clips.iter().position(|c| c.clip.id == id))
                    {
                        let clip = self.tracks[track].clips.swap_remove(i);
                        self.give_back_arr(clip);
                        found = true;
                    }
                    if !found {
                        self.refuse();
                    }
                }
                Command::MoveClip { track, id, start } => {
                    match self.tracks.get_mut(track).and_then(|t| {
                        t.clips
                            .iter_mut()
                            .find(|c| c.clip.id == id && !matches!(c.swap, Swap::Out(_)))
                    }) {
                        Some(c) => c.clip.start = start,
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
                // Stored as the callback ends, with the position the commands before it made.
                Command::Ack(n) => self.acked = n,
                Command::SetLoop(range) => {
                    self.loop_range = range.filter(|(a, b)| b > a);
                }
                Command::SetTempo {
                    bpm,
                    beats,
                    unit,
                    offset,
                } => {
                    self.tempo = dsp::Grid::meter(bpm, beats, unit, offset);
                }
                Command::SetTempoMap(map) => {
                    if let Some(old) = std::mem::replace(&mut self.tempo_map, map) {
                        self.discard(Garbage::TempoMap(old));
                    }
                }
                Command::SetTaps(taps) => {
                    if let Some(old) = std::mem::replace(&mut self.taps, taps) {
                        self.discard(Garbage::Taps(old));
                    }
                }
                Command::SetMetronome(on) => self.metronome = on,
                Command::SetCountIn(frames) => self.count_in = frames,
                Command::SetTrackSend {
                    track,
                    send,
                    amount,
                } => {
                    let returns = self.config.returns;
                    // A return sends only to the returns after it.
                    let is_return = track >= self.config.tracks;
                    let first = if is_return {
                        track - self.config.tracks + 1
                    } else {
                        0
                    };
                    match self.tracks.get_mut(track) {
                        Some(t) if send < returns && (!is_return || send >= first) => {
                            let amount = amount.max(0.0);
                            // A return feeding another changes what compensation must meet.
                            self.pdc_dirty |= is_return && (t.sends[send] > 0.0) != (amount > 0.0);
                            t.sends[send] = amount;
                            if amount > 0.0 {
                                t.send_hi = t.send_hi.max(send + 1);
                            }
                        }
                        _ => self.refuse(),
                    }
                }
                Command::SetSendPre { track, send, pre } => match self.tracks.get_mut(track) {
                    Some(t) if send < self.config.returns => t.send_pre[send] = pre,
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
                            let late = t.saturator.latency();
                            t.saturator.set(&saturator);
                            self.pdc_dirty |= late != t.saturator.latency();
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
                Command::SetTrackEffect { track, effect } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        use effects::Effect as E;
                        let (b, a, fx) = (&mut *t.base, &mut *t.applied, &mut *t.fx);
                        match effect {
                            E::AutoFilter(s) => {
                                (b.auto_filter, a.auto_filter) = (s, s);
                                fx.auto_filter.set(&s);
                            }
                            E::Chorus(s) => {
                                (b.chorus, a.chorus) = (s, s);
                                fx.chorus.set(&s);
                            }
                            E::Phaser(s) => {
                                (b.phaser, a.phaser) = (s, s);
                                fx.phaser.set(&s);
                            }
                            E::Reverb(s) => {
                                (b.reverb, a.reverb) = (s, s);
                                fx.reverb.set(&s);
                            }
                            E::Delay(s) => {
                                (b.delay, a.delay) = (s, s);
                                fx.delay.set(&s);
                            }
                            E::Multiband(s) => {
                                (b.multiband, a.multiband) = (s, s);
                                fx.multiband.set(&s);
                            }
                            E::Glue(s) => {
                                (b.glue, a.glue) = (s, s);
                                fx.glue.set(&s);
                            }
                            E::Limiter(s) => {
                                // Looking ahead makes it late: compensate again.
                                self.pdc_dirty |= fx.limiter.lookahead && s.on != a.limiter.on;
                                (b.limiter, a.limiter) = (s, s);
                                fx.limiter.set(&s);
                            }
                            E::Eq8(s) => {
                                (b.eq8, a.eq8) = (s, s);
                                fx.eq8.set(&s);
                            }
                            E::Redux(s) => {
                                (b.redux, a.redux) = (s, s);
                                fx.redux.set(&s);
                            }
                        }
                        t.fx_on = t.applied.effects_on();
                        if t.device_autos > 0 {
                            t.devices_dirty = true;
                        }
                    }
                    None => self.refuse(),
                },
                Command::SetTrackEffectMemory { track, memory } => {
                    match self.tracks.get_mut(track) {
                        Some(t) => {
                            let old = match memory {
                                effects::Memory::Reverb(m) => {
                                    t.fx.reverb.give(m).map(effects::Memory::Reverb)
                                }
                                effects::Memory::Delay(m) => {
                                    t.fx.delay.give(m).map(effects::Memory::Delay)
                                }
                            };
                            if let Some(old) = old {
                                self.discard(Garbage::Memory(old));
                            }
                        }
                        None => {
                            self.discard(Garbage::Memory(memory));
                            self.refuse();
                        }
                    }
                }
                Command::SetTrackChain { track, chain } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        t.chain = chain;
                        self.pdc_dirty = true;
                    }
                    None => self.refuse(),
                },
                Command::SetReturnGain { ret, gain } => match self.return_mut(ret) {
                    Some(r) => r.gain = gain.max(0.0),
                    None => self.refuse(),
                },
                Command::SetReturnPan { ret, pan } => match self.return_mut(ret) {
                    Some(r) => r.pan = pan.clamp(-1.0, 1.0),
                    None => self.refuse(),
                },
                Command::SetReturnMute { ret, mute } => match self.return_mut(ret) {
                    Some(r) => r.mute = mute,
                    None => self.refuse(),
                },
                Command::LatencyChanged => self.pdc_dirty = true,
                Command::AddMidiClip { track, clip } => {
                    let room = self
                        .tracks
                        .get(track)
                        .is_some_and(|t| t.midi.len() < t.midi.capacity());
                    if room {
                        // within capacity
                        self.tracks[track].midi.push(ArrMidi { clip, base: None });
                    } else {
                        self.refuse();
                        self.discard(Garbage::Notes(clip.notes));
                    }
                }
                Command::RemoveMidiClip { track, id } => {
                    let found = self
                        .tracks
                        .get(track)
                        .and_then(|t| t.midi.iter().position(|c| c.clip.id == id));
                    match found {
                        Some(i) => {
                            let clip = self.tracks[track].midi.swap_remove(i);
                            self.give_back_midi(clip);
                        }
                        None => self.refuse(),
                    }
                }
                Command::MoveMidiClip { track, id, start } => {
                    match self
                        .tracks
                        .get_mut(track)
                        .and_then(|t| t.midi.iter_mut().find(|c| c.clip.id == id))
                    {
                        // Moved by the page, under the tempo playing now: a clip still
                        // playing by an earlier tempo's frames is placed in those.
                        Some(c) => {
                            c.clip.start = match &c.base {
                                Some(b) => {
                                    let now =
                                        clock::Timeline::new(self.tempo, self.tempo_map.as_deref());
                                    clock::remap(&now, &b.timeline(), start)
                                }
                                None => start,
                            }
                        }
                        None => self.refuse(),
                    }
                }
                Command::SetInstrument { track, synth } if track >= racks::CHAIN_LANE => {
                    match (self.builtin_mut(track), synth) {
                        (Some(b), Some(s)) => b.set_synth(&s),
                        (Some(b), None) => b.release_all(),
                        _ => self.refuse(),
                    }
                }
                Command::SetChainInstrument { track, inst } => {
                    let old = match racks::chain_of(track)
                        .and_then(|(t, c)| Some((self.tracks.get_mut(t)?, c)))
                    {
                        Some((t, c)) => std::mem::replace(&mut t.chain_insts[c], inst),
                        None => {
                            self.refuse();
                            inst
                        }
                    };
                    if let Some(old) = old {
                        self.discard(Garbage::Any(old));
                    }
                }
                Command::SetInstrumentMemory {
                    track,
                    code,
                    memory,
                } => {
                    let back = match self.builtin_mut(track) {
                        Some(b) => b.give_unit(code, memory),
                        None => Err(memory),
                    };
                    match back {
                        Ok(Some(old)) => self.discard(Garbage::Any(old)),
                        Ok(None) => {}
                        Err(given) => {
                            self.refuse();
                            self.discard(Garbage::Any(given));
                        }
                    }
                }
                Command::SetUnitInstrument { track, index, unit } => {
                    let back = match self.builtin_mut(track) {
                        Some(b) => {
                            let was = b.latency();
                            let back = b.put_unit(index, unit);
                            self.pdc_dirty |= was != b.latency();
                            back
                        }
                        None => {
                            self.refuse();
                            Some(unit)
                        }
                    };
                    if let Some(u) = back {
                        self.discard(Garbage::Instrument(u));
                    }
                }
                Command::SetInstrument { track, synth } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        match synth {
                            Some(s) => {
                                t.instrument = true;
                                t.inst.set_synth(&s);
                            }
                            None => {
                                // Switched off: its voices are let go of and ring out unheard.
                                t.instrument = false;
                                t.builtin_release_all();
                                t.wind = rings::WIND_OUT;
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
                } => {
                    let e = NoteEvent::note(0, true, pitch, velocity);
                    if !play_live(self.tracks.get_mut(track), e, &self.status) {
                        self.refuse();
                    }
                }
                Command::NoteOff { track, pitch } => {
                    let e = NoteEvent::note(0, false, pitch, 0.0);
                    if !play_live(self.tracks.get_mut(track), e, &self.status) {
                        self.refuse();
                    }
                }
                Command::Control {
                    track,
                    kind,
                    number,
                    value,
                } => {
                    let e = NoteEvent::control(0, kind, number, value);
                    if kind == EventKind::Note
                        || !play_live(self.tracks.get_mut(track), e, &self.status)
                    {
                        self.refuse();
                    }
                }
                Command::Played { track, event } => {
                    if !play_live(self.tracks.get_mut(track), event, &self.status) {
                        self.refuse();
                    }
                }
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
                    slot: Slot::Instrument,
                    plugin,
                } if racks::chain_of(track).is_some() => {
                    // A VST3 instrument for a rack's chain.
                    let place = racks::chain_of(track).and_then(|(t, c)| {
                        let t = self.tracks.get_mut(t)?;
                        t.chain_players.get(c)?;
                        Some((t, c))
                    });
                    match place {
                        Some((t, c)) => {
                            let old = std::mem::replace(&mut t.chain_players[c], plugin);
                            t.chain_player_count =
                                t.chain_players.iter().flatten().count().min(255) as u8;
                            if let Some(old) = old {
                                self.discard(Garbage::Plugin(old));
                            }
                        }
                        None => {
                            self.refuse();
                            if let Some(p) = plugin {
                                self.discard(Garbage::Plugin(p));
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
                            self.discard_held(old);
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
                            self.discard_held(c);
                        }
                    }
                }
                Command::Retime {
                    bpm,
                    beats,
                    unit,
                    offset,
                    map,
                    keep,
                    at,
                } => {
                    let grid = dsp::Grid::meter(bpm, beats, unit, offset);
                    match at {
                        None => self.retime(grid, map, keep),
                        Some(at) => {
                            if let Some((_, _, Some(old), _)) =
                                self.retime_at.replace((at, grid, map, keep))
                            {
                                self.discard(Garbage::TempoMap(old));
                            }
                        }
                    }
                }
                Command::SetSlot { track, scene, slot } => {
                    // A return's slots hold envelope clips only (Live 13's): no audio, no notes.
                    let envelopes_only = slot
                        .as_deref()
                        .is_none_or(|e| e.clip.audio.is_none() && e.clip.midi.is_none());
                    let fits = scene < SCENES
                        && (track < self.config.tracks
                            || (track < self.config.tracks + self.config.returns
                                && envelopes_only));
                    let old = match self.tracks.get_mut(track) {
                        Some(t) if fits => t.session.set_slot(scene, slot),
                        _ => {
                            self.refuse();
                            slot
                        }
                    };
                    if let Some(old) = old {
                        self.discard(Garbage::Slot(old));
                    }
                }
                Command::LaunchSlot {
                    track,
                    scene,
                    at,
                    origin,
                } => match self
                    .tracks
                    .get_mut(track)
                    .map(|t| t.session.launch_slot(scene, at, origin))
                {
                    Some(Ok(old)) => {
                        if let Some(old) = old {
                            self.discard_held(old);
                        }
                    }
                    _ => self.refuse(),
                },
                Command::Repeat { track, repeat } => match self.tracks.get_mut(track) {
                    Some(t) => t.session.set_repeat(repeat),
                    None => self.refuse(),
                },
                Command::SeedSession(seed) => self.rng = clock::Rng::new(seed),
                Command::SetInstrumentKind { track, kind } => match self.builtin_mut(track) {
                    Some(b) => {
                        let was = b.latency();
                        b.set_kind(kind);
                        self.pdc_dirty |= was != b.latency();
                    }
                    None => self.refuse(),
                },
                Command::SetSampler { track, settings } => match self.builtin_mut(track) {
                    Some(t) => t.set_sampler(&settings),
                    None => self.refuse(),
                },
                Command::SetSamplerZone {
                    track,
                    zone,
                    settings,
                } => {
                    let ok = self
                        .builtin_mut(track)
                        .is_some_and(|t| t.sampler.set_zone(zone, &settings));
                    if !ok {
                        self.refuse();
                    }
                }
                Command::SetSamplerZoneSample {
                    track,
                    zone,
                    sample,
                } => {
                    let old = match self.builtin_mut(track) {
                        Some(t) => match t.sampler.set_zone_sample(zone, sample) {
                            Ok(old) => old,
                            Err(back) => {
                                self.refuse();
                                back
                            }
                        },
                        None => {
                            self.refuse();
                            sample
                        }
                    };
                    if let Some(old) = old {
                        self.give_back(old);
                    }
                }
                Command::SetWavetable { track, settings } => {
                    match self.builtin_mut(track) {
                        Some(t) => t.set_wavetable(&settings),
                        None => self.refuse(),
                    }
                    self.discard(Garbage::Settings(settings));
                }
                Command::SetDrift { track, settings } => {
                    match self.builtin_mut(track) {
                        Some(t) => t.set_drift(&settings),
                        None => self.refuse(),
                    }
                    self.discard(Garbage::Any(settings));
                }
                Command::SetFm { track, settings } => {
                    match self.builtin_mut(track) {
                        Some(t) => t.set_fm(&settings),
                        None => self.refuse(),
                    }
                    self.discard(Garbage::Any(settings));
                }
                Command::SetSynth3 {
                    track,
                    kind,
                    floats,
                } => {
                    let (done, moved) = match self.builtin_mut(track) {
                        Some(t) => {
                            let was = t.latency();
                            (t.set_synth3(kind, &floats[..]), was != t.latency())
                        }
                        None => (false, false),
                    };
                    // An External Instrument's latency moved (a ping): delay compensation.
                    self.pdc_dirty |= moved;
                    if !done {
                        self.refuse();
                    }
                    self.discard(Garbage::Any(floats));
                }
                Command::SetWavetableTable { track, osc, table } => {
                    let old = match self.builtin_mut(track) {
                        Some(t) if osc < 2 => t.wavetable.set_table(osc, table),
                        _ => {
                            self.refuse();
                            table
                        }
                    };
                    if let Some(old) = old {
                        self.discard(Garbage::Wavetable(old));
                    }
                }
                Command::SetInstrumentSample {
                    track,
                    code,
                    sample,
                } => {
                    // What comes back (the old sample, or the one given when nothing takes
                    // it) is freed on the control side, never here.
                    let back = match self.builtin_mut(track) {
                        Some(t) => t.set_unit_sample(code, sample),
                        None => Err(sample),
                    };
                    let old = match back {
                        Ok(old) => old,
                        Err(given) => {
                            self.refuse();
                            given
                        }
                    };
                    if let Some(old) = old {
                        self.give_back(old);
                    }
                }
                Command::SetSamplerSample { track, sample } => {
                    let old = match self.builtin_mut(track) {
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
                        .builtin_mut(track)
                        .is_some_and(|t| t.set_pad(pad, &settings));
                    if !ok {
                        self.refuse();
                    }
                }
                Command::SetDrumPadSample { track, pad, sample } => {
                    let old = match self.builtin_mut(track) {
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
                Command::SetMidiFx { track, settings } => match self.tracks.get_mut(track) {
                    Some(t) => {
                        t.base.midi = settings;
                        t.applied.midi = settings;
                        t.midifx.set(&settings);
                        t.devices_dirty |= t.device_autos > 0;
                    }
                    None => self.refuse(),
                },
                Command::Audition {
                    track,
                    pitch,
                    velocity,
                } => match self.tracks.get_mut(track) {
                    Some(t) if t.instrument && pitch < 128 => {
                        if t.player.is_some() || t.rack().is_some() {
                            live_note(&mut t.live, pitch, velocity > 0.0, velocity, &self.status);
                        } else {
                            t.builtin_note(velocity > 0.0, pitch, velocity);
                        }
                    }
                    _ => self.refuse(),
                },
                c @ (Command::SetDevice { .. }
                | Command::SetDeviceParams { .. }
                | Command::SetDeviceOrder { .. }
                | Command::SetRackLayout { .. }
                | Command::SetChainLayout { .. }
                | Command::SetDeviceMemory { .. }
                | Command::SetAutomation {
                    param: Param::Unit { .. },
                    ..
                }) => self.device_command(c),
                Command::SetMasterEq(eq) => self.master_eq.set(&eq),
                Command::SetMasterComp(comp) => self.master_comp.set(&comp),
                Command::SetLimiter(l) => self.limiter.set(&l),
                Command::ResetLoudness => self.loudness.reset(),
                // The master's fader (its devices' parameters are `Param::Unit`, above).
                Command::SetAutomation {
                    track: MASTER_SLOT,
                    param,
                    envelope,
                } => {
                    if param == Param::Gain {
                        if let Some(old) = std::mem::replace(&mut self.master_gain_auto, envelope) {
                            self.discard(Garbage::Envelope(old));
                        }
                    } else {
                        self.refuse();
                        if let Some(e) = envelope {
                            self.discard(Garbage::Envelope(e));
                        }
                    }
                }
                Command::SetAutomation {
                    track,
                    param,
                    envelope,
                } => {
                    let returns = self.config.returns;
                    let is_return = track >= self.config.tracks;
                    let exists = match param {
                        Param::Send(s) => s < returns,
                        _ => param.index().is_some(),
                    };
                    let place = self.tracks.get_mut(track).filter(|_| exists);
                    match place {
                        Some(t) => {
                            let place = match param {
                                Param::Device(d) => &mut t.device_auto[d.code()],
                                p => &mut t.auto[p.slot().unwrap_or(0)],
                            };
                            // A return's automated send may feed a later return.
                            if let Param::Send(s) = param {
                                self.pdc_dirty |= is_return;
                                if envelope.is_some() {
                                    t.send_hi = t.send_hi.max(s + 1);
                                }
                            }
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
                            self.give_back_arr(clip);
                        }
                        while let Some(clip) = self.tracks[t].midi.pop() {
                            self.give_back_midi(clip);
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
            let nt = self.config.tracks;
            let rt = &mut self.routing;
            // A track that is off makes the song no later.
            for (t, track) in self.tracks.iter().enumerate() {
                rt.own[t] = if track.active { track.latency() } else { 0 };
                rt.early[t] = if track.active { track.delay.early() } else { 0 };
            }
            for (q, edges) in rt.rsend.iter_mut().enumerate() {
                let ret = &self.tracks[nt + q];
                for (r, e) in edges.iter_mut().enumerate() {
                    *e = r > q && (ret.sends[r] > 0.0 || ret.auto[2 + r].is_some());
                }
            }
            rt.compensate();
            for (t, track) in self.tracks.iter_mut().enumerate() {
                if !track.active {
                    continue; // its rings may be empty; set again when it comes back on
                }
                track.pdc.set(rt.comp[t] as usize);
                track.send_delay.set(rt.sdelay[t] as usize);
                for d in 0..routing::SIDECHAINS {
                    track.key_delay[d].set(rt.kdelay[t][d] as usize);
                }
                if let (Some(fx), Some(r)) = (&mut track.ret_in, t.checked_sub(nt)) {
                    fx.input.set(rt.in_delay[r] as usize);
                    for (q, delay) in fx.pair.iter_mut().enumerate() {
                        delay.set(rt.pair[r][q] as usize);
                    }
                }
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
        let (punch, start) = (self.punch, self.position);
        let ring = (&mut self.rec_data, &mut self.rec_chunks, &*self.status);
        record_block(ring, track, start, l, r, punch, false);
    }

    fn process_block(&mut self, input: Input<'_>, at: usize, left: &mut [f32], right: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
        let n = left.len();
        if let Some(t) = self.taps.as_deref_mut() {
            t.clear(at, n);
        }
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
                if !t.arm || t.routed {
                    continue;
                }
                let Some(i) = t.input else { continue };
                match Self::track_input(&input, i, at, n) {
                    Some((l, r)) => self.record(ti, l, r),
                    None => {
                        self.status.record_missed.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }

        let transport = self.transport_at(rolling, from);
        let nt = self.config.tracks;
        let returns = self.config.returns;
        // Frames a beat, at the tempo where the block starts (the grid's own without a map).
        let beat = match self.tempo_map {
            None => self.tempo.beat,
            Some(_) => 60.0 * SAMPLE_RATE as f64 / transport.bpm,
        };
        // With workers, each track keeps its own buffers until its sound is summed.
        let parallel = self.pool.is_some() && self.lanes.len() > 1 && !pd_on_caller();
        // The tracks the workers rendered for this block: they are only committed, from
        // their rings. A block of another length than predicted (the host changed its buffer
        // size) hears them cut, or padded with silence, from their lanes.
        if !std::mem::take(&mut self.ahead.taken) {
            self.ahead.take_ready();
        }
        self.ahead.taken = false;
        let pre = self.ahead.pending;
        let head = self.ahead.head;
        self.ahead.head += 1;
        let mut copied = false;
        if pre {
            let a = &mut *self.ahead;
            let plan = a.batch.plans[(head % ahead::MAX_DEPTH as u64) as usize];
            let mut count = 0;
            if n != plan.n || from != plan.from {
                a.stats.missed += 1;
                copied = true;
            }
            for (t, _) in a.ready.iter().enumerate().filter(|(_, &r)| r) {
                count += 1;
                if copied {
                    let (src, _) = a.batch.slot(t, head);
                    let m = n.min(plan.n);
                    let b = &mut self.lanes[t];
                    let dst = b.sound.iter_mut().chain(b.send.iter_mut());
                    for (d, s) in dst.zip(src.sound.iter().chain(src.send.iter())) {
                        d[..m].copy_from_slice(&s[..m]);
                        d[m..n].fill(0.0);
                    }
                }
            }
            a.stats.blocks += 1;
            a.stats.tracks += count;
        }
        let Engine {
            tracks,
            routing: rt,
            scratch,
            lanes,
            pending,
            post_buf,
            pool,
            taps,
            status,
            rec_data,
            rec_chunks,
            recording,
            punch,
            tempo,
            tempo_map,
            clock: engine_clock,
            io_on,
            ext,
            ext_used,
            ahead,
            ..
        } = self;
        *ext_used = 0;
        let ahead = &mut **ahead;
        let ready: &[bool] = if pre { &ahead.ready } else { &[] };
        let is_ready = |ti: usize| ready.get(ti).copied().unwrap_or(false);
        let live = &mut ahead.live;
        let batch = &mut *ahead.batch;
        let cx = BlockCx {
            input,
            at,
            n,
            from,
            rolling,
            transport,
            beat,
            // The tempo the session's loops count in.
            tl: clock::Timeline::new(*tempo, tempo_map.as_deref()),
            clock: *engine_clock,
            io_on: *io_on,
            nt,
            returns,
            status,
        };
        let lane_of = |ti: usize| if parallel { ti } else { 0 };
        rt.begin_block();
        // The tracks, level by level: a level's tracks hear nothing of each other, so with
        // workers they run side by side; then each one's sound is summed in the routing order.
        let mut start = 0;
        for li in 0..rt.level_ends.len() {
            let end = rt.level_ends[li];
            if rolling && *recording {
                for oi in start..end {
                    let ti = rt.order[oi];
                    let ring = (&mut *rec_data, &mut *rec_chunks);
                    record_routed(&cx, rt, &tracks[ti], ti, ring, *punch);
                }
            }
            // With tracks rendered ahead, only the level's others are handed out.
            let live_n = if pre {
                live.clear();
                live.extend(rt.order[start..end].iter().filter(|&&t| !is_ready(t)));
                live.len()
            } else {
                end - start
            };
            match pool.as_ref().filter(|_| parallel && live_n > 1) {
                Some(pool) => {
                    let jobs = Jobs {
                        tracks: tracks.as_mut_ptr(),
                        lanes: lanes.as_mut_ptr(),
                        pending: pending.as_mut_ptr(),
                        scratch: scratch.as_mut_ptr(),
                        all: tracks.len().min(lanes.len()).min(pending.len()),
                        threads: scratch.len(),
                    };
                    let view = RtView::new(rt);
                    let order = if pre {
                        &live[..]
                    } else {
                        &view.order[start..end]
                    };
                    pool.run(live_n, &|j, w| {
                        // SAFETY: each track of the level runs once (the pool hands each job
                        // to one thread), and each thread has its own scratch.
                        unsafe { jobs.run(&cx, &view, order[j], w) }
                    });
                }
                None => {
                    for oi in start..end {
                        let ti = rt.order[oi];
                        if is_ready(ti) {
                            let (post, key) = (&mut *post_buf, &mut scratch[0].key_buf[0]);
                            let taps = taps.as_deref_mut();
                            let (ol, or) =
                                out_for(ext, ext_used, tracks[ti].ext_out, n, left, right);
                            let (lane, slot) = ahead_lane(batch, lanes, ti, head, copied);
                            commit_ahead(&cx, rt, ti, &slot, lane, post, key, taps, ol, or);
                            continue;
                        }
                        let (track, b) = (&mut tracks[ti], &mut lanes[lane_of(ti)]);
                        {
                            let view = RtView::new(rt);
                            pending[ti] =
                                render_track(&cx, &view, track, ti, &mut scratch[0], b.lane());
                        }
                        let (post, key) = (&mut *post_buf, &mut scratch[0].key_buf[0]);
                        let p = &pending[ti];
                        let taps = taps.as_deref_mut();
                        let (ol, or) = out_for(ext, ext_used, track.ext_out, n, left, right);
                        commit_track(&cx, rt, track, ti, p, b, post, key, taps, ol, or);
                    }
                    start = end;
                    continue;
                }
            }
            for oi in start..end {
                let ti = rt.order[oi];
                let (post, key) = (&mut *post_buf, &mut scratch[0].key_buf[0]);
                if is_ready(ti) {
                    let taps = taps.as_deref_mut();
                    let (ol, or) = out_for(ext, ext_used, tracks[ti].ext_out, n, left, right);
                    let (lane, slot) = ahead_lane(batch, lanes, ti, head, copied);
                    commit_ahead(&cx, rt, ti, &slot, lane, post, key, taps, ol, or);
                    continue;
                }
                let (track, b) = (&mut tracks[ti], &mut lanes[lane_of(ti)]);
                let (p, taps) = (&pending[ti], taps.as_deref_mut());
                let (ol, or) = out_for(ext, ext_used, track.ext_out, n, left, right);
                commit_track(&cx, rt, track, ti, p, b, post, key, taps, ol, or);
            }
            start = end;
        }
        if rt.order.len() > nt {
            // Every track has heard what the returns made last block: they make it again.
            rt.forget_late_returns();
            // Every track has run: the tracks' sends wait at each return's input to meet
            // earlier returns' sends (delay compensation).
            for r in 0..returns {
                let Some(fx) = tracks[nt + r].ret_in.as_deref_mut() else {
                    continue;
                };
                let fed = rt.fed[nt + r];
                if fx.input.len() > 0 && (fed || fx.input.ringing()) {
                    let (bl, br) = rt.feed(nt + r, n);
                    fx.input.process(bl, br, fed);
                }
            }
            // The returns, one after another (each may feed the later ones).
            for oi in nt..rt.order.len() {
                let ti = rt.order[oi];
                if rolling && *recording {
                    let ring = (&mut *rec_data, &mut *rec_chunks);
                    record_routed(&cx, rt, &tracks[ti], ti, ring, *punch);
                }
                let (track, b) = (&mut tracks[ti], &mut lanes[lane_of(ti)]);
                let view = RtView::new(rt);
                pending[ti] = render_track(&cx, &view, track, ti, &mut scratch[0], b.lane());
                let (post, key) = (&mut *post_buf, &mut scratch[0].key_buf[0]);
                let (p, taps) = (&pending[ti], taps.as_deref_mut());
                let (ol, or) = out_for(ext, ext_used, track.ext_out, n, left, right);
                commit_track(&cx, rt, track, ti, p, b, post, key, taps, ol, or);
            }
        }

        if pre {
            self.ahead.clear_ready();
        }

        // Session clips launched or stopped this block take over from here.
        if rolling {
            let tl = clock::Timeline::new(self.tempo, self.tempo_map.as_deref());
            let (returned, status, rng) = (&mut self.returned, &self.status, &mut self.rng);
            let mut gone = |h| discard_held(returned, status, h);
            for track in &mut self.tracks {
                // (The arrangement's notes were let go on the frame it took over, above.)
                track.session.advance(from, n, &tl, rng, &mut gone);
            }
        }

        // Reduced latency while anything monitors: no look-ahead delay on what's heard live.
        let monitoring = self.tracks.iter().any(Track::monitoring);
        self.master_chain(left, right, !monitoring, from + n as u64);
        // Resampling hears it next block.
        let rt = &mut self.routing;
        rt.keep_late(returns, Tap::PostMixer, left, right);
        (rt.last_from, rt.last_n, rt.last_rolled) = (from, n, rolling);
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
        // count-in it counts its own bars from zero. It clicks as late as the song comes out
        // (the plug-ins' delay compensation), so it lines up with what is heard.
        // Both go to the cue's pair when it has one (Live's Cue Out).
        let (left, right) = out_for(
            &mut self.ext,
            &mut self.ext_used,
            if self.metronome && self.playing || self.cue.playing() {
                self.cue_out
            } else {
                0
            },
            n,
            left,
            right,
        );
        if self.metronome && self.playing {
            let late = self.routing.latency as u64;
            let click = self.click;
            self.click = match (counting, self.tempo_map.as_deref()) {
                (true, _) => {
                    let t = self.count_in - self.counting;
                    dsp::metronome_late(&self.tempo.at_zero(), t, late, click, left, right)
                }
                (false, None) => dsp::metronome_late(&self.tempo, from, late, click, left, right),
                (false, Some(map)) => dsp::metronome_late(map, from, late, click, left, right),
            };
        } else {
            self.click = None;
        }

        // The cue bus (a preview), after the master and the click.
        if let Some(done) = self.cue.mix(left, right) {
            self.give_back(done);
        }
        self.status.cue.store(self.cue.playing(), Ordering::Relaxed);

        if rolling {
            self.position += n as u64;
        }
        if counting {
            self.counting -= n as u64;
        }
    }
}

/// What every track's code reads of one block (shared by the threads running it).
struct BlockCx<'a> {
    input: Input<'a>,
    /// Where the block starts in the interface's input.
    at: usize,
    n: usize,
    /// Where it starts on the timeline, and whether it rolls.
    from: u64,
    rolling: bool,
    transport: Transport,
    /// Frames a beat where the block starts.
    beat: f64,
    tl: clock::Timeline<'a>,
    /// The engine's clock at the block's start.
    clock: u64,
    /// The engine plays on an audio interface ([`Engine::set_interface`]).
    io_on: bool,
    nt: usize,
    returns: usize,
    status: &'a Status,
}

impl BlockCx<'_> {
    /// Where the block falls on the interface's clock, for its devices.
    fn io(&self) -> external::Io {
        external::Io::at(self.clock, self.io_on)
    }
}

/// One thread's working room for a track: its events and its sidechain keys.
struct Scratch {
    events: Vec<NoteEvent>,
    /// Room for sorting `events` without allocating (as long as its capacity).
    event_scratch: Vec<NoteEvent>,
    /// The MIDI effects' second buffer of events (the same capacity as `events`).
    fx_events: Vec<NoteEvent>,
    /// A track's sidechain keys while they are held back.
    key_buf: [[Vec<f32>; 2]; routing::SIDECHAINS],
}

impl Scratch {
    fn new(max_block: usize) -> Self {
        let buf = || [vec![0.0; max_block], vec![0.0; max_block]];
        Scratch {
            events: Vec::with_capacity(EVENTS),
            event_scratch: vec![NoteEvent::note(0, false, 0, 0.0); EVENTS],
            fx_events: Vec::with_capacity(EVENTS),
            key_buf: std::array::from_fn(|_| buf()),
        }
    }
}

/// A track's sound as it leaves the track (before its fader), and its sends' source.
struct LaneBuf {
    sound: [Vec<f32>; 2],
    send: [Vec<f32>; 2],
}

impl LaneBuf {
    fn new(max_block: usize) -> Self {
        let buf = || [vec![0.0; max_block], vec![0.0; max_block]];
        LaneBuf {
            sound: buf(),
            send: buf(),
        }
    }

    fn lane(&mut self) -> LaneMut<'_> {
        let [a, b] = &mut self.sound;
        let [c, d] = &mut self.send;
        LaneMut {
            sound: [&mut a[..], &mut b[..]],
            send: [&mut c[..], &mut d[..]],
        }
    }
}

/// Where [`render_track`] leaves a track's sound and its sends' source: its [`LaneBuf`], or a
/// slot of its ring when it is rendered ahead ([`ahead`]).
struct LaneMut<'a> {
    sound: [&'a mut [f32]; 2],
    send: [&'a mut [f32]; 2],
}

/// What [`render_track`] leaves for [`commit_track`].
#[derive(Debug, Clone, Copy)]
struct Pending {
    /// False: the track rested this block (its fader and sends are already where they go).
    run: bool,
    /// It made sound (or let out what it held back).
    sound: bool,
    target: [f32; 2],
    send_fader: [f32; 2],
    send_target: [f32; RETURNS],
    sending: bool,
    /// Its post-fader sends take its faded sound itself.
    from_dry: bool,
    post_sends: bool,
    /// One past its highest send in use.
    hi: usize,
}

impl Pending {
    const RESTED: Pending = Pending {
        run: false,
        sound: false,
        target: [0.0; 2],
        send_fader: [0.0; 2],
        send_target: [0.0; RETURNS],
        sending: false,
        from_dry: false,
        post_sends: false,
        hi: 0,
    };
}

/// The engine's per-track state as the workers reach it while a level runs.
struct Jobs {
    tracks: *mut Track,
    lanes: *mut LaneBuf,
    pending: *mut Pending,
    scratch: *mut Scratch,
    /// How many tracks (and lanes and pending slots) there are, and threads (scratches).
    all: usize,
    threads: usize,
}

// SAFETY: `run` is called for distinct tracks from distinct threads, each with its own scratch
// (see `Jobs::run`); a track and everything in it may move between threads (`Track: Send`).
unsafe impl Sync for Jobs {}
const _: () = {
    const fn sendable<T: Send>() {}
    sendable::<Track>();
};

impl Jobs {
    /// Runs track `ti` on thread `w`.
    ///
    /// # Safety
    /// While a level runs, each `ti` is passed once and each `w` is used by one thread.
    unsafe fn run(&self, cx: &BlockCx<'_>, rt: &RtView<'_>, ti: usize, w: usize) {
        assert!(ti < self.all && w < self.threads);
        // SAFETY: in bounds; no other thread touches this track, its lane, its slot or this
        // thread's scratch meanwhile (the caller's promise).
        unsafe {
            let track = &mut *self.tracks.add(ti);
            let b = &mut *self.lanes.add(ti);
            let s = &mut *self.scratch.add(w);
            *self.pending.add(ti) = render_track(cx, rt, track, ti, s, b.lane());
        }
    }

    /// Renders track `ti` ahead on thread `w` into `lane`, leaving in `slot` what its commit
    /// needs; then makes the fader step its commit makes, so its next block starts where the
    /// engine's would.
    ///
    /// # Safety
    /// As [`Jobs::run`]: no other thread touches this track or this thread's scratch.
    unsafe fn run_ahead(
        &self,
        cx: &BlockCx<'_>,
        rt: &RtView<'_>,
        ti: usize,
        w: usize,
        lane: LaneMut<'_>,
        slot: &mut ahead::Slot,
    ) {
        assert!(ti < self.all && w < self.threads);
        // SAFETY: as in `run`.
        let (track, s) = unsafe { (&mut *self.tracks.add(ti), &mut *self.scratch.add(w)) };
        // Where its commit ramps from (a block that runs leaves them as they were).
        let (current, fader, sends) = (track.current, track.fader_current, track.send_current);
        let p = render_track(cx, rt, track, ti, s, lane);
        *slot = ahead::Slot {
            p,
            current,
            fader,
            sends,
            pre: track.send_pre,
        };
        if p.run {
            track.current = p.target;
            track.fader_current = p.send_fader;
            track.send_current = p.send_target;
        }
    }
}

/// Runs one track (or return) for the block, up to where its sound leaves it: its clips,
/// instrument and input, its devices, its taps and its delay compensation, leaving its sound
/// (and its sends' source) in `b`. What it then adds to its group, the master and the returns
/// is [`commit_track`]'s, in the routing order, so the sums come out bit for bit the same
/// however the tracks of a level are spread over threads. Touches only this track, `b`, `w`
/// and this track's own parts of the routing (through `rt`), so the tracks of one routing
/// level can run side by side.
fn render_track(
    cx: &BlockCx<'_>,
    rt: &RtView<'_>,
    track: &mut Track,
    ti: usize,
    w: &mut Scratch,
    b: LaneMut<'_>,
) -> Pending {
    // The whole lane's time is its Performance Impact (cpu).
    let row = cx.status.cpu_at(ti);
    chain::timed(row, cpu::LANE, || render_lane(cx, rt, track, ti, w, b, row))
}

/// [`render_track`]'s work; `cpu` is the lane's row of CPU totals.
fn render_lane(
    cx: &BlockCx<'_>,
    rt: &RtView<'_>,
    track: &mut Track,
    ti: usize,
    w: &mut Scratch,
    mut b: LaneMut<'_>,
    cpu: Option<&[AtomicU64]>,
) -> Pending {
    let (n, from, rolling, beat, nt, returns) =
        (cx.n, cx.from, cx.rolling, cx.beat, cx.nt, cx.returns);
    let (transport, tl) = (cx.transport, cx.tl);
    let [sl, sr] = &mut b.sound;
    let (sl, sr) = (&mut sl[..n], &mut sr[..n]);
    let [sbl, sbr] = &mut b.send;
    let (sbl, sbr) = (&mut sbl[..n], &mut sbr[..n]);
    let ret = ti.checked_sub(nt);
    // Off (deactivated): heard nowhere, and skipped whole once its fader has ramped out.
    let off = !track.active;
    let dry_ok = !track.mute && !off && !track.sends_only && rt.solo_ok[ti];
    // A track hearing a return sends to none, so nothing feeds back.
    let hears_return = matches!(rt.from[ti], Some((Source::Lane(s), _)) if s >= nt);
    let send_ok = !track.mute && !off && rt.send_ok[ti] && !hears_return;
    let group = rt.children[ti] > 0 || ret.is_some();
    let fed = group && rt.fed[ti];
    let monitoring = track.monitoring();
    // A device sending to the interface every block (the CV set's levels) keeps it running.
    let always = !off && track.units.on && track.units.always();
    let ringing = track.instrument
        && (match (track.rack(), &track.player) {
            // A rack's live notes wait in `live` until its block plays them.
            (Some(slot), _) => {
                track.units.rack_ringing(slot, &track.chain_insts)
                    || (track.chain_player_count > 0
                        && track.chain_players.iter().flatten().any(|p| p.sounding()))
                    || !track.live.is_empty()
            }
            (None, Some(p)) => p.sounding(),
            (None, None) => track.builtin_active(),
        } || track.midifx.busy()
            || track.units.midi_busy());
    // A return's reverb and delay ring on after what was sent to it stops.
    let tail = match ret {
        Some(_) => {
            track.idle = if fed {
                0
            } else {
                track.idle.saturating_add(n as u64)
            };
            track.fx_ringing(beat, n)
        }
        None => false,
    };
    // A device hearing the interface's inputs (an External Audio Effect) plays them like a
    // monitored input: whenever its track is heard, rolling or not.
    let live_fx = cx.io_on
        && ((track.units.on && track.units.live_only())
            || (track.instrument
                && track.player.is_none()
                && track.rack().is_none()
                && track.inst.live_only()));
    // A return is always there to be heard; a track while it plays or sounds.
    let active = ret.is_some() || rolling || monitoring || ringing || fed || live_fx || always;
    // Automation, read where the block ends: the ramps below run from its value at the
    // block's start, so a straight line is followed exactly.
    let end = from + n as u64;
    // A session clip's envelopes, while it plays, in place of the track's (Live's
    // clip envelopes): read round their loop. A return's envelope clips (Live 13's) too.
    let slot_env = if rolling {
        track.session.envelopes(end, &tl)
    } else {
        None
    };
    let auto = |i: usize| {
        let p = match i {
            0 => Param::Gain,
            1 => Param::Pan,
            s => Param::Send(s - 2),
        };
        slot_env
            .and_then(|(e, pos)| e.value(p, pos))
            .or_else(|| track.auto[i].as_ref().and_then(|e| e.at(end)))
    };
    let gain = auto(0).map_or(track.gain, |g| g.max(0.0)) * rt.crossfade(ti);
    let pan = auto(1).map_or(track.pan, |p| p.clamp(-1.0, 1.0));
    // An audio clip's own volume and pan, on the track's fader.
    let (clip_gain, clip_pan) = slot_env.map_or((1.0, 0.0), |(e, pos)| e.clip_at(pos));
    let fader = if active && (dry_ok || send_ok) {
        let [l, r] = pan_gains(gain * clip_gain, pan);
        let [bl, br] = dsp::balance(clip_pan);
        [l * bl, r * br]
    } else {
        [0.0, 0.0]
    };
    let mut slot_devices = [(params::DeviceParam::EqCut, 0.0); session::SLOT_ENV_PARAMS];
    let mut slot_units = [(0u16, 0u16, 0.0f32); session::SLOT_ENV_PARAMS];
    let (slot_fixed, slot_device_count) = slot_env.map_or((0, 0), |(e, pos)| {
        if e.moves_devices() {
            let (f, u) = e.devices_at(pos, &mut slot_devices, &mut slot_units);
            (f, f + u)
        } else {
            (0, 0)
        }
    });
    let target = if dry_ok { fader } else { [0.0, 0.0] };
    let send_fader = if send_ok { fader } else { [0.0, 0.0] };
    let hi = track.send_hi.min(returns);
    let mut send_target = [0.0; RETURNS];
    let mut sending = false;
    if send_ok && active {
        // A return sends only to later returns.
        for s in ret.map_or(0, |r| r + 1)..hi {
            let v = auto(2 + s).map_or(track.sends[s], |a| a.max(0.0));
            send_target[s] = v;
            sending |= v != 0.0;
        }
    }
    sending |= track.send_current[..hi].iter().any(|&v| v != 0.0);
    // A return nothing reaches, with no tail, no plug-ins and nothing held back, rests
    // at once, its fader and sends where they will start from when it next sounds.
    if ret.is_some()
        && !off
        && !fed
        && !tail
        && !track.pdc.ringing()
        && !track.inserts.iter().any(Option::is_some)
    {
        track.current = target;
        track.fader_current = send_fader;
        track.send_current = send_target;
        return Pending::RESTED;
    }
    // Device and plug-in automation, out of line: most tracks have none.
    // A slot's envelopes on devices count as automation; when they stop, the devices go
    // back to what they were.
    if slot_device_count > 0 || track.slot_devices {
        if track.units.on {
            track.units.touch();
        } else {
            track.devices_dirty = true;
        }
        track.slot_devices = slot_device_count > 0;
    }
    if track.device_autos > 0
        || track.devices_dirty
        || track.plugin_auto_count > 0
        || track.units.moving()
    {
        track.automate_devices(
            from,
            n,
            &slot_devices[..slot_fixed],
            &slot_units[..slot_device_count - slot_fixed],
        );
    }
    // What automation, macros or the page changed of its instruments' parameters.
    track.apply_inst_params();
    // A track that keys another before its fader still runs while muted or soloed away.
    // So does one whose MIDI another track plays.
    let pre_keying = !off
        && (rt.heard_before_fader(ti) || rt.midi_heard[ti] > 0)
        && (rolling || monitoring || ringing || fed);
    let inserts = if track.units.on {
        track.units.has_inserts() && track.inserts.iter().any(Option::is_some)
    } else {
        track.chain.has(devices::Device::Plugins) && track.inserts.iter().any(Option::is_some)
    };
    let holding = track.pdc.ringing() || track.send_delay.ringing() || track.delay.ringing();
    let resting = match ret {
        // Off: once its fader and sends have ramped out.
        _ if off => track.current == [0.0, 0.0] && !sending,
        // A return with nothing coming in, no tail and no plug-ins has nothing to make.
        Some(_) => !fed && !tail && !inserts && !holding,
        None => track.current == [0.0, 0.0] && target == [0.0, 0.0] && !sending,
    };
    if resting && !pre_keying && !always {
        track.current = target;
        track.fader_current = send_fader;
        track.send_current = send_target;
        // Its held-back tail is not to be heard later, nor its history read when a
        // delay grows.
        track.pdc.forget();
        track.send_delay.forget();
        track.delay.forget();
        if track.instrument {
            track.skip_notes(rolling, from, n, cx.clock);
        }
        if off && track.wind == rings::WIND_OUT {
            // Its voices were let go of when it went off; any a note started since too.
            track.builtin_release_all();
        }
        if off || !track.instrument {
            track.wind_out(sl, sr);
        }
        return Pending::RESTED;
    }
    // An instrument switched off: its let-go voices ring out unheard, then stop being run.
    if !track.instrument && track.wind > 0 {
        track.wind_out(sl, sr);
    }
    sl.fill(0.0);
    sr.fill(0.0);
    let mut any = false;
    // Clips sound while playing, and for the one block a stopped track ramps out in.
    if ret.is_none() && (rolling || !monitoring) {
        if !track.session.active {
            // Up to the frame the session takes over, if it does this block.
            let upto = if rolling {
                track.session.switch(from, n)
            } else {
                None
            };
            let upto = upto.unwrap_or(n);
            for c in &mut track.clips {
                any |= c.mix(&tl, from, &mut sl[..upto], &mut sr[..upto]);
            }
        }
        if rolling && track.session.busy(from, n) {
            any |= track.session.mix(from, sl, sr, &tl);
        }
        any |= track.declick.run(cx.clock, sl, sr);
    }
    if track.instrument {
        let events = &mut w.events;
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
            // After a jump, the lanes of the clips under the playhead send where they
            // stand first.
            if std::mem::take(&mut track.chase) {
                for c in &track.midi {
                    let at = match &c.base {
                        Some(b) => clock::remap(&tl, &b.timeline(), from),
                        None => from,
                    };
                    chase_controls(&c.clip, at, events);
                }
            }
            for c in &track.midi {
                let ok = match &c.base {
                    None => note_events(&c.clip, from, upto, events),
                    Some(b) => note_events_based(&c.clip, &b.timeline(), &tl, from, upto, events),
                };
                if !ok {
                    cx.status.refused.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        if rolling && track.session.busy(from, n) && !track.session.notes(from, n, events, &tl) {
            cx.status.refused.fetch_add(1, Ordering::Relaxed);
        }
        // Live notes land at the block's start, before the timeline's.
        for e in track.live.drain(..) {
            if events.len() < EVENTS {
                events.push(e);
            }
        }
        // Timed live notes due in this block, on their frames (late ones at its start).
        if !track.timed.is_empty() {
            let clock = cx.clock;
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
        // MIDI from other tracks (MIDI From, their MIDI To), while it listens.
        rt.take_midi(ti, monitoring, events);
        // In time order; at the same frame a note ends before one starts. Otherwise in the
        // order they came, so a controller's later step at a frame wins (a stable sort:
        // the unstable one could swap a chased value with the step on the same frame). A
        // note's own expression comes after the note starts, so it reaches the note's voice.
        dsp::sort_stable_by_key(events, &mut w.event_scratch, |e| {
            (e.at, e.on as u8 + 2 * mpe::per_note(e.kind) as u8)
        });
        // The MIDI effects change them before the instrument hears them.
        if track.midi_active() {
            let clock = midifx::FxClock {
                clock: cx.clock,
                quarters: if rolling {
                    transport.quarters()
                } else {
                    cx.clock as f64 / beat
                },
                beat,
                rolling,
                frames: n,
            };
            if track.units.on {
                track
                    .units
                    .midi(events, &mut w.fx_events, &mut w.event_scratch, &clock);
            } else {
                track
                    .midifx
                    .process(events, &mut w.fx_events, &mut w.event_scratch, &clock);
            }
        }
        // What it plays, for the tracks that hear its MIDI; with a MIDI To, its own
        // instrument hears none of it.
        rt.give_midi(ti, events);
        if rt.midi_to[ti].is_some() {
            events.clear();
        }
        // The instrument's time, for its card (cpu::INSTRUMENT).
        let inst_from = cpu.map_or(0, |_| cpu::now());
        if let Some(slot) = track.rack() {
            let (made, hits) = track.play_rack(
                slot,
                &transport,
                beat,
                events,
                takeover,
                sl,
                sr,
                cpu,
                cx.io(),
            );
            any |= made;
            if hits != 0 {
                cx.status.track_pads[ti].fetch_or(hits, Ordering::Relaxed);
            }
        } else if let Some(p) = &mut track.player {
            if takeover.is_some() {
                p.release_all(); // at the block's start: a plug-in takes no frame for it
            }
            p.process(&transport, events, sl, sr);
            // Its extra outputs, to the tracks whose Audio From hears them (W1).
            rt.give_outs(ti, &**p, n);
            any = true;
        }
        let mut pos = 0;
        if track.player.is_none() && track.rack().is_none() {
            track.inst.block(cx.io());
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
                track.builtin_event(e);
            }
            if let Some(c) = cut {
                if c > pos {
                    any |= track.builtin_process(&mut sl[pos..c], &mut sr[pos..c]);
                    pos = c;
                }
                track.builtin_release_all();
            }
            any |= track.builtin_process(&mut sl[pos..], &mut sr[pos..]);
            if track.inst.kind == sampler::Kind::Drums {
                let hits = track.inst.drums.take_hits();
                if hits != 0 {
                    cx.status.track_pads[ti].fetch_or(hits, Ordering::Relaxed);
                }
            }
        }
        if let Some(total) = cpu.and_then(|r| r.get(cpu::INSTRUMENT)) {
            cpu::add(total, cpu::now().wrapping_sub(inst_from));
        }
    }
    // Audio devices that follow notes (Auto Shift's MIDI sidechain) hear the track's notes: an
    // instrument track's own (after its MIDI effects), an audio track's from its MIDI From.
    if track.units.on && track.units.hears_notes() {
        if !track.instrument {
            w.events.clear();
            rt.take_midi(ti, true, &mut w.events);
        }
        track.units.notes(&w.events);
    }
    if monitoring && track.routed {
        // Audio From; resampling (the master) is recorded, not played on.
        let master = matches!(rt.from[ti], Some((Source::Master, _)));
        if let (false, Some(((l, r), _))) = (master, rt.source(ti, n)) {
            dsp::add(l, sl);
            dsp::add(r, sr);
            any = true;
        }
    } else if monitoring {
        if let Some((l, r)) = track
            .input
            .and_then(|i| Engine::track_input(&cx.input, i, cx.at, n))
        {
            dsp::add(l, sl);
            dsp::add(r, sr);
            any = true;
        }
    }
    // A group plays what its tracks sent it, a return what was sent to it.
    if fed {
        let (bl, br) = rt.bus_mut(ti, n);
        dsp::add(bl, sl);
        dsp::add(br, sr);
        any = true;
    }
    // Effects keep running while the track is heard, so their tails ring out.
    any |= inserts || tail || live_fx || always;
    // A track's reverb, delay and modulation ring on for their tails, then stop (a
    // return's are `tail`).
    let fx_on = if track.units.on {
        track.units.any_on()
    } else {
        track.fx_on != 0
    };
    if ret.is_none() && (fx_on || track.fx_tail != 0) {
        track.fx_tail = if any && fx_on {
            if track.units.on {
                track.units.tail(beat)
            } else {
                track.fx.tail(&track.chain, beat)
            }
        } else {
            track.fx_tail.saturating_sub(n as u64)
        };
        any |= track.fx_tail > 0;
    }
    // What it holds back for delay compensation still comes out after its sound stops.
    let flushing = !any && holding;
    if !(any || flushing) {
        // Silence goes by unwritten: what its delays hold from before is no longer what came
        // just before, so a delay that grows (a plug-in's latency changing) must not read it.
        track.pdc.forget();
        track.send_delay.forget();
        track.delay.forget();
        return Pending {
            run: true,
            sound: false,
            target,
            send_fader,
            send_target,
            sending,
            from_dry: false,
            post_sends: false,
            hi,
        };
    }
    if any {
        // A sidechain hears its source's sound this block (silence if it made
        // none), held back to line up with what this track hears.
        // Several sources of one key are summed.
        if rt.wants(ti, Tap::PreFx) {
            rt.set_tap(ti, sl, sr, Tap::PreFx);
            rt.keep_late_tap(ti, n, Tap::PreFx);
        }
        let (keys, taps, kd) = (rt.keys[ti], rt.key_tap[ti], rt.kdelay[ti]);
        let mut key = [None; routing::SIDECHAINS];
        for (d, (kb, delay)) in w
            .key_buf
            .iter_mut()
            .zip(track.key_delay.iter_mut())
            .enumerate()
        {
            let slots = d * routing::KEY_SOURCES..(d + 1) * routing::KEY_SOURCES;
            let mut heard = slots
                .filter_map(|k| keys[k].map(|s| rt.tap(s, n, taps[k])))
                .peekable();
            let Some(first) = heard.next() else { continue };
            key[d] = Some(if kd[d] == 0 && heard.peek().is_none() {
                first
            } else {
                let [kl, kr] = kb;
                kl[..n].copy_from_slice(first.0);
                kr[..n].copy_from_slice(first.1);
                for (l, r) in heard {
                    dsp::add(l, &mut kl[..n]);
                    dsp::add(r, &mut kr[..n]);
                }
                if kd[d] > 0 {
                    delay.process(&mut kl[..n], &mut kr[..n], true);
                }
                (&kl[..n], &kr[..n])
            });
        }
        track.run_chain(&transport, beat, sl, sr, key, cpu, cx.io());
        // 0.0 - x, not -x: a negative zero would win fetch_max on its bits.
        raise_peak(&cx.status.track_reduction[ti], 0.0 - track.comp.reduction);
    }
    // Taps for the tracks it keys: after its devices, before its compensation
    // delay, so they reach the keyed tracks on time.
    if rt.wants(ti, Tap::PostFx) {
        rt.set_tap(ti, sl, sr, Tap::PostFx);
        rt.keep_late_tap(ti, n, Tap::PostFx);
    }
    if rt.wants(ti, Tap::PostMixer) {
        let (kl, kr) = rt.tap_mut(ti, n, Tap::PostMixer);
        kl.copy_from_slice(sl);
        kr.copy_from_slice(sr);
        dsp::ramp_pair_in_place(kl, kr, track.current, target);
        rt.keep_late_tap(ti, n, Tap::PostMixer);
    }
    // Track Delay: its output and its sends heard later (after the taps, which key other
    // tracks from its sound as it is made).
    track.delay.process(sl, sr, any);
    // Sends: a return's go to later returns; a track's wait to meet every other
    // track's at the returns, which is often just what its own compensation does.
    let split = sending && (ret.is_some() || rt.sdelay[ti] != rt.comp[ti]);
    if split {
        sbl.copy_from_slice(sl);
        sbr.copy_from_slice(sr);
        if ret.is_none() {
            track.send_delay.process(sbl, sbr, any);
        }
    }
    track.pdc.process(sl, sr, any);
    let used = |s: usize| track.send_current[s] != 0.0 || send_target[s] != 0.0;
    let pre_sends = sending && (0..hi).any(|s| track.send_pre[s] && used(s));
    let post_sends = sending && (0..hi).any(|s| !track.send_pre[s] && used(s));
    let same_fader = target == send_fader && track.current == track.fader_current;
    let copied = sending && !split && (pre_sends || !same_fader);
    if copied {
        sbl.copy_from_slice(sl);
        sbr.copy_from_slice(sr);
    }
    // Post-fader sends straight from its faded sound, when that is what they need.
    let from_dry = sending && !split && !copied;
    // Where it goes: its group's bus, or the master.
    Pending {
        run: true,
        sound: true,
        target,
        send_fader,
        send_target,
        sending,
        from_dry,
        post_sends,
        hi,
    }
}

/// Adds what [`render_track`] left of track `ti` to its group's bus or the master, its stem
/// (an export's taps) and its sends, then keeps its fader and sends for the next block. Run
/// in the routing order, on the audio thread.
/// Where a track that feeds the master plays its block of `n` frames: the main out, or the
/// interface's pair `pair` (1..=[`EXT_PAIRS`]; cleared on its first use in the block, and
/// marked in `used`).
fn out_for<'a>(
    ext: &'a mut [[Vec<f32>; 2]],
    used: &mut u16,
    pair: u8,
    n: usize,
    left: &'a mut [f32],
    right: &'a mut [f32],
) -> (&'a mut [f32], &'a mut [f32]) {
    let Some(k) = (pair as usize).checked_sub(1).filter(|&k| k < ext.len()) else {
        return (left, right);
    };
    let [l, r] = &mut ext[k];
    let n = n.min(l.len());
    if *used & (1 << k) == 0 {
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        *used |= 1 << k;
    }
    (&mut l[..n], &mut r[..n])
}

#[allow(clippy::too_many_arguments)]
fn commit_track(
    cx: &BlockCx<'_>,
    rt: &mut Routing,
    track: &mut Track,
    ti: usize,
    p: &Pending,
    b: &mut LaneBuf,
    post: &mut [Vec<f32>; 2],
    key: &mut [Vec<f32>; 2],
    taps: Option<&mut Taps>,
    left: &mut [f32],
    right: &mut [f32],
) {
    if !p.run {
        return;
    }
    let [sl, sr] = &mut b.sound;
    let [sbl, sbr] = &b.send;
    let ramps = (track.current, track.fader_current);
    let peak = commit_sound(
        cx,
        rt,
        ti,
        p,
        ramps,
        (&track.send_current, &track.send_pre),
        &mut track.ret_in,
        [&mut sl[..], &mut sr[..]],
        [&sbl[..], &sbr[..]],
        post,
        key,
        taps,
        left,
        right,
    );
    track.current = p.target;
    track.fader_current = p.send_fader;
    track.send_current = p.send_target;
    raise_peak(&cx.status.track_peaks[ti], peak.0);
    add_power(&cx.status.track_power[ti], peak.1);
}

/// Commits a block of track `ti` rendered ahead ([`ahead`]): as [`commit_track`], ramping from
/// where its faders and sends were when the block was rendered (the track has already moved
/// on).
#[allow(clippy::too_many_arguments)]
fn commit_ahead(
    cx: &BlockCx<'_>,
    rt: &mut Routing,
    ti: usize,
    slot: &ahead::Slot,
    lane: LaneMut<'_>,
    post: &mut [Vec<f32>; 2],
    key: &mut [Vec<f32>; 2],
    taps: Option<&mut Taps>,
    left: &mut [f32],
    right: &mut [f32],
) {
    if !slot.p.run {
        return;
    }
    let LaneMut {
        sound: [sl, sr],
        send: [sbl, sbr],
    } = lane;
    let peak = commit_sound(
        cx,
        rt,
        ti,
        &slot.p,
        (slot.current, slot.fader),
        (&slot.sends, &slot.pre),
        &mut None,
        [sl, sr],
        [&*sbl, &*sbr],
        post,
        key,
        taps,
        left,
        right,
    );
    raise_peak(&cx.status.track_peaks[ti], peak.0);
    add_power(&cx.status.track_power[ti], peak.1);
}

/// [`commit_track`]'s sums, ramping from `current` and `fader` (the track's fader where the
/// block starts, for its sound and for its sends) and `sends` (each send's level, `pre`
/// before the fader). Its peak and power (N7f: the sum of its frames' mean squares). (Inlined into both: a call of fourteen arguments costs every
/// track every block.)
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn commit_sound(
    cx: &BlockCx<'_>,
    rt: &mut Routing,
    ti: usize,
    p: &Pending,
    (current, fader): ([f32; 2], [f32; 2]),
    (sends, pre): (&[f32; RETURNS], &[bool; RETURNS]),
    ret_in: &mut Option<Box<ReturnIn>>,
    sound: [&mut [f32]; 2],
    send: [&[f32]; 2],
    post: &mut [Vec<f32>; 2],
    key: &mut [Vec<f32>; 2],
    taps: Option<&mut Taps>,
    left: &mut [f32],
    right: &mut [f32],
) -> (f32, f32) {
    let (n, at, nt) = (cx.n, cx.at, cx.nt);
    let ret = ti.checked_sub(nt);
    let Pending {
        target,
        send_fader,
        send_target,
        sending,
        from_dry,
        post_sends,
        hi,
        ..
    } = *p;
    if p.sound {
        let [sl, sr] = sound;
        let (sl, sr) = (&mut sl[..n], &mut sr[..n]);
        let [sbl, sbr] = send;
        let (sbl, sbr) = (&sbl[..n], &sbr[..n]);
        let [pbl, pbr] = post;
        let (pbl, pbr) = (&mut pbl[..n], &mut pbr[..n]);
        let peak = match rt.outputs[ti] {
            Some(g) if from_dry => {
                let p = dsp::ramp_pair_in_place_power(sl, sr, current, target);
                let (bl, br) = rt.feed(g, n);
                dsp::add(sl, bl);
                dsp::add(sr, br);
                p
            }
            Some(g) => {
                let (bl, br) = rt.feed(g, n);
                dsp::apply_ramp_add_power(sl, sr, current, target, bl, br)
            }
            None if from_dry => {
                let p = dsp::ramp_pair_in_place_power(sl, sr, current, target);
                dsp::add(sl, left);
                dsp::add(sr, right);
                p
            }
            None => dsp::apply_ramp_add_power(sl, sr, current, target, left, right),
        };
        // A stem: what it just sent on, after its fader.
        if let Some((taps, k)) = taps.and_then(|t| t.of(ti).map(|k| (t, k))) {
            let (tl, tr) = taps.block_mut(k, at, n);
            let m = tl.len();
            tl.copy_from_slice(&sl[..m]);
            tr.copy_from_slice(&sr[..m]);
            if !from_dry {
                dsp::ramp_pair_in_place(tl, tr, current, target);
            }
        }
        if post_sends && !from_dry {
            pbl.copy_from_slice(sbl);
            pbr.copy_from_slice(sbr);
            dsp::ramp_pair_in_place(pbl, pbr, fader, send_fader);
        }
        for s in 0..hi {
            if !sending {
                break;
            }
            let (a, b) = (sends[s], send_target[s]);
            if a == 0.0 && b == 0.0 {
                continue;
            }
            let (srl, srr): (&[f32], &[f32]) = if pre[s] {
                (sbl, sbr)
            } else if from_dry {
                (sl, sr)
            } else {
                (pbl, pbr)
            };
            let delayed = match (ret, &mut *ret_in) {
                (Some(r), Some(fx)) if rt.pair[r][s] > 0 => Some(&mut fx.pair[s]),
                _ => None,
            };
            match delayed {
                Some(delay) => {
                    // A return's send waits to meet the later return's input.
                    let [kl, kr] = key;
                    let (kl, kr) = (&mut kl[..n], &mut kr[..n]);
                    kl.fill(0.0);
                    kr.fill(0.0);
                    dsp::apply_ramp_add(srl, srr, [a, a], [b, b], kl, kr);
                    delay.process(kl, kr, true);
                    let (bl, br) = rt.feed(nt + s, n);
                    dsp::add(kl, bl);
                    dsp::add(kr, br);
                }
                None => {
                    let (bl, br) = rt.feed(nt + s, n);
                    dsp::apply_ramp_add(srl, srr, [a, a], [b, b], bl, br);
                }
            }
        }
        peak
    } else {
        (0.0, 0.0)
    }
}

/// Audio From: an armed track records what it hears (a track's tap from this block, a
/// return's or the master's from the last), before its level runs. In the routing order.
fn record_routed(
    cx: &BlockCx<'_>,
    rt: &Routing,
    track: &Track,
    ti: usize,
    ring: (&mut rtrb::Producer<f32>, &mut rtrb::Producer<RecordChunk>),
    punch: (Option<u64>, Option<u64>),
) {
    let (n, from, nt) = (cx.n, cx.from, cx.nt);
    // Audio From: an armed track records what it hears, muted or not; a return's or
    // the master's from the last block, placed there.
    if track.arm && track.routed {
        let late = rt.from[ti].is_some_and(|(s, _)| !matches!(s, Source::Lane(x) if x < nt));
        let start = if late {
            rt.last_rolled.then_some(rt.last_from)
        } else {
            Some(from)
        };
        let m = if late { rt.last_n.min(n) } else { n };
        if let (Some(start), Some(((l, r), _))) = (start, rt.source(ti, m)) {
            let start = start.saturating_sub(rt.source_lateness(ti) as u64);
            let ring = (ring.0, ring.1, cx.status);
            record_block(ring, ti, start, l, r, punch, true);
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
/// A note or controller played live ([`Command::NoteOn`], [`Command::NoteOff`],
/// [`Command::Control`], [`Command::Played`]) on track `t`: false if refused. A note-on is
/// heard only on a track that is listening (armed, or monitoring In); a note-off always, so
/// none hangs; a controller as [`hears_control`] says.
fn play_live(t: Option<&mut Track>, e: NoteEvent, status: &Status) -> bool {
    let Some(t) = t.filter(|t| t.instrument) else {
        return false;
    };
    let e = if e.is_note() {
        if e.on && e.pitch >= 128 {
            return false;
        }
        if e.on && !t.monitoring() {
            return true;
        }
        e
    } else {
        if e.pitch >= 128 {
            return false;
        }
        let e = NoteEvent {
            velocity: e.kind.clamp(e.velocity),
            ..e
        };
        if !hears_control(t.monitoring(), e.kind, e.pitch, e.velocity) {
            return true;
        }
        e
    };
    if t.queued() {
        live_event(&mut t.live, NoteEvent { at: 0, ..e }, status);
    } else {
        t.builtin_event(&e);
    }
    true
}

fn live_note(live: &mut Vec<NoteEvent>, pitch: u8, on: bool, velocity: f32, status: &Status) {
    live_event(live, NoteEvent::note(0, on, pitch, velocity), status);
}

fn live_event(live: &mut Vec<NoteEvent>, e: NoteEvent, status: &Status) {
    if live.len() < LIVE {
        live.push(e);
    } else {
        status.refused.fetch_add(1, Ordering::Relaxed);
    }
}

/// Whether a track hears a live controller: when it is listening, as with notes; the sustain
/// pedal coming up (and a reset) always, so no note hangs.
fn hears_control(monitoring: bool, kind: EventKind, number: u8, value: f32) -> bool {
    monitoring || (kind == EventKind::Cc && ((number == 64 && value < 0.5) || number == 121))
}

/// The most distinct controllers a jump sends again per clip, and how far back it looks.
const CHASE: usize = 16;
const CHASE_SCAN: usize = 2048;

/// Where each controller lane of `clip` stands at timeline frame `from` (inside the clip),
/// as events at the block's start: the last step before it of each.
fn chase_controls(clip: &MidiClip, from: u64, events: &mut Vec<NoteEvent>) {
    let all = clip.notes.controls();
    if all.is_empty() || from <= clip.start || from >= clip.start + clip.len {
        return;
    }
    let upto = all.partition_point(|c| clip.start + c.at < from);
    let mut seen = [(EventKind::Note, 0u8); CHASE];
    let mut count = 0;
    for c in all[..upto].iter().rev().take(CHASE_SCAN) {
        // A note's own expression belongs to that note, not to the ones starting now.
        if mpe::per_note(c.kind) || seen[..count].contains(&(c.kind, c.number)) {
            continue;
        }
        if events.len() == events.capacity() {
            return;
        }
        seen[count] = (c.kind, c.number);
        count += 1;
        events.push(NoteEvent::control(0, c.kind, c.number, c.value));
        if count == CHASE {
            return;
        }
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

/// [`note_events`] for a clip whose frames were worked out under `old`, heard under `new`.
fn note_events_based(
    clip: &MidiClip,
    old: &clock::Timeline,
    new: &clock::Timeline,
    from: u64,
    n: usize,
    events: &mut Vec<NoteEvent>,
) -> bool {
    let at = |r: u64| clock::remap(old, new, clip.start + r);
    let rel = |f: u64| clock::keep_beat(new, old, f as f64) - clip.start as f64;
    let to = from + n as u64;
    note_events_remapped(
        &clip.notes,
        clip.start,
        at,
        rel,
        at(clip.len),
        from,
        from,
        from,
        to,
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
    for (k, note) in all[first..].iter().enumerate() {
        let on = start + note.start;
        if on >= end || on >= to {
            break; // sorted by start: nothing later can start or end in this block
        }
        let Some(velocity) = notes.velocity_of(first + k, start) else {
            continue; // its chance skipped it this pass: neither on nor off
        };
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
                events.push(NoteEvent::note(
                    (t - block) as u32,
                    is_on,
                    note.pitch,
                    velocity,
                ));
            }
        }
    }
    // The controller lanes' steps in the block, inside the clip.
    let controls = notes.controls();
    let (lo, hi) = (from.max(start), to.min(end));
    if !controls.is_empty() && lo < hi {
        let first = controls.partition_point(|c| start + c.at < lo);
        for c in &controls[first..] {
            let t = start + c.at;
            if t >= hi {
                break;
            }
            if events.len() == events.capacity() {
                return false;
            }
            events.push(NoteEvent::control(
                (t - block) as u32,
                c.kind,
                c.number,
                c.value,
            ));
        }
    }
    true
}

/// [`note_events_at`] for notes whose frames were worked out under another tempo than the
/// one playing now (the tempo changed and the page has not sent them again): `at` turns a
/// frame of theirs (from where they are placed) into a timeline frame now, `rel` the other
/// way (fractional). Both keep the beat, so a note that sounds when the tempo changes ends on
/// its beat, and none sounds twice or not at all. Notes end at `end` (a timeline frame now).
/// A note never ends before it starts, however short the new tempo makes it. `place` is where
/// they were placed (their chances roll from it, so a tempo change can't re-roll a sounding note).
#[allow(clippy::too_many_arguments)]
pub(crate) fn note_events_remapped(
    notes: &Notes,
    place: u64,
    at: impl Fn(u64) -> u64,
    rel: impl Fn(u64) -> f64,
    end: u64,
    block: u64,
    since: u64,
    from: u64,
    to: u64,
    events: &mut Vec<NoteEvent>,
) -> bool {
    let since = since.min(from);
    let start = at(0);
    if start >= to || end < from {
        return true;
    }
    // Their frames that can land in [since, to), with a frame to spare each side for rounding.
    let lo = rel(since.saturating_sub(1)).floor() - 1.0;
    let hi = rel(to + 1).ceil() + 1.0;
    let lo_frame = if lo > 0.0 { lo as u64 } else { 0 };
    let all = notes.as_slice();
    let first = all.partition_point(|n| n.start < lo_frame.saturating_sub(notes.longest));
    for (k, note) in all[first..].iter().enumerate() {
        if note.start as f64 > hi {
            break;
        }
        let on = at(note.start);
        if on >= end || on >= to {
            break;
        }
        // Placed where the tempo change can't move it: the arrangement's clip rolls the same
        // way as [`note_events_at`] with its start, whatever the tempo did.
        let Some(velocity) = notes.velocity_of(first + k, place) else {
            continue;
        };
        let off = at(note.start + note.len).max(on + 1).min(end);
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
                events.push(NoteEvent::note(
                    (t - block) as u32,
                    is_on,
                    note.pitch,
                    velocity,
                ));
            }
        }
    }
    let controls = notes.controls();
    let (lo_t, hi_t) = (from.max(start), to.min(end));
    if !controls.is_empty() && lo_t < hi_t {
        let first = controls.partition_point(|c| (c.at as f64) < lo);
        for c in &controls[first..] {
            if c.at as f64 > hi {
                break;
            }
            let t = at(c.at);
            if t < lo_t || t >= hi_t {
                continue;
            }
            if events.len() == events.capacity() {
                return false;
            }
            events.push(NoteEvent::control(
                (t - block) as u32,
                c.kind,
                c.number,
                c.value,
            ));
        }
    }
    true
}

#[cfg(test)]
mod tests;

impl Drop for Engine {
    fn drop(&mut self) {
        // The workers may still be rendering a block ahead into the engine's tracks.
        self.ahead_settle();
    }
}

/// Where track `ti`'s block `head`, rendered ahead, is: its ring's slot, or (`copied`, cut or
/// padded to another length) its lane; and what its commit needs.
fn ahead_lane<'a>(
    batch: &'a mut ahead::AheadBatch,
    lanes: &'a mut [LaneBuf],
    ti: usize,
    head: u64,
    copied: bool,
) -> (LaneMut<'a>, ahead::Slot) {
    if copied {
        let slot = batch.slot(ti, head).1;
        (lanes[ti].lane(), slot)
    } else {
        batch.slot(ti, head)
    }
}

/// Whether every track must run on the thread that calls the engine: in the browser (wasm),
/// where Pure Data lives on the page's audio thread alone (`app/web/lite/pd-bridge.js`), while
/// a patch is loaded. The threads build then plays on that thread as the plain one does: no
/// tracks side by side, none ahead, no rack's chains spread. On the desktop Pd runs anywhere.
#[inline]
fn pd_on_caller() -> bool {
    cfg!(target_arch = "wasm32") && ripple_pd::loaded() > 0
}

/// Whether track `ti` can be rendered ahead: nothing live reaches it and nothing reads it while
/// it runs (see [`ahead`]).
fn ahead_eligible(t: &Track, rt: &Routing, ti: usize) -> bool {
    // Something to play: a track with neither clips nor an instrument costs next to nothing.
    // An inactive track is skipped whole (a job for it would only cost the hand-off).
    (!t.clips.is_empty() || !t.midi.is_empty() || t.instrument)
        && t.active
        && !t.monitoring()
        && t.session.idle()
        && t.live.is_empty()
        && t.timed.is_empty()
        && rt.children[ti] == 0
        && rt.from[ti].is_none()
        && rt.midi_heard[ti] == 0
        && rt.midi_to[ti].is_none()
        && rt.midi_from[ti].is_none()
        && rt.midi_ins[ti].iter().all(Option::is_none)
        && rt.keys[ti].iter().all(Option::is_none)
        && rt.heard[ti].iter().all(|&h| h == 0)
        && rt.plug_heard[ti] == 0
        && !t
            .inserts
            .iter()
            .chain(std::iter::once(&t.player))
            .chain(t.chain_players.iter())
            .flatten()
            .any(|p| p.live_only())
    // (And no device hearing the interface's inputs: `ahead_launch` asks that on an interface.)
}
