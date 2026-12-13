//! Ripple's engine for the browser: a plain WebAssembly module with C-style exports, loaded
//! inside an AudioWorklet (see `app/web/engine-worklet.js`). No JavaScript glue is generated, so
//! the worklet can instantiate it directly.
//!
//! The worklet is single-threaded, so the controller and the engine live side by side here and
//! `rl_process` frees returned audio after each block (outside the engine's own `process`).
//!
//! Audio goes in through staging buffers: `rl_sample_new(frames)` returns an id, JavaScript writes
//! the left and right channels at `rl_sample_ptr(id, 0|1)`, then `rl_sample_commit(id)` makes it
//! usable by clips.

mod routing;
// ---- Patch devices: Pure Data in a module of its own (pd.rs) ----
mod pd;
// ---- end of the Pd block ----

use ripple_engine::devices::{
    Chain, Curve, Device, GateSettings, SaturatorSettings, UtilitySettings, DEVICES,
};
use ripple_engine::effects::{Effect, EFFECT_FLOATS};
use ripple_engine::fx::{CompSettings, EqSettings};
use ripple_engine::master::LimiterSettings;
use ripple_engine::midifx::{MidiFxSettings, MIDIFX_FLOATS};
use ripple_engine::odds::{unpack as unpack_odds, Odds};
use ripple_engine::sampler::{FilterKind, Kind, PadSettings, SamplerSettings, ZoneSettings};
use ripple_engine::session::{SlotEnv, SLOT_ENV_PARAMS};
use ripple_engine::synth::{Adsr, SynthSettings, Wave};
use ripple_engine::wavetable::{Wavetable, WavetableSettings, WAVETABLE_FLOATS};
use ripple_engine::{
    new, Clip, ClipShape, Command, Config, Control, Controller, Engine, Envelope, EventKind,
    Follow, FollowAction, Input, MidiClip, Monitor, Note, Notes, Param, Quant, Recording, Sample,
    SessionClip, SlotEntry, SlotInfo, Taps, TrackInput,
};
use std::cell::RefCell;
use std::sync::Arc;

mod cpu;
mod devices;

enum Slot {
    /// Being written from JavaScript: room for `frames` frames per channel, set as written
    /// (its length) on commit. Not filled with zeros first: on the audio thread that would
    /// cost as much as the copy.
    Staging(Vec<f32>, Vec<f32>, usize),
    Ready(Arc<Sample>),
    Empty,
}

/// The next clip's shape: equal-power fades in and out, gain and pan envelope points.
type NextShape = (bool, bool, Vec<(u64, f32)>, Vec<(u64, f32)>);

struct State {
    engine: Engine,
    ctl: Controller,
    samples: Vec<Slot>,
    out: [Vec<f32>; 2],
    /// The right channel's peak, kept from the last `rl_master_peak(0)` (which takes both).
    master_right: f32,
    /// The limiter's reduction, kept from the last `rl_master_reduction(0)`.
    limiter_reduction: f32,
    /// The input for the next block, planar: two channels of max_block frames.
    input: Vec<f32>,
    /// Finished recordings, from `rl_takes`, until `rl_takes_clear`.
    takes: Vec<Recording>,
    /// Notes for the next `rl_midi_clip_add`: start, length (frames), pitch, velocity.
    notes: Vec<f64>,
    /// Controller steps for the next `rl_midi_clip_add` or `rl_launch_midi`: frame, kind,
    /// number, value.
    controls: Vec<f64>,
    /// Points for the next `rl_automation` (frame, value, curve) or `rl_tempo_map`.
    points: Vec<f64>,
    /// The output's last frames, copied out by `rl_scope_ptr`.
    scope: Vec<f32>,
    /// Settings for the next `rl_instrument`.
    synth: [f32; 20],
    /// Settings for the next `rl_track_effect`.
    effect: [f32; EFFECT_FLOATS],
    /// Settings for the next `rl_sampler` and `rl_pad`.
    sampler: [f32; SAMPLER_SETTINGS],
    pad: [f32; PAD_SETTINGS],
    /// Settings for the next `rl_slot_audio` or `rl_slot_midi`.
    slot_info: SlotInfo,
    /// Each track's session for `rl_session_ptr`, `SESSION_FIELDS` a track.
    session: Vec<f64>,
    /// The returns' sessions (their envelope clips), as `session`.
    ret_session: Vec<f64>,
    /// Settings for the next `rl_track_midifx`.
    midifx: [f32; MIDIFX_FLOATS],
    /// The next clip's shape (`rl_clip_fades`, `rl_clip_env`), taken by `rl_clip_add` or
    /// `rl_launch_audio`: equal-power fades in and out, gain and pan envelope points.
    shape: NextShape,
    /// The next `rl_clip_add`'s warp (`rl_clip_warp`), if it is a warped clip.
    warp: Option<Box<ripple_engine::stretch::ClipWarp>>,
    /// The next warped clip's hits and sound (`rl_clip_warp_marks`, `rl_clip_warp_sound`).
    warp_marks: Vec<f64>,
    warp_sound: ripple_engine::stretch::Sound,
    /// Stems being tapped (`rl_taps`): pointers to read, as the engine's taps were made.
    taps: Vec<[usize; 2]>,
    zone: [f32; ZONE_SETTINGS],
    /// Settings for the next `rl_wavetable`.
    wavetable: [f32; WAVETABLE_FLOATS],
    /// The next slot's clip envelopes (`rl_slot_env`), taken by `rl_slot_audio` or
    /// `rl_slot_midi`.
    slot_env: Option<SlotEnv>,
    /// Settings for the next `rl_drift` or `rl_fm` (instruments round three).
    synth2: [f32; SYNTH2_FLOATS],
    /// Settings for the next `rl_synth3`, and a probe's frames (`sound4.rs`).
    synth3: [f32; ripple_engine::instrument::SYNTH3_FLOATS],
    probe: Vec<f32>,
}

/// `rl_slot_env`'s codes for an audio clip's own volume and pan (else automation's numbers).
const SLOT_CLIP_GAIN: u32 = 0xfffe;
const SLOT_CLIP_PAN: u32 = 0xfffd;

/// Room for the Drift or FM synth's settings (the larger of the two).
const SYNTH2_FLOATS: usize = 64;
const _: () = assert!(
    SYNTH2_FLOATS >= ripple_engine::fm::FM_FLOATS
        && SYNTH2_FLOATS >= ripple_engine::drift::DRIFT_FLOATS
);

/// How many numbers `rl_session_ptr` gives a track.
pub const SESSION_FIELDS: usize = 9;

/// How many f32 settings `rl_sampler` and `rl_pad` read.
const SAMPLER_SETTINGS: usize = 25;
const ZONE_SETTINGS: usize = 9;
const PAD_SETTINGS: usize = 12;

mod sound4;
// The browser's worker pool (M23): Web Workers on shared memory, in the threads build.
mod threads;
// The CV set's and MIDI Monitor's board (M23).
mod cv;

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Copies the output's last `master::SCOPE` frames (mono, oldest first) and says where they are.
#[no_mangle]
pub extern "C" fn rl_scope_ptr() -> usize {
    with(|st| {
        st.ctl.status().scope(&mut st.scope);
        st.scope.as_ptr() as usize
    })
}

/// The analyser and its frames in and bands out.
type Analyser = (ripple_engine::master::Spectrum, Vec<f32>, Vec<f32>);

thread_local! {
    /// The analyser, for a page's own instance (no engine needed).
    static SPECTRUM: RefCell<Option<Analyser>> = const { RefCell::new(None) };
}

fn with_spectrum<R>(f: impl FnOnce(&mut Analyser) -> R) -> R {
    use ripple_engine::master::{Spectrum, BANDS, SCOPE};
    SPECTRUM.with(|s| {
        let mut s = s.borrow_mut();
        f(s.get_or_insert_with(|| (Spectrum::new(), vec![0.0; SCOPE], vec![0.0; BANDS])))
    })
}

/// Where to write `master::SCOPE` frames for `rl_spectrum`.
#[no_mangle]
pub extern "C" fn rl_spectrum_in_ptr() -> usize {
    with_spectrum(|s| s.1.as_mut_ptr() as usize)
}

/// Analyses the frames written at `rl_spectrum_in_ptr`; returns where the `master::BANDS`
/// band levels (dB) are.
#[no_mangle]
pub extern "C" fn rl_spectrum() -> usize {
    with_spectrum(|(sp, frames, bands)| {
        sp.analyse(frames, bands);
        bands.as_ptr() as usize
    })
}

thread_local! {
    /// A finished render to measure (planar: left then right), and what was measured.
    static ANALYSIS: RefCell<(Vec<f32>, [f32; 2])> = const { RefCell::new((Vec::new(), [0.0; 2])) };
}

/// Room for a render of `frames` to measure, planar (left, then right). Works without rl_init.
#[no_mangle]
pub extern "C" fn rl_analyse_ptr(frames: u32) -> usize {
    ANALYSIS.with(|a| {
        let mut a = a.borrow_mut();
        a.0.clear();
        a.0.resize(frames as usize * 2, 0.0);
        a.0.as_mut_ptr() as usize
    })
}

/// Measures the render written at `rl_analyse_ptr`: then `rl_analysed(0)` is its integrated
/// loudness (LUFS, -inf if too quiet or short) and `rl_analysed(1)` its true peak (a gain).
#[no_mangle]
pub extern "C" fn rl_analyse() {
    ANALYSIS.with(|a| {
        let mut a = a.borrow_mut();
        let n = a.0.len() / 2;
        let (l, r) = a.0.split_at(n);
        let (lufs, tp) = ripple_engine::master::analyse(l, r);
        a.1 = [lufs, tp];
        a.0 = Vec::new();
    })
}

/// Runs the render written at `rl_analyse_ptr` (a pre-master render: the song with the master
/// chain off and its fader at 1) through this engine's master chain and fader, in place: an
/// export tries several limiter settings on one render of the song. Then read it back, and
/// `rl_analyse` measures it. Use a fresh instance for each pass.
#[no_mangle]
pub extern "C" fn rl_master_apply() {
    ANALYSIS.with(|a| {
        let mut a = a.borrow_mut();
        let n = a.0.len() / 2;
        let (l, r) = a.0.split_at_mut(n);
        with(|st| st.engine.master_offline(l, r));
    })
}

#[no_mangle]
pub extern "C" fn rl_analysed(which: u32) -> f32 {
    ANALYSIS.with(|a| a.borrow().1.get(which as usize).copied().unwrap_or(0.0))
}

/// The most delay compensation the browser's engine keeps room for, frames (85 ms): two of the
/// spectral devices (2048 each) in a row, or a look-ahead limiter and one of them. It costs
/// memory (each track's delay lines: about 13 MB for 64 tracks) and next to no time while no
/// track is late (a delay of 0 only copies each block into its history).
pub const BROWSER_LATENCY: usize = 4096;

fn with<R: Default>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| s.borrow_mut().as_mut().map(f).unwrap_or_default())
}

fn send(st: &mut State, c: Command) -> i32 {
    match st.ctl.send(c) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

/// Sets up the engine. Call once before anything else. Returns 0. `max_latency`: the most delay
/// compensation a track can add, frames (the page's engine: [`BROWSER_LATENCY`]; an offline
/// render that leaves it out, or 0: none, so its output starts at once).
#[no_mangle]
pub extern "C" fn rl_init(
    max_block: u32,
    tracks: u32,
    clips_per_track: u32,
    max_latency: u32,
) -> i32 {
    let config = Config {
        max_block: max_block as usize,
        tracks: tracks as usize,
        clips_per_track: clips_per_track as usize,
        queue: 8192,
        // Two seconds of eight tracks.
        record_buffer: 16 * 48_000,
        max_latency: (max_latency as usize).min(BROWSER_LATENCY),
        returns: ripple_engine::RETURNS,
        voices: 16,
        workers: threads::workers(),
    };
    let (engine, ctl) = new(config);
    let out = [vec![0.0; max_block as usize], vec![0.0; max_block as usize]];
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            engine,
            ctl,
            samples: Vec::new(),
            out,
            master_right: 0.0,
            input: vec![0.0; 2 * max_block as usize],
            takes: Vec::new(),
            notes: Vec::new(),
            controls: Vec::new(),
            points: Vec::new(),
            scope: vec![0.0; ripple_engine::master::SCOPE],
            limiter_reduction: 0.0,
            synth: [0.0; 20],
            effect: [0.0; EFFECT_FLOATS],
            sampler: [0.0; SAMPLER_SETTINGS],
            pad: [0.0; PAD_SETTINGS],
            slot_info: SlotInfo::default(),
            session: Vec::new(),
            ret_session: Vec::new(),
            midifx: [0.0; MIDIFX_FLOATS],
            shape: Default::default(),
            warp: None,
            warp_marks: Vec::new(),
            warp_sound: Default::default(),
            taps: Vec::new(),
            zone: [0.0; ZONE_SETTINGS],
            wavetable: [0.0; WAVETABLE_FLOATS],
            slot_env: None,
            synth2: [0.0; SYNTH2_FLOATS],
            synth3: [0.0; ripple_engine::instrument::SYNTH3_FLOATS],
            probe: vec![0.0; ripple_engine::kinds::spectrum::PROBE_FRAMES],
        })
    });
    with(|st| cpu::init(st.ctl.status()));
    0
}

/// A new staging buffer of `frames` frames; returns its id.
#[no_mangle]
pub extern "C" fn rl_sample_new(frames: u32) -> u32 {
    with(|st| {
        let n = frames as usize;
        let slot = Slot::Staging(Vec::with_capacity(n), Vec::with_capacity(n), n);
        match st.samples.iter().position(|s| matches!(s, Slot::Empty)) {
            Some(i) => {
                st.samples[i] = slot;
                i as u32
            }
            None => {
                st.samples.push(slot);
                (st.samples.len() - 1) as u32
            }
        }
    })
}

/// Where to write channel 0 (left) or 1 (right) of a staging buffer; 0 if there is none.
#[no_mangle]
pub extern "C" fn rl_sample_ptr(id: u32, channel: u32) -> usize {
    with(|st| match st.samples.get_mut(id as usize) {
        Some(Slot::Staging(l, r, _)) => (if channel == 0 { l } else { r }).as_mut_ptr() as usize,
        _ => 0,
    })
}

/// Makes a written staging buffer usable by clips; every frame of both channels must have been
/// written. Returns 0, or -1 if `id` isn't staging.
#[no_mangle]
pub extern "C" fn rl_sample_commit(id: u32) -> i32 {
    with(|st| match st.samples.get_mut(id as usize) {
        Some(slot @ Slot::Staging(..)) => {
            if let Slot::Staging(mut l, mut r, n) = std::mem::replace(slot, Slot::Empty) {
                // SAFETY: both have room for n frames (with_capacity), and the caller has
                // written all of them through rl_sample_ptr before committing; WebAssembly
                // memory holds no invalid bit patterns for f32 in any case.
                unsafe {
                    l.set_len(n);
                    r.set_len(n);
                }
                *slot = Slot::Ready(Arc::new(Sample::new(l, r)));
            }
            0
        }
        _ => -1,
    })
}

/// Forgets a sample here; clips already using it keep it until they are removed.
#[no_mangle]
pub extern "C" fn rl_sample_free(id: u32) {
    with(|st| {
        if let Some(slot) = st.samples.get_mut(id as usize) {
            *slot = Slot::Empty;
        }
    })
}

/// Places a sample on a track. Positions are in frames (as doubles, JavaScript's numbers).
/// Returns 0, -1 if the queue is full, -2 if the sample isn't ready.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rl_clip_add(
    track: u32,
    clip: u32,
    sample: u32,
    start: f64,
    offset: f64,
    len: f64,
    gain: f32,
    fade_in: u32,
    fade_out: u32,
) -> i32 {
    with(|st| {
        let Some(Slot::Ready(s)) = st.samples.get(sample as usize) else {
            return -2;
        };
        let sample = s.clone();
        let c = Clip {
            id: clip,
            start: start.max(0.0) as u64,
            offset: offset.max(0.0) as u64,
            len: len.max(0.0) as u64,
            gain,
            fade_in,
            fade_out,
            sample,
            shape: take_shape(st),
        };
        let track = track as usize;
        let command = match st.warp.take() {
            Some(warp) => Command::AddWarpedClip {
                track,
                clip: c,
                warp,
            },
            None => Command::AddClip { track, clip: c },
        };
        send(st, command)
    })
}

#[no_mangle]
pub extern "C" fn rl_clip_remove(track: u32, clip: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::RemoveClip {
                track: track as usize,
                id: clip,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_clip_move(track: u32, clip: u32, start: f64) -> i32 {
    with(|st| {
        send(
            st,
            Command::MoveClip {
                track: track as usize,
                id: clip,
                start: start.max(0.0) as u64,
            },
        )
    })
}

/// Takes every clip off every track (samples stay staged and committed).
#[no_mangle]
pub extern "C" fn rl_clip_clear() -> i32 {
    with(|st| send(st, Command::RemoveAllClips))
}

thread_local! {
    /// A renumbering of the tracks as the page writes it (`rl_relane_ptr`).
    static RELANE: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Where to write a renumbering of `len` lanes for [`rl_relane`]: lane `i` goes to the
/// `i`th number (u32).
#[no_mangle]
pub extern "C" fn rl_relane_ptr(len: u32) -> usize {
    RELANE.with(|r| {
        let mut r = r.borrow_mut();
        r.clear();
        r.resize(len as usize, 0);
        r.as_mut_ptr() as usize
    })
}

/// Renumbers the tracks (ripple_engine::Command::Relane): every track moves, as it is, to its
/// new lane. 0 done, 1 refused (not a renumbering of the engine's tracks: nothing changed),
/// -1 the queue is full.
#[no_mangle]
pub extern "C" fn rl_relane(len: u32) -> i32 {
    let to = RELANE.with(|r| r.borrow()[..(len as usize).min(r.borrow().len())].to_vec());
    with(|st| match st.ctl.relane(&to) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(_) => -1,
    })
}

#[no_mangle]
pub extern "C" fn rl_play() -> i32 {
    with(|st| send(st, Command::Play))
}

#[no_mangle]
pub extern "C" fn rl_stop() -> i32 {
    with(|st| send(st, Command::Stop))
}

#[no_mangle]
pub extern "C" fn rl_seek(frame: f64) -> i32 {
    with(|st| send(st, Command::Seek(frame.max(0.0) as u64)))
}

#[no_mangle]
pub extern "C" fn rl_master_gain(gain: f32) -> i32 {
    with(|st| send(st, Command::SetMasterGain(gain)))
}

#[no_mangle]
pub extern "C" fn rl_track_gain(track: u32, gain: f32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackGain {
                track: track as usize,
                gain,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_track_pan(track: u32, pan: f32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackPan {
                track: track as usize,
                pan,
            },
        )
    })
}

/// Switches a track (or return) on (1) or off (0): off, it makes no sound and costs nothing
/// (core/lite.js `active`).
#[no_mangle]
pub extern "C" fn rl_track_active(track: u32, active: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackActive {
                track: track as usize,
                active: active != 0,
                rings: None,
            },
        )
    })
}

/// Plays a track into its sends only (a frozen group's track that sends to returns).
#[no_mangle]
pub extern "C" fn rl_track_sends_only(track: u32, on: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackSendsOnly {
                track: track as usize,
                on: on != 0,
            },
        )
    })
}

/// Track Delay ([`ripple_engine::trackdelay`]): the track heard `frames` later (negative:
/// earlier, through delay compensation).
#[no_mangle]
pub extern "C" fn rl_track_delay(track: u32, frames: i32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackDelay {
                track: track as usize,
                frames,
                line: None,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_track_mute(track: u32, mute: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackMute {
                track: track as usize,
                mute: mute != 0,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_track_solo(track: u32, solo: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackSolo {
                track: track as usize,
                solo: solo != 0,
            },
        )
    })
}

/// Makes the next `frames` frames (at most max_block) into the output buffers.
#[no_mangle]
pub extern "C" fn rl_process(frames: u32) {
    with(|st| {
        let n = (frames as usize).min(st.out[0].len());
        let [l, r] = &mut st.out;
        st.engine.process(&mut l[..n], &mut r[..n]);
        st.ctl.collect();
    })
}

/// Where to write the next block's input, channel 0 or 1 (`frames` floats each, laid out as
/// `rl_process_in` is told).
#[no_mangle]
pub extern "C" fn rl_input_ptr() -> usize {
    with(|st| st.input.as_mut_ptr() as usize)
}

/// Like `rl_process`, with `channels` (0 to 2) channels of input written at `rl_input_ptr`,
/// planar: channel 1 starts `frames` floats after channel 0.
#[no_mangle]
pub extern "C" fn rl_process_in(frames: u32, channels: u32) {
    with(|st| {
        let n = (frames as usize).min(st.out[0].len());
        let ch = (channels as usize).min(2);
        let [l, r] = &mut st.out;
        let input = Input {
            data: &st.input[..ch * n],
            channels: ch,
            frames: n,
        };
        st.engine
            .process_with_input(input, &mut l[..n], &mut r[..n]);
        st.ctl.collect();
    })
}

/// A track's input: `channel` from 0, or -1 for none; `stereo` takes `channel + 1` too.
#[no_mangle]
pub extern "C" fn rl_track_input(track: u32, channel: i32, stereo: u32) -> i32 {
    with(|st| {
        let input = (channel >= 0).then_some(TrackInput {
            channel: channel as u16,
            stereo: stereo != 0,
        });
        send(
            st,
            Command::SetTrackInput {
                track: track as usize,
                input,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_track_arm(track: u32, arm: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackArm {
                track: track as usize,
                arm: arm != 0,
            },
        )
    })
}

/// 0 auto (monitor while armed), 1 in, 2 off.
#[no_mangle]
pub extern "C" fn rl_track_monitor(track: u32, monitor: u32) -> i32 {
    let monitor = match monitor {
        1 => Monitor::In,
        2 => Monitor::Off,
        _ => Monitor::Auto,
    };
    with(|st| {
        send(
            st,
            Command::SetTrackMonitor {
                track: track as usize,
                monitor,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_recording(on: u32) -> i32 {
    with(|st| send(st, Command::SetRecording(on != 0)))
}

/// How far recordings move earlier for the round trip latency, in frames.
#[no_mangle]
pub extern "C" fn rl_record_offset(frames: f64) {
    with(|st| st.ctl.set_record_offset(frames.max(0.0) as u64))
}

/// Ends the takes in progress and holds them for reading; returns how many there are.
#[no_mangle]
pub extern "C" fn rl_takes() -> u32 {
    with(|st| {
        let more = st.ctl.take_recordings();
        st.takes.extend(more);
        st.takes.len() as u32
    })
}

#[no_mangle]
pub extern "C" fn rl_take_track(i: u32) -> u32 {
    with(|st| st.takes.get(i as usize).map_or(0, |t| t.track as u32))
}

#[no_mangle]
pub extern "C" fn rl_take_start(i: u32) -> f64 {
    with(|st| st.takes.get(i as usize).map_or(0.0, |t| t.start as f64))
}

#[no_mangle]
pub extern "C" fn rl_take_frames(i: u32) -> u32 {
    with(|st| {
        st.takes
            .get(i as usize)
            .map_or(0, |t| t.sample.frames() as u32)
    })
}

/// Where take `i`'s channel 0 (left) or 1 (right) is; 0 if there's no such take.
#[no_mangle]
pub extern "C" fn rl_take_ptr(i: u32, channel: u32) -> usize {
    with(|st| {
        st.takes.get(i as usize).map_or(0, |t| {
            (if channel == 0 {
                &t.sample.left
            } else {
                &t.sample.right
            })
            .as_ptr() as usize
        })
    })
}

/// Frees the takes read with `rl_takes`.
#[no_mangle]
pub extern "C" fn rl_takes_clear() {
    with(|st| st.takes.clear())
}

/// Recorded blocks lost because the record ring was full. Should stay 0.
#[no_mangle]
pub extern "C" fn rl_record_dropped() -> f64 {
    with(|st| st.ctl.status().record_dropped() as f64)
}

/// Loops playback from `start` to `end` (frames); `end <= start` turns looping off.
#[no_mangle]
pub extern "C" fn rl_loop(start: f64, end: f64) -> i32 {
    let range = (end > start).then_some((start.max(0.0) as u64, end.max(0.0) as u64));
    with(|st| send(st, Command::SetLoop(range)))
}

/// The tempo grid for the metronome: beats per minute, the time signature (`beats`/`unit`;
/// unit 0 is 4), beat one's frame.
#[no_mangle]
pub extern "C" fn rl_tempo(bpm: f32, beats: u32, unit: u32, offset: f64) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTempo {
                bpm,
                beats,
                unit,
                offset: offset.max(0.0) as u64,
            },
        )
    })
}

/// Room for a tempo map: `points` tempo changes (beat, bpm, ramp 0|1), then `meters`
/// time-signature changes (bar, beats, unit: 7/8 is 7 and 8), all f64. JavaScript writes them, then calls
/// `rl_tempo_map`.
#[no_mangle]
pub extern "C" fn rl_tempo_map_ptr(points: u32, meters: u32) -> usize {
    with(|st| {
        st.points.clear();
        st.points
            .resize(points as usize * 3 + meters as usize * 3, 0.0);
        st.points.as_mut_ptr() as usize
    })
}

/// The tempo as it changes, from what was written at `rl_tempo_map_ptr`, bar one at `offset`
/// (frames). No points takes the map off (the grid of `rl_tempo` again).
#[no_mangle]
pub extern "C" fn rl_tempo_map(points: u32, meters: u32, offset: f64) -> i32 {
    with(|st| {
        let map = tempo_map_of(st, points, meters, offset);
        send(st, Command::SetTempoMap(map))
    })
}

/// The map written at `rl_tempo_map_ptr` (taken), or none.
fn tempo_map_of(
    st: &mut State,
    points: u32,
    meters: u32,
    offset: f64,
) -> Option<Arc<ripple_engine::TempoMap>> {
    {
        let (p, m) = (points as usize, meters as usize);
        let map = (p > 0 && st.points.len() >= p * 3 + m * 3).then(|| {
            let (pts, rest) = st.points.split_at(p * 3);
            let (pts, _) = pts.as_chunks::<3>();
            let (ms, _) = rest[..m * 3].as_chunks::<3>();
            let pts: Vec<(f64, f64, bool)> =
                pts.iter().map(|x| (x[0], x[1], x[2] != 0.0)).collect();
            let ms: Vec<(u32, u32, u32)> = ms
                .iter()
                .map(|x| {
                    (
                        x[0].max(0.0) as u32,
                        x[1].max(1.0) as u32,
                        x[2].max(0.0) as u32,
                    )
                })
                .collect();
            Arc::new(ripple_engine::TempoMap::with_units(
                offset.max(0.0) as u64,
                &pts,
                &ms,
            ))
        });
        st.points.clear();
        map
    }
}

#[no_mangle]
pub extern "C" fn rl_metronome(on: u32) -> i32 {
    with(|st| send(st, Command::SetMetronome(on != 0)))
}

/// Frames of count-in before the next play; 0 for none.
#[no_mangle]
pub extern "C" fn rl_count_in(frames: f64) -> i32 {
    with(|st| send(st, Command::SetCountIn(frames.max(0.0) as u64)))
}

/// Moves the playing transport by `frames` (negative: back) to bring its beat in phase with an
/// outside clock ([`Command::NudgePhase`]).
#[no_mangle]
pub extern "C" fn rl_nudge_phase(frames: f64) -> i32 {
    if !frames.is_finite() {
        return 0;
    }
    with(|st| send(st, Command::NudgePhase(frames.round() as i64)))
}

/// Count-in frames still to play (0 once the transport rolls).
#[no_mangle]
pub extern "C" fn rl_counting() -> f64 {
    with(|st| st.ctl.status().counting() as f64)
}

/// Where the last block's channel 0 (left) or 1 (right) is.
#[no_mangle]
pub extern "C" fn rl_out_ptr(channel: u32) -> usize {
    with(|st| st.out[(channel as usize).min(1)].as_ptr() as usize)
}

#[no_mangle]
pub extern "C" fn rl_position() -> f64 {
    with(|st| st.ctl.status().position() as f64)
}

#[no_mangle]
pub extern "C" fn rl_track_peak(track: u32) -> f32 {
    with(|st| st.ctl.status().take_track_peak(track as usize))
}

/// The master peak since the last read. Channel 0 takes both channels' peaks (resetting them),
/// so read channel 0 first, then channel 1.
#[no_mangle]
pub extern "C" fn rl_master_peak(channel: u32) -> f32 {
    with(|st| {
        if channel == 0 {
            let [l, r] = st.ctl.status().take_master_peak();
            st.master_right = r;
            l
        } else {
            std::mem::take(&mut st.master_right)
        }
    })
}

/// A track's send to return `to` (0 A, 1 B, ... up to 7), as a gain. Return r is track
/// `RETURN_LANE + r` (0x1000 + r) here and in every export that takes a track; a return
/// sends only to later returns.
#[no_mangle]
pub extern "C" fn rl_track_send(track: u32, to: u32, amount: f32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackSend {
                track: track as usize,
                send: to as usize,
                amount,
            },
        )
    })
}

/// A track's EQ: on, low cut (Hz, 0 off), low shelf, bell (with its width), high shelf.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rl_track_eq(
    track: u32,
    on: u32,
    cut: f32,
    low_freq: f32,
    low_db: f32,
    mid_freq: f32,
    mid_db: f32,
    mid_q: f32,
    high_freq: f32,
    high_db: f32,
) -> i32 {
    let eq = EqSettings {
        on: on != 0,
        cut,
        low_freq,
        low_db,
        mid_freq,
        mid_db,
        mid_q,
        high_freq,
        high_db,
    };
    with(|st| {
        let cmd = if track == MASTER {
            Command::SetMasterEq(eq)
        } else {
            Command::SetTrackEq {
                track: track as usize,
                eq,
            }
        };
        send(st, cmd)
    })
}

/// In place of a track number in `rl_track_eq` and `rl_track_comp`: the master's EQ and glue
/// compressor.
pub const MASTER: u32 = 0xffff;

/// The master's limiter (after its EQ and compressor, before the fader).
#[no_mangle]
pub extern "C" fn rl_limiter(on: u32, gain_db: f32, ceiling_db: f32, release_ms: f32) -> i32 {
    let l = LimiterSettings {
        on: on != 0,
        gain_db,
        ceiling_db,
        release_ms,
    };
    with(|st| send(st, Command::SetLimiter(l)))
}

/// The output's loudness, LUFS: 0 momentary, 1 short-term, 2 integrated (-inf until measured).
#[no_mangle]
pub extern "C" fn rl_loudness(which: u32) -> f32 {
    with(|st| {
        st.ctl
            .status()
            .loudness()
            .get(which as usize)
            .copied()
            .unwrap_or(f32::NEG_INFINITY)
    })
}

/// Starts the integrated loudness again.
#[no_mangle]
pub extern "C" fn rl_loudness_reset() -> i32 {
    with(|st| send(st, Command::ResetLoudness))
}

/// The master glue compressor's (0) or limiter's (1) deepest reduction since read, dB. 0 takes
/// both (resetting them), so read 0 first, then 1.
#[no_mangle]
pub extern "C" fn rl_master_reduction(which: u32) -> f32 {
    with(|st| {
        if which == 0 {
            let [c, l] = st.ctl.status().take_master_reduction();
            st.limiter_reduction = l;
            c
        } else {
            std::mem::take(&mut st.limiter_reduction)
        }
    })
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rl_track_comp(
    track: u32,
    on: u32,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
    knee_db: f32,
    makeup_db: f32,
) -> i32 {
    let comp = CompSettings {
        on: on != 0,
        threshold_db,
        ratio,
        attack_ms,
        release_ms,
        knee_db,
        makeup_db,
    };
    with(|st| {
        let cmd = if track == MASTER {
            Command::SetMasterComp(comp)
        } else {
            Command::SetTrackComp {
                track: track as usize,
                comp,
            }
        };
        send(st, cmd)
    })
}

/// A track's saturator. curve: 0 warm, 1 soft, 2 hard, 3 tape, 4 fold; oversample: 1, 2 or 4
/// (0 is 1).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rl_track_saturator(
    track: u32,
    on: u32,
    curve: u32,
    drive_db: f32,
    tone_db: f32,
    mix: f32,
    output_db: f32,
    oversample: u32,
) -> i32 {
    let saturator = SaturatorSettings {
        on: on != 0,
        curve: Curve::from_index(curve),
        drive_db,
        tone_db,
        mix,
        output_db,
        oversample: oversample.max(1),
    };
    with(|st| {
        send(
            st,
            Command::SetTrackSaturator {
                track: track as usize,
                saturator,
            },
        )
    })
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rl_track_gate(
    track: u32,
    on: u32,
    threshold_db: f32,
    return_db: f32,
    range_db: f32,
    attack_ms: f32,
    hold_ms: f32,
    release_ms: f32,
) -> i32 {
    let gate = GateSettings {
        on: on != 0,
        threshold_db,
        return_db,
        range_db,
        attack_ms,
        hold_ms,
        release_ms,
    };
    with(|st| {
        send(
            st,
            Command::SetTrackGate {
                track: track as usize,
                gate,
            },
        )
    })
}

/// A track's utility. flags: 1 mono, 2 invert left, 4 invert right, 8 DC blocker.
#[no_mangle]
pub extern "C" fn rl_track_utility(
    track: u32,
    on: u32,
    gain_db: f32,
    width: f32,
    bass_mono_hz: f32,
    flags: u32,
) -> i32 {
    let utility = UtilitySettings {
        on: on != 0,
        gain_db,
        width,
        mono: flags & 1 != 0,
        bass_mono_hz,
        invert_left: flags & 2 != 0,
        invert_right: flags & 4 != 0,
        dc: flags & 8 != 0,
    };
    with(|st| {
        send(
            st,
            Command::SetTrackUtility {
                track: track as usize,
                utility,
            },
        )
    })
}

/// Where to write a device's settings for `rl_track_effect` (up to `EFFECT_FLOATS`, in the
/// order `ripple_engine::effects::Effect::from_floats` reads).
#[no_mangle]
pub extern "C" fn rl_effect_ptr() -> usize {
    with(|st| st.effect.as_mut_ptr() as usize)
}

/// A track's, group's or return's (`RETURN_LANE + r`) Reverb (device 6), Delay (7), Auto
/// Filter (8), Chorus (9), Phaser (10) or Multiband (11), from the settings written at
/// `rl_effect_ptr`. -2 for another device.
#[no_mangle]
pub extern "C" fn rl_track_effect(track: u32, device: u32) -> i32 {
    with(|st| {
        let Some(effect) =
            Device::from_code(device).and_then(|d| Effect::from_floats(d, &st.effect))
        else {
            return -2;
        };
        send(
            st,
            Command::SetTrackEffect {
                track: track as usize,
                effect,
            },
        )
    })
}

/// Where to write a track's MIDI effects for `rl_track_midifx` (`MIDIFX_FLOATS` numbers, in
/// the order `ripple_engine::midifx::MidiFxSettings::from_floats` reads).
#[no_mangle]
pub extern "C" fn rl_midifx_ptr() -> usize {
    with(|st| st.midifx.as_mut_ptr() as usize)
}

/// A track's MIDI effects (before its instrument), from the numbers at `rl_midifx_ptr`.
#[no_mangle]
pub extern "C" fn rl_track_midifx(track: u32) -> i32 {
    with(|st| {
        let settings = MidiFxSettings::from_floats(&st.midifx);
        send(
            st,
            Command::SetMidiFx {
                track: track as usize,
                settings,
            },
        )
    })
}

/// The order of a track's devices: up to sixteen device codes (0 plug-ins, 1 EQ, 2 compressor,
/// 3 saturator, 4 gate, 5 utility, 6 reverb, 7 delay, 8 auto filter, 9 chorus, 10 phaser,
/// 11 multiband, 12 glue, 13 limiter, 14 EQ Eight, 15 redux), packed four bits each from the
/// lowest: the first twelve in `packed`, the rest in `more` (floats: up to 48 bits, exact),
/// `count` of them. Returns -2 for a code that doesn't exist or appears twice.
#[no_mangle]
pub extern "C" fn rl_track_chain(track: u32, packed: f64, more: f64, count: u32) -> i32 {
    let (packed, more) = (packed.max(0.0) as u64, more.max(0.0) as u64);
    let mut list = [Device::Plugins; DEVICES];
    let count = (count as usize).min(DEVICES);
    for (i, d) in list.iter_mut().enumerate().take(count) {
        let code = if i < 12 {
            packed >> (4 * i)
        } else {
            more >> (4 * (i - 12))
        };
        match Device::from_code((code & 0xf) as u32) {
            Some(x) => *d = x,
            None => return -2,
        }
    }
    let Some(chain) = Chain::new(&list[..count]) else {
        return -2;
    };
    with(|st| {
        send(
            st,
            Command::SetTrackChain {
                track: track as usize,
                chain,
            },
        )
    })
}

/// Sends a track into group track `output`, or to the master (-1). -2 if refused (a loop).
#[no_mangle]
pub extern "C" fn rl_track_output(track: u32, output: i32) -> i32 {
    let output = usize::try_from(output).ok();
    with(|st| {
        send(
            st,
            Command::SetTrackOutput {
                track: track as usize,
                output,
            },
        )
    })
}

/// What a track's compressor (device 2) or gate (device 4) listens to: track `source`, or its
/// own sound (-1); `pre` 1 listens before the source's fader and mute.
#[no_mangle]
pub extern "C" fn rl_sidechain(track: u32, device: u32, source: i32, pre: u32) -> i32 {
    let Some(device) = Device::from_code(device) else {
        return -2;
    };
    let source = usize::try_from(source).ok();
    with(|st| {
        send(
            st,
            Command::SetSidechain {
                track: track as usize,
                device,
                source,
                pre: pre != 0,
            },
        )
    })
}

/// A return's gain, pan and mute.
#[no_mangle]
pub extern "C" fn rl_return(ret: u32, gain: f32, pan: f32, mute: u32) -> i32 {
    with(|st| {
        let ret = ret as usize;
        let a = send(st, Command::SetReturnGain { ret, gain });
        let b = send(st, Command::SetReturnPan { ret, pan });
        let c = send(
            st,
            Command::SetReturnMute {
                ret,
                mute: mute != 0,
            },
        );
        a.min(b).min(c)
    })
}

/// Whether a track's send to return `to` is taken before its fader (1) or after it (0).
#[no_mangle]
pub extern "C" fn rl_send_pre(track: u32, to: u32, pre: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetSendPre {
                track: track as usize,
                send: to as usize,
                pre: pre != 0,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_return_peak(ret: u32) -> f32 {
    with(|st| st.ctl.status().take_return_peak(ret as usize))
}

/// How far a track's compressor turned it down since this was last read, dB.
#[no_mangle]
pub extern "C" fn rl_track_reduction(track: u32) -> f32 {
    with(|st| st.ctl.status().take_track_reduction(track as usize))
}

/// Room for `count` notes, four f64 each (start and length in frames from the clip's start,
/// pitch, velocity 0..1); JavaScript writes them, then calls `rl_midi_clip_add`.
#[no_mangle]
pub extern "C" fn rl_notes_ptr(count: u32) -> usize {
    with(|st| {
        st.notes.clear();
        st.notes.resize(count as usize * 4, 0.0);
        st.notes.as_mut_ptr() as usize
    })
}

/// Room for `count` controller steps of the next MIDI clip, four f64 each (frame from the
/// clip's start, kind: 0 a CC, 1 pitch bend, 2 channel pressure; the CC's number; the value,
/// 0..1 or a bend's -1..1); JavaScript writes them before `rl_midi_clip_add` or
/// `rl_launch_midi`, which take them (none if this wasn't called).
#[no_mangle]
pub extern "C" fn rl_controls_ptr(count: u32) -> usize {
    with(|st| {
        st.controls.clear();
        st.controls.resize(count as usize * 4, 0.0);
        st.controls.as_mut_ptr() as usize
    })
}

/// A controller moved live on `track` (kind as `rl_controls_ptr`), heard when it is listening.
#[no_mangle]
pub extern "C" fn rl_control(track: u32, kind: u32, number: u32, value: f32) -> i32 {
    with(|st| {
        let Some(kind) = EventKind::from_code(kind) else {
            return -2;
        };
        send(
            st,
            Command::Control {
                track: track as usize,
                kind,
                number: number.min(127) as u8,
                value,
            },
        )
    })
}

/// A note or controller played live on MPE channel `channel` (plus one; 0: none), so two
/// fingers on one pitch are two notes (Command::Played): `kind` 255 a note (on while `value`,
/// its velocity, is above 0), else a controller as `rl_control`.
#[no_mangle]
pub extern "C" fn rl_played(track: u32, kind: u32, number: u32, value: f32, channel: u32) -> i32 {
    with(|st| {
        let number = number.min(127) as u8;
        let event = if kind == 255 {
            ripple_engine::NoteEvent::note(0, value > 0.0, number, value.max(0.0))
        } else {
            let Some(kind) = EventKind::from_code(kind) else {
                return -2;
            };
            ripple_engine::NoteEvent::control(0, kind, number, value)
        };
        send(
            st,
            Command::Played {
                track: track as usize,
                event: event.on_channel(channel.min(16) as u8),
            },
        )
    })
}

/// A MIDI clip on `track` from the notes just written at `rl_notes_ptr`.
#[no_mangle]
pub extern "C" fn rl_midi_clip_add(track: u32, clip: u32, start: f64, len: f64) -> i32 {
    with(|st| {
        let (notes, odds) = take_notes(st);
        let controls = take_controls(st);
        let clip = MidiClip {
            id: clip,
            start: start.max(0.0) as u64,
            len: len.max(0.0) as u64,
            notes: Arc::new(Notes::with_odds(notes, odds, controls)),
        };
        send(
            st,
            Command::AddMidiClip {
                track: track as usize,
                clip,
            },
        )
    })
}

/// Session view: plays a sample on `track` on a loop, `len` frames of it from `offset` (with its
/// gain and fades) every `loop_len` frames, from timeline frame `at` (now, if that has passed;
/// the transport must be rolling). The track leaves the arrangement until
/// `rl_back_to_arrangement`. `origin` (a frame before `at`; negative for none) counts its loop
/// from there instead (legato). Returns 0, -1 if the queue is full, -2 if the sample isn't ready.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rl_launch_audio(
    track: u32,
    sample: u32,
    offset: f64,
    len: f64,
    gain: f32,
    fade_in: u32,
    fade_out: u32,
    loop_len: f64,
    at: f64,
    origin: f64,
) -> i32 {
    with(|st| {
        let Some(Slot::Ready(s)) = st.samples.get(sample as usize) else {
            return -2;
        };
        let sample = s.clone();
        let audio = Clip {
            id: 0,
            start: 0,
            offset: offset.max(0.0) as u64,
            len: len.max(0.0) as u64,
            gain,
            fade_in,
            fade_out,
            sample,
            shape: take_shape(st),
        };
        let clip = SessionClip {
            audio: Some(audio),
            midi: None,
            len: loop_len.max(0.0) as u64,
            origin: (origin >= 0.0).then_some(origin as u64),
        };
        launch(st, track, Some(clip), at)
    })
}

/// Session view: plays the notes just written at `rl_notes_ptr` on `track` on a loop, cut off
/// at `len` frames, every `loop_len` frames, from timeline frame `at`. As `rl_launch_audio`.
#[no_mangle]
pub extern "C" fn rl_launch_midi(track: u32, len: f64, loop_len: f64, at: f64, origin: f64) -> i32 {
    with(|st| {
        let (notes, odds) = take_notes(st);
        let controls = take_controls(st);
        let midi = MidiClip {
            id: 0,
            start: 0,
            len: len.max(0.0) as u64,
            notes: Arc::new(Notes::with_odds(notes, odds, controls)),
        };
        let clip = SessionClip {
            audio: None,
            midi: Some(midi),
            len: loop_len.max(0.0) as u64,
            origin: (origin >= 0.0).then_some(origin as u64),
        };
        launch(st, track, Some(clip), at)
    })
}

/// Session view: stops `track`'s clip at timeline frame `at` (it stays out of the arrangement).
#[no_mangle]
pub extern "C" fn rl_launch_stop(track: u32, at: f64) -> i32 {
    with(|st| launch(st, track, None, at))
}

/// Session view: the follow action, legato and loop length (beats; 0: frames whatever the
/// tempo) of the next `rl_slot_audio` or `rl_slot_midi`. Actions are numbered as
/// `FollowAction::from_index` (0 none, 1 stop, 2 again, 3 previous, 4 next, 5 first, 6 last,
/// 7 any, 8 other, 9 jump); jumps are scene rows, negative for none.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rl_slot_info(
    on: u32,
    linked: u32,
    times: u32,
    time: f64,
    a: u32,
    b: u32,
    chance_a: f32,
    chance_b: f32,
    jump_a: i32,
    jump_b: i32,
    legato: u32,
    beats: f64,
) -> i32 {
    let jump = |j: i32| u16::try_from(j).ok();
    with(|st| {
        st.slot_info = SlotInfo {
            follow: Follow {
                on: on != 0,
                linked: linked != 0,
                times,
                time,
                actions: [FollowAction::from_index(a), FollowAction::from_index(b)],
                chances: [chance_a, chance_b],
                jumps: [jump(jump_a), jump(jump_b)],
            },
            legato: legato != 0,
            beats: beats.max(0.0),
        };
        0
    })
}

/// Session view: slot `scene` of `track`'s table holds a sample on a loop (as
/// `rl_launch_audio`), with the settings of the last `rl_slot_info`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rl_slot_audio(
    track: u32,
    scene: u32,
    sample: u32,
    offset: f64,
    len: f64,
    gain: f32,
    fade_in: u32,
    fade_out: u32,
    loop_len: f64,
) -> i32 {
    with(|st| {
        // A slot's clip envelopes, if the page sent any (`rl_clip_env`).
        let shape = take_shape(st);
        let Some(Slot::Ready(s)) = st.samples.get(sample as usize) else {
            return -2;
        };
        let audio = Clip {
            id: 0,
            start: 0,
            offset: offset.max(0.0) as u64,
            len: len.max(0.0) as u64,
            gain,
            fade_in,
            fade_out,
            sample: s.clone(),
            shape,
        };
        let clip = SessionClip {
            audio: Some(audio),
            midi: None,
            len: loop_len.max(0.0) as u64,
            origin: None,
        };
        set_slot(st, track, scene, Some(clip))
    })
}

/// Session view: slot `scene` of `track`'s table holds the notes just written at
/// `rl_notes_ptr` (as `rl_launch_midi`), with the settings of the last `rl_slot_info`.
#[no_mangle]
pub extern "C" fn rl_slot_midi(track: u32, scene: u32, len: f64, loop_len: f64) -> i32 {
    with(|st| {
        let (notes, odds) = take_notes(st);
        let controls = take_controls(st);
        let clip = SessionClip {
            audio: None,
            midi: Some(MidiClip {
                id: 0,
                start: 0,
                len: len.max(0.0) as u64,
                notes: Arc::new(Notes::with_odds(notes, odds, controls)),
            }),
            len: loop_len.max(0.0) as u64,
            origin: None,
        };
        set_slot(st, track, scene, Some(clip))
    })
}

/// Session view: slot `scene` of `track`'s table holds an envelope clip (Live 13's, on a
/// return): no audio and no notes, only the clip envelopes just sent (`rl_slot_env`), looping
/// every `loop_len` frames, with the settings of the last `rl_slot_info`.
#[no_mangle]
pub extern "C" fn rl_slot_envelope(track: u32, scene: u32, loop_len: f64) -> i32 {
    with(|st| {
        let clip = SessionClip {
            audio: None,
            midi: None,
            len: loop_len.max(0.0) as u64,
            origin: None,
        };
        set_slot(st, track, scene, Some(clip))
    })
}

/// Session view: empties slot `scene` of `track`'s table.
#[no_mangle]
pub extern "C" fn rl_slot_clear(track: u32, scene: u32) -> i32 {
    with(|st| set_slot(st, track, scene, None))
}

fn set_slot(st: &mut State, track: u32, scene: u32, clip: Option<SessionClip>) -> i32 {
    let info = std::mem::take(&mut st.slot_info);
    let env = st.slot_env.take().filter(|e| !e.is_empty()).map(Arc::new);
    send(
        st,
        Command::SetSlot {
            track: track as usize,
            scene: scene as usize,
            slot: clip.map(|clip| Box::new(SlotEntry { clip, info, env })),
        },
    )
}

/// One of the next slot's clip envelopes (taken by `rl_slot_audio` or `rl_slot_midi`), the
/// points just written at `rl_auto_points_ptr` (frame from the loop's start, value, curve):
/// `code` an automation number (0 the fader, 1 pan, 2.. sends, then devices) or 0xfffe / 0xfffd
/// an audio clip's own volume / pan. `len`: the envelopes' own loop in frames (0: with the
/// clip's).
#[no_mangle]
pub extern "C" fn rl_slot_env(code: u32, len: f64) -> i32 {
    with(|st| {
        let (chunks, _) = st.points.as_chunks::<3>();
        let points: Vec<(u64, f32, f32)> = chunks
            .iter()
            .map(|p| (p[0].max(0.0) as u64, p[1] as f32, p[2] as f32))
            .collect();
        st.points.clear();
        let env = st.slot_env.get_or_insert_with(SlotEnv::default);
        env.len = len.max(0.0) as u64;
        let e = Envelope::with_curves(points);
        match code {
            SLOT_CLIP_GAIN => env.clip_gain = Some(e),
            SLOT_CLIP_PAN => env.clip_pan = Some(e),
            c => match Param::from_index(c as usize) {
                Some(p) if env.params.len() < SLOT_ENV_PARAMS => env.params.push((p, e)),
                _ => return -2,
            },
        }
        0
    })
}

/// Session view: plays slot `scene` of `track`'s table from frame `at`, its loop counted from
/// `origin` (legato; negative for none).
#[no_mangle]
pub extern "C" fn rl_launch_slot(track: u32, scene: u32, at: f64, origin: f64) -> i32 {
    with(|st| {
        send(
            st,
            Command::LaunchSlot {
                track: track as usize,
                scene: scene.min(u16::MAX as u32) as u16,
                at: at.max(0.0) as u64,
                origin: (origin >= 0.0).then_some(origin as u64),
            },
        )
    })
}

/// Session view: Repeat held on slot `scene` of `track` (negative: let go), on lines of
/// `kind` 0 none (a sixteenth), 1 every `value` bars, 2 every `value` beats.
#[no_mangle]
pub extern "C" fn rl_repeat(track: u32, scene: i32, kind: u32, value: f64) -> i32 {
    let quant = match kind {
        1 => Quant::Bars(value.max(1.0) as u32),
        2 => Quant::Beats(value),
        _ => Quant::None,
    };
    with(|st| {
        send(
            st,
            Command::Repeat {
                track: track as usize,
                repeat: u16::try_from(scene).ok().map(|s| (s, quant)),
            },
        )
    })
}

/// How many tempo changes that waited for their frame have come (a scene's tempo landed).
#[no_mangle]
pub extern "C" fn rl_retimed() -> f64 {
    with(|st| st.ctl.status().retimed() as f64)
}

/// Seeds the follow actions' dice.
#[no_mangle]
pub extern "C" fn rl_session_seed(seed: f64) -> i32 {
    with(|st| send(st, Command::SeedSession(seed.max(0.0) as u64)))
}

/// The song's tempo all at once (`Command::Retime`): the grid, and the map written at
/// `rl_tempo_map_ptr` (no points: none). `keep` 1 keeps the music on its beat; `at` (negative:
/// now) waits for the playhead to reach that frame.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rl_retime(
    bpm: f32,
    beats: u32,
    unit: u32,
    offset: f64,
    points: u32,
    meters: u32,
    keep: u32,
    at: f64,
) -> i32 {
    with(|st| {
        let map = tempo_map_of(st, points, meters, offset);
        send(
            st,
            Command::Retime {
                bpm,
                beats,
                unit,
                offset: offset.max(0.0) as u64,
                map,
                keep: keep != 0,
                at: (at >= 0.0).then_some(at as u64),
            },
        )
    })
}

/// Each of the first `tracks` tracks' session as of the last block, `SESSION_FIELDS` numbers
/// a track: flags (1 in the session, 2 playing, 4 something waiting, 8 it is a stop, 16 the
/// engine asked for it, 32 a follow action), launches taken, the playing slot (-1: none or a
/// clip of its own), its loop's base, the frame it started on, the time round it is in (start,
/// frames), the waiting slot (-1) and its frame.
#[no_mangle]
pub extern "C" fn rl_session_ptr(tracks: u32) -> usize {
    with(|st| {
        st.session.resize(tracks as usize * SESSION_FIELDS, 0.0);
        for t in 0..tracks as usize {
            let v = st.ctl.status().session(t);
            st.session[t * SESSION_FIELDS..(t + 1) * SESSION_FIELDS]
                .copy_from_slice(&session_numbers(&v));
        }
        st.session.as_ptr() as usize
    })
}

/// The first `returns` returns' sessions (their envelope clips, Live 13's), as
/// `rl_session_ptr`'s numbers.
#[no_mangle]
pub extern "C" fn rl_return_session_ptr(returns: u32) -> usize {
    with(|st| {
        st.ret_session
            .resize(returns as usize * SESSION_FIELDS, 0.0);
        for r in 0..returns as usize {
            let v = st.ctl.status().session(ripple_engine::RETURN_LANE + r);
            st.ret_session[r * SESSION_FIELDS..(r + 1) * SESSION_FIELDS]
                .copy_from_slice(&session_numbers(&v));
        }
        st.ret_session.as_ptr() as usize
    })
}

/// One session view as `rl_session_ptr`'s numbers.
fn session_numbers(v: &ripple_engine::SessionView) -> [f64; SESSION_FIELDS] {
    let p = v.playing.unwrap_or_default();
    let n = v.next.unwrap_or_default();
    let flags = v.active as u32
        | (v.playing.is_some() as u32) << 1
        | (v.next.is_some() as u32) << 2
        | (n.stop as u32) << 3
        | (n.auto as u32) << 4
        | (n.follow as u32) << 5;
    let scene = |s: Option<u16>| s.map_or(-1.0, |s| s as f64);
    [
        flags as f64,
        v.launches as f64,
        scene(p.scene),
        p.base as f64,
        p.start as f64,
        p.loop_start as f64,
        p.loop_len as f64,
        scene(n.scene),
        n.at as f64,
    ]
}

/// Session view: every track stops its clip and plays the arrangement again.
#[no_mangle]
pub extern "C" fn rl_back_to_arrangement() -> i32 {
    with(|st| send(st, Command::BackToArrangement))
}

fn launch(st: &mut State, track: u32, clip: Option<SessionClip>, at: f64) -> i32 {
    send(
        st,
        Command::Launch {
            track: track as usize,
            clip: clip.map(Box::new),
            at: at.max(0.0) as u64,
        },
    )
}

/// The notes written at `rl_notes_ptr`, taken, with their chances and velocity ranges (packed
/// into the pitch numbers: [`ripple_engine::odds`]).
fn take_notes(st: &mut State) -> (Vec<Note>, Vec<Odds>) {
    let (chunks, _) = st.notes.as_chunks::<4>();
    let (notes, odds) = chunks
        .iter()
        .map(|n| {
            let (pitch, odds) = unpack_odds(n[2]);
            let note = Note {
                start: n[0].max(0.0) as u64,
                len: n[1].max(0.0) as u64,
                pitch,
                velocity: n[3].clamp(0.0, 1.0) as f32,
            };
            (note, odds)
        })
        .unzip();
    st.notes.clear();
    (notes, odds)
}

/// The controller steps written at `rl_controls_ptr`, taken.
fn take_controls(st: &mut State) -> Vec<Control> {
    let (chunks, _) = st.controls.as_chunks::<4>();
    let controls = chunks
        .iter()
        .filter_map(|c| {
            Some(Control {
                at: c[0].max(0.0) as u64,
                kind: EventKind::from_code(c[1] as u32)?,
                number: c[2].clamp(0.0, 127.0) as u8,
                value: c[3] as f32,
            })
        })
        .collect();
    st.controls.clear();
    controls
}

/// Room for `count` points, two f64 each (frame, value): the tempo map's (`rl_tempo_map`).
#[no_mangle]
pub extern "C" fn rl_points_ptr(count: u32) -> usize {
    with(|st| {
        st.points.clear();
        st.points.resize(count as usize * 2, 0.0);
        st.points.as_mut_ptr() as usize
    })
}

/// Room for `count` automation points, three f64 each (frame, value, the curve of the segment
/// to the next point, -1..1, 0 straight); JavaScript writes them, then calls `rl_automation`.
#[no_mangle]
pub extern "C" fn rl_auto_points_ptr(count: u32) -> usize {
    with(|st| {
        st.points.clear();
        st.points.resize(count as usize * 3, 0.0);
        st.points.as_mut_ptr() as usize
    })
}

/// The next clip (`rl_clip_add`, `rl_launch_audio`) fades in and out with equal power (a
/// crossfade) when `power_in` / `power_out` is 1.
#[no_mangle]
pub extern "C" fn rl_clip_fades(power_in: u32, power_out: u32) {
    with(|st| {
        st.shape.0 = power_in != 0;
        st.shape.1 = power_out != 0;
    })
}

/// The next clip's envelope `kind` (0 gain, linear; 1 pan, -1..1) from the points just written
/// at `rl_points_ptr`: frames from the clip's start, value.
#[no_mangle]
pub extern "C" fn rl_clip_env(kind: u32) {
    with(|st| {
        let (chunks, _) = st.points.as_chunks::<2>();
        let points: Vec<(u64, f32)> = chunks
            .iter()
            .map(|p| (p[0].max(0.0) as u64, p[1] as f32))
            .collect();
        st.points.clear();
        if kind == 0 {
            st.shape.2 = points;
        } else {
            st.shape.3 = points;
        }
    })
}

/// The hits of the next warped clip (`rl_clip_warp`): the first number of each pair just
/// written at `rl_points_ptr`, source frames. Beats cuts there; Complex starts its phases
/// afresh there.
#[no_mangle]
pub extern "C" fn rl_clip_warp_marks() {
    with(|st| {
        let (chunks, _) = st.points.as_chunks::<2>();
        st.warp_marks = chunks.iter().map(|p| p[0]).collect();
        st.points.clear();
    })
}

/// How the next warped clip (`rl_clip_warp`) sounds: Beats' `envelope` (0..1), a transposition
/// in semitones (Beats, Complex, Complex Pro) and the formants Complex Pro keeps (0..1).
#[no_mangle]
pub extern "C" fn rl_clip_warp_sound(envelope: f32, transpose: f32, formants: f32) {
    with(|st| {
        st.warp_sound = ripple_engine::stretch::Sound::transposed(envelope, transpose, formants);
    })
}

/// The next clip (`rl_clip_add`) is warped. `mode` 0..3 or 6 (Beats, Tones, Complex, Re-Pitch,
/// Complex Pro): warped in the engine as it plays, from the clip's sample (its recording), with
/// the points just written at `rl_points_ptr` (beats from `beat0`, the song beat of the
/// recording's first frame, to frames of the recording), playing from song beat `from_beat` to
/// `to_beat`, with the hits and sound `rl_clip_warp_marks` and `rl_clip_warp_sound` gave (taken
/// here). 4 is the page's render (an export's), which moves with its beat when the tempo
/// changes; 5 is a new render of a clip that plays, swapping in for its old one (the same clip
/// number) on the next bar line.
#[no_mangle]
pub extern "C" fn rl_clip_warp(mode: u32, beat0: f64, from_beat: f64, to_beat: f64) {
    use ripple_engine::stretch::{ClipWarp, Mode};
    with(|st| {
        let (chunks, _) = st.points.as_chunks::<2>();
        let points: Vec<(f64, f64)> = chunks.iter().map(|p| (p[0], p[1])).collect();
        st.points.clear();
        let marks = std::mem::take(&mut st.warp_marks);
        let sound = std::mem::take(&mut st.warp_sound);
        let live = mode != 4 && mode != 5 && points.len() >= 2;
        st.warp = Some(Box::new(if live {
            ClipWarp::live(Mode::from_index(mode), beat0, &points, from_beat, to_beat)
                .with_marks(&marks)
                .with_sound(sound)
        } else if mode == 5 {
            ClipWarp::rendered().swapping()
        } else {
            ClipWarp::rendered()
        }));
    })
}

fn take_shape(st: &mut State) -> Option<Arc<ClipShape>> {
    let (a, b, g, p) = std::mem::take(&mut st.shape);
    ClipShape::make(a, b, g, p)
}

/// Taps the tracks just written at `rl_points_ptr` (the first number of each pair: a track,
/// return r as 0x1000 + r) after their faders, for stems in one pass: after each
/// `rl_process`, `rl_tap_ptr(i, ch)` holds tap i's block. None takes the taps off.
#[no_mangle]
pub extern "C" fn rl_taps() -> i32 {
    with(|st| {
        let (chunks, _) = st.points.as_chunks::<2>();
        let lanes: Vec<usize> = chunks.iter().map(|p| p[0].max(0.0) as usize).collect();
        st.points.clear();
        if lanes.is_empty() {
            st.taps.clear();
            return send(st, Command::SetTaps(None));
        }
        let taps = Taps::new(&lanes, st.out[0].len());
        st.taps = (0..taps.len())
            .map(|i| [taps.ptr(i, 0) as usize, taps.ptr(i, 1) as usize])
            .collect();
        send(st, Command::SetTaps(Some(Box::new(taps))))
    })
}

/// Where tap `i`'s channel `ch` (0 left, 1 right) is: the last `rl_process` block's frames.
#[no_mangle]
pub extern "C" fn rl_tap_ptr(i: u32, ch: u32) -> usize {
    with(|st| {
        st.taps
            .get(i as usize)
            .map_or(0, |p| p[(ch as usize).min(1)])
    })
}

/// How late the master's output is against the timeline, frames: the tracks' compensated
/// delays and the master chain's own (`which` 0), the master chain's alone (1), or how late a
/// stem tapped on track `lane` is (2: where it meets the mix). An export renders that much
/// longer and skips it, so it starts on time. Read once the song's commands are in.
#[no_mangle]
pub extern "C" fn rl_render_latency(which: u32, lane: u32) -> u32 {
    with(|st| match which {
        0 => st.engine.render_latency(),
        1 => st.engine.master_latency(),
        _ => st.engine.tap_latency(lane as usize),
    })
}

/// Automates `param` of `track` (0 the fader, 1 pan, 2.. the sends, then the devices'
/// parameters in `DeviceParam::ALL` order) with the points just
/// written at `rl_auto_points_ptr`; none takes the automation off.
#[no_mangle]
pub extern "C" fn rl_automation(track: u32, param: u32) -> i32 {
    with(|st| {
        let Some(param) = Param::from_index(param as usize) else {
            st.points.clear();
            return -2;
        };
        let (chunks, _) = st.points.as_chunks::<3>();
        let points: Vec<(u64, f32, f32)> = chunks
            .iter()
            .map(|p| (p[0].max(0.0) as u64, p[1] as f32, p[2] as f32))
            .collect();
        st.points.clear();
        let envelope = (!points.is_empty()).then(|| Arc::new(Envelope::with_curves(points)));
        send(
            st,
            Command::SetAutomation {
                track: track as usize,
                param,
                envelope,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_midi_clip_remove(track: u32, clip: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::RemoveMidiClip {
                track: track as usize,
                id: clip,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_midi_clip_move(track: u32, clip: u32, start: f64) -> i32 {
    with(|st| {
        send(
            st,
            Command::MoveMidiClip {
                track: track as usize,
                id: clip,
                start: start.max(0.0) as u64,
            },
        )
    })
}

/// Turns a track's instrument off (an audio track again).
#[no_mangle]
pub extern "C" fn rl_instrument_off(track: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetInstrument {
                track: track as usize,
                synth: None,
            },
        )
    })
}

/// Makes a track an instrument track with the built-in synth. `p` points at 20 f32 settings,
/// in this order: osc1 wave, osc2 wave (0 sine, 1 triangle, 2 saw, 3 square), osc2 semitones,
/// osc2 cents, osc2 mix, sub, cutoff, resonance, filter env (octaves), velocity to filter,
/// amp attack, decay, sustain, release, filter attack, decay, sustain, release, gain dB, unused.
/// Write them at `rl_synth_ptr()`.
#[no_mangle]
pub extern "C" fn rl_instrument(track: u32) -> i32 {
    with(|st| {
        let p = st.synth;
        let synth = SynthSettings {
            osc1: Wave::from_index(p[0] as u32),
            osc2: Wave::from_index(p[1] as u32),
            osc2_semis: p[2],
            osc2_cents: p[3],
            osc2_mix: p[4],
            sub: p[5],
            cutoff: p[6],
            resonance: p[7],
            filter_env: p[8],
            velocity_filter: p[9],
            amp: Adsr {
                attack_ms: p[10],
                decay_ms: p[11],
                sustain: p[12],
                release_ms: p[13],
            },
            filter: Adsr {
                attack_ms: p[14],
                decay_ms: p[15],
                sustain: p[16],
                release_ms: p[17],
            },
            gain_db: p[18],
        };
        send(
            st,
            Command::SetInstrument {
                track: track as usize,
                synth: Some(synth),
            },
        )
    })
}

/// Where to write the 20 synth settings for `rl_instrument`.
#[no_mangle]
pub extern "C" fn rl_synth_ptr() -> usize {
    with(|st| st.synth.as_mut_ptr() as usize)
}

#[no_mangle]
pub extern "C" fn rl_note_on(track: u32, pitch: u32, velocity: f32) -> i32 {
    with(|st| {
        send(
            st,
            Command::NoteOn {
                track: track as usize,
                pitch: pitch.min(127) as u8,
                velocity,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_note_off(track: u32, pitch: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::NoteOff {
                track: track as usize,
                pitch: pitch.min(127) as u8,
            },
        )
    })
}

// ---- The Sampler and the Drum Rack ----

/// Which built-in instrument plays a track's notes: 0 the synth, 1 the Sampler, 2 the Drum
/// Rack, 3 Wavetable, 4 Drift, 5 FM (the track must be an instrument track, `rl_instrument`).
#[no_mangle]
pub extern "C" fn rl_instrument_kind(track: u32, kind: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetInstrumentKind {
                track: track as usize,
                kind: Kind::from_index(kind),
            },
        )
    })
}

/// The sample a staging id holds once committed (`Err` with -2 if it isn't ready); -1 for none.
fn ready(st: &State, sample: i32) -> Result<Option<Arc<Sample>>, i32> {
    if sample < 0 {
        return Ok(None);
    }
    match st.samples.get(sample as usize) {
        Some(Slot::Ready(s)) => Ok(Some(s.clone())),
        _ => Err(-2),
    }
}

fn adsr_at(p: &[f32]) -> Adsr {
    Adsr {
        attack_ms: p[0],
        decay_ms: p[1],
        sustain: p[2],
        release_ms: p[3],
    }
}

/// Where to write the 25 Sampler settings for `rl_sampler`, in this order: root note,
/// transpose (semitones), fine (cents), start, end (0..1 of the sample), loop on (0/1), loop
/// start, loop end, one-shot (0/1), amp attack, decay (ms), sustain (0..1), release (ms),
/// velocity to volume (0..1), filter (0 off, 1 low-pass, 2 high-pass), cutoff (Hz),
/// resonance, filter envelope (octaves), filter attack, decay, sustain, release, gain (dB), pan,
/// loop crossfade (0..1 of the loop).
#[no_mangle]
pub extern "C" fn rl_sampler_ptr() -> usize {
    with(|st| st.sampler.as_mut_ptr() as usize)
}

/// Gives a track's Sampler the settings written at `rl_sampler_ptr`.
#[no_mangle]
pub extern "C" fn rl_sampler(track: u32) -> i32 {
    with(|st| {
        let p = st.sampler;
        let settings = SamplerSettings {
            root: p[0].clamp(0.0, 127.0) as u8,
            transpose: p[1],
            fine: p[2],
            start: p[3],
            end: p[4],
            loop_on: p[5] != 0.0,
            loop_start: p[6],
            loop_end: p[7],
            one_shot: p[8] != 0.0,
            amp: adsr_at(&p[9..13]),
            velocity: p[13],
            filter: FilterKind::from_index(p[14] as u32),
            cutoff: p[15],
            resonance: p[16],
            filter_env: p[17],
            filter_adsr: adsr_at(&p[18..22]),
            gain_db: p[22],
            pan: p[23],
            loop_xfade: p[24],
        };
        send(
            st,
            Command::SetSampler {
                track: track as usize,
                settings,
            },
        )
    })
}

/// Loads a committed sample (an id from `rl_sample_new`) into a track's Sampler, or empties it
/// (-1). Returns 0, -1 if the queue is full, -2 if the sample isn't ready.
#[no_mangle]
pub extern "C" fn rl_sampler_sample(track: u32, sample: i32) -> i32 {
    with(|st| match ready(st, sample) {
        Ok(sample) => send(
            st,
            Command::SetSamplerSample {
                track: track as usize,
                sample,
            },
        ),
        Err(e) => e,
    })
}

/// Loads a committed sample (an id from `rl_sample_new`) into a track's registered instrument
/// with this code (the Granulator's), or empties it (-1). Returns 0, -1 if the queue is full,
/// -2 if the sample isn't ready.
#[no_mangle]
pub extern "C" fn rl_instrument_sample(track: u32, code: u32, sample: i32) -> i32 {
    with(|st| match ready(st, sample) {
        Ok(sample) => send(
            st,
            Command::SetInstrumentSample {
                track: track as usize,
                code: code.min(255) as u8,
                sample,
            },
        ),
        Err(e) => e,
    })
}

/// Where to write the 9 zone settings for `rl_sampler_zone`, in this order: lowest key,
/// highest key, lowest velocity, highest velocity (1..127), root key, start, end (0..1 of its
/// sample), tune (semitones), gain (dB).
#[no_mangle]
pub extern "C" fn rl_sampler_zone_ptr() -> usize {
    with(|st| st.zone.as_mut_ptr() as usize)
}

/// Gives Sampler zone `zone` (0..32) of a track the settings at `rl_sampler_zone_ptr`.
#[no_mangle]
pub extern "C" fn rl_sampler_zone(track: u32, zone: u32) -> i32 {
    with(|st| {
        let p = st.zone;
        let key = |x: f32| x.clamp(0.0, 127.0) as u8;
        let settings = ZoneSettings {
            lo: key(p[0]),
            hi: key(p[1]),
            vlo: key(p[2]),
            vhi: key(p[3]),
            root: key(p[4]),
            start: p[5],
            end: p[6],
            tune: p[7],
            gain_db: p[8],
        };
        send(
            st,
            Command::SetSamplerZone {
                track: track as usize,
                zone: zone as usize,
                settings,
            },
        )
    })
}

/// Loads a committed sample into a Sampler zone, or empties it (-1). Returns as
/// `rl_sampler_sample`.
#[no_mangle]
pub extern "C" fn rl_sampler_zone_sample(track: u32, zone: u32, sample: i32) -> i32 {
    with(|st| match ready(st, sample) {
        Ok(sample) => send(
            st,
            Command::SetSamplerZoneSample {
                track: track as usize,
                zone: zone as usize,
                sample,
            },
        ),
        Err(e) => e,
    })
}

/// Where to write the 12 pad settings for `rl_pad`, in this order: gain (dB), pan, tune
/// (semitones), attack, decay (ms), sustain (0..1), release (ms), one-shot (0/1), choke group
/// (0 none, 1..16), velocity to volume (0..1), start, end (0..1 of the sample).
#[no_mangle]
pub extern "C" fn rl_pad_ptr() -> usize {
    with(|st| st.pad.as_mut_ptr() as usize)
}

/// Gives Drum Rack pad `pad` (0..16, notes 36..52) of a track the settings at `rl_pad_ptr`.
#[no_mangle]
pub extern "C" fn rl_pad(track: u32, pad: u32) -> i32 {
    with(|st| {
        let p = st.pad;
        let settings = PadSettings {
            gain_db: p[0],
            pan: p[1],
            tune: p[2],
            amp: adsr_at(&p[3..7]),
            one_shot: p[7] != 0.0,
            choke: p[8].clamp(0.0, 16.0) as u8,
            velocity: p[9],
            start: p[10],
            end: p[11],
        };
        send(
            st,
            Command::SetDrumPad {
                track: track as usize,
                pad: pad as usize,
                settings,
            },
        )
    })
}

/// Loads a committed sample into a Drum Rack pad, or empties it (-1). Returns as
/// `rl_sampler_sample`.
#[no_mangle]
pub extern "C" fn rl_pad_sample(track: u32, pad: u32, sample: i32) -> i32 {
    with(|st| match ready(st, sample) {
        Ok(sample) => send(
            st,
            Command::SetDrumPadSample {
                track: track as usize,
                pad: pad as usize,
                sample,
            },
        ),
        Err(e) => e,
    })
}

/// Plays a note on a track's instrument at once, armed or not (velocity 0 lets it go): a click
/// on a pad.
#[no_mangle]
pub extern "C" fn rl_audition(track: u32, pitch: u32, velocity: f32) -> i32 {
    with(|st| {
        send(
            st,
            Command::Audition {
                track: track as usize,
                pitch: pitch.min(127) as u8,
                velocity,
            },
        )
    })
}

/// The Drum Rack pads a track started since the last read, one bit a pad (bit 0: note 36).
#[no_mangle]
pub extern "C" fn rl_track_pads(track: u32) -> u32 {
    with(|st| st.ctl.status().take_track_pads(track as usize))
}

// ---- Warping (in a worker, not on the audio thread; no rl_init needed) ----

#[derive(Default)]
struct Warp {
    /// Planar stereo in (left, then right).
    input: Vec<f32>,
    /// The result, left and right.
    out: [Vec<f32>; 2],
    /// A warp map's points for `rl_warp_render`: output frame, source frame.
    points: Vec<f64>,
    /// Source frames of the hits, for `rl_warp_render`.
    marks: Vec<f64>,
    /// What `rl_transients` found.
    found: Vec<u32>,
    /// The next `rl_warp_render`'s transposition (semitones) and formants (0..1).
    transpose: f32,
    formants: f32,
    /// What `rl_auto_warp` found: (second, beat) pairs.
    markers: Vec<f64>,
}

thread_local! {
    static WARP: RefCell<Warp> = RefCell::new(Warp::default());
}

/// Room for `frames` of planar stereo (left, then right) to stretch or measure.
#[no_mangle]
pub extern "C" fn rl_warp_in(frames: u32) -> usize {
    WARP.with(|w| {
        let mut w = w.borrow_mut();
        w.input.clear();
        w.input.resize(frames as usize * 2, 0.0);
        w.input.as_mut_ptr() as usize
    })
}

/// Stretches what was written at `rl_warp_in` by `factor`, keeping the pitch. Returns the new
/// length in frames; read it at `rl_warp_out(0|1)`.
#[no_mangle]
pub extern "C" fn rl_stretch(factor: f64) -> u32 {
    WARP.with(|w| {
        let mut w = w.borrow_mut();
        let n = w.input.len() / 2;
        let (l, r) = ripple_engine::stretch::stretch(&w.input[..n], &w.input[n..], factor);
        let frames = l.len() as u32;
        w.out = [l, r];
        frames
    })
}

#[no_mangle]
pub extern "C" fn rl_warp_out(channel: u32) -> usize {
    WARP.with(|w| w.borrow().out[channel.min(1) as usize].as_ptr() as usize)
}

/// Room for `count` warp-map points, two f64 each (output frame, source frame).
#[no_mangle]
pub extern "C" fn rl_warp_points_ptr(count: u32) -> usize {
    WARP.with(|w| {
        let mut w = w.borrow_mut();
        w.points.clear();
        w.points.resize(count as usize * 2, 0.0);
        w.points.as_mut_ptr() as usize
    })
}

/// Room for `count` hits (source frames, f64) for `rl_warp_render`.
#[no_mangle]
pub extern "C" fn rl_warp_marks_ptr(count: u32) -> usize {
    WARP.with(|w| {
        let mut w = w.borrow_mut();
        w.marks.clear();
        w.marks.resize(count as usize, 0.0);
        w.marks.as_mut_ptr() as usize
    })
}

/// Renders output frames `from..to` of what was written at `rl_warp_in` through the warp map at
/// `rl_warp_points_ptr`, in `mode` (0 Beats, 1 Tones, 2 Complex, 3 Re-Pitch, 6 Complex Pro),
/// transposed as `rl_warp_sound` last said, with the hits at
/// `rl_warp_marks_ptr` and, for Beats, `envelope` (0..1). Returns the frames made; read them at
/// `rl_warp_out(0|1)`.
#[no_mangle]
pub extern "C" fn rl_warp_render(mode: u32, from: f64, to: f64, envelope: f32) -> u32 {
    WARP.with(|w| {
        let mut w = w.borrow_mut();
        let n = w.input.len() / 2;
        let (ch, rest) = w.input.split_at(n);
        let (pts, _) = w.points.as_chunks::<2>();
        let map = ripple_engine::stretch::WarpMap::new(
            &pts.iter().map(|p| (p[0], p[1])).collect::<Vec<_>>(),
        );
        let (from, to) = (from.max(0.0) as usize, to.max(0.0) as usize);
        let sound = ripple_engine::stretch::Sound::transposed(envelope, w.transpose, w.formants);
        let (l, r) = ripple_engine::stretch::render_sound(
            ch,
            rest,
            &map,
            ripple_engine::stretch::Mode::from_index(mode),
            from,
            to.max(from),
            &w.marks,
            sound,
        );
        let frames = l.len() as u32;
        w.out = [l, r];
        frames
    })
}

/// The transposition (semitones; Beats, Complex and Complex Pro) and the formants Complex Pro
/// keeps (0..1) of the renders that follow.
#[no_mangle]
pub extern "C" fn rl_warp_sound(transpose: f32, formants: f32) {
    WARP.with(|w| {
        let mut w = w.borrow_mut();
        w.transpose = transpose;
        w.formants = formants;
    })
}

/// Auto-warp of a long recording written at `rl_warp_in`: warp markers on the first beat of
/// each bar of `beats_per_bar` (`bpm` the recording's tempo, 0: found), moved onto the hits at
/// `rl_warp_marks_ptr`. Returns how many; they are at `rl_auto_warp_ptr` as (second, beat)
/// pairs of f64. None for a recording under 30 s or with no clear beat.
#[no_mangle]
pub extern "C" fn rl_auto_warp(bpm: f32, beats_per_bar: u32) -> u32 {
    WARP.with(|w| {
        let mut w = w.borrow_mut();
        let n = w.input.len() / 2;
        let hits: Vec<u32> = w.marks.iter().map(|&m| m.max(0.0) as u32).collect();
        let found = ripple_engine::autowarp::markers(
            &w.input[..n],
            &w.input[n..],
            (bpm > 0.0).then_some(bpm),
            beats_per_bar.max(1) as usize,
            &hits,
        );
        w.markers = found.iter().flat_map(|&(s, b)| [s, b]).collect();
        found.len() as u32
    })
}

#[no_mangle]
pub extern "C" fn rl_auto_warp_ptr() -> usize {
    WARP.with(|w| w.borrow().markers.as_ptr() as usize)
}

/// Finds the hits in what was written at `rl_warp_in`; returns how many. Their frames (u32) are
/// at `rl_transients_ptr`.
#[no_mangle]
pub extern "C" fn rl_transients() -> u32 {
    WARP.with(|w| {
        let mut w = w.borrow_mut();
        let n = w.input.len() / 2;
        w.found = ripple_engine::stretch::transients(&w.input[..n], &w.input[n..]);
        w.found.len() as u32
    })
}

#[no_mangle]
pub extern "C" fn rl_transients_ptr() -> usize {
    WARP.with(|w| w.borrow().found.as_ptr() as usize)
}

/// The tempo of what was written at `rl_warp_in`, in bpm, or 0 when it has no clear beat.
#[no_mangle]
pub extern "C" fn rl_detect_tempo() -> f32 {
    WARP.with(|w| {
        let w = w.borrow();
        let n = w.input.len() / 2;
        ripple_engine::stretch::detect_tempo(
            &w.input[..n],
            &w.input[n..],
            ripple_engine::SAMPLE_RATE,
        )
        .unwrap_or(0.0)
    })
}

// ---- Instruments round three: Drift and FM ----

/// Where to write the Drift or FM synth's settings for `rl_drift` / `rl_fm` (in the order
/// `DriftSettings::from_floats` / `FmSettings::from_floats` read).
#[no_mangle]
pub extern "C" fn rl_synth2_ptr() -> usize {
    with(|st| st.synth2.as_mut_ptr() as usize)
}

/// Gives a track's Drift synth the settings written at `rl_synth2_ptr`.
#[no_mangle]
pub extern "C" fn rl_drift(track: u32) -> i32 {
    with(|st| {
        let settings = Box::new(ripple_engine::drift::DriftSettings::from_floats(&st.synth2));
        send(
            st,
            Command::SetDrift {
                track: track as usize,
                settings,
            },
        )
    })
}

/// Gives a track's FM synth the settings written at `rl_synth2_ptr`.
#[no_mangle]
pub extern "C" fn rl_fm(track: u32) -> i32 {
    with(|st| {
        let settings = Box::new(ripple_engine::fm::FmSettings::from_floats(&st.synth2));
        send(
            st,
            Command::SetFm {
                track: track as usize,
                settings,
            },
        )
    })
}

// ---- The Wavetable synth ----

/// Where to write the Wavetable synth's settings for `rl_wavetable` (`WAVETABLE_FLOATS`
/// numbers, in the order `WavetableSettings::from_floats` reads).
#[no_mangle]
pub extern "C" fn rl_wavetable_ptr() -> usize {
    with(|st| st.wavetable.as_mut_ptr() as usize)
}

/// Gives a track's Wavetable synth the settings written at `rl_wavetable_ptr`.
#[no_mangle]
pub extern "C" fn rl_wavetable(track: u32) -> i32 {
    with(|st| {
        let settings = Box::new(WavetableSettings::from_floats(&st.wavetable));
        send(
            st,
            Command::SetWavetable {
                track: track as usize,
                settings,
            },
        )
    })
}

/// Puts built-in table `index` (`wavetable::BUILTINS`) on oscillator `osc` (0 or 1) of a
/// track's Wavetable synth. Each built-in is made once and shared. -2 for no such table.
#[no_mangle]
pub extern "C" fn rl_wavetable_builtin(track: u32, osc: u32, index: u32) -> i32 {
    with(|st| {
        let Some(table) = Wavetable::shared(index as usize) else {
            return -2;
        };
        send(
            st,
            Command::SetWavetableTable {
                track: track as usize,
                osc: osc as usize,
                table: Some(table),
            },
        )
    })
}

/// Makes a table from a committed sample (its left channel: cycles of 2048 samples, a
/// wavetable WAV) and puts it on oscillator `osc`. Returns as `rl_sampler_sample`.
#[no_mangle]
pub extern "C" fn rl_wavetable_sample(track: u32, osc: u32, sample: i32) -> i32 {
    with(|st| match ready(st, sample) {
        Ok(Some(s)) => {
            let table = Arc::new(Wavetable::from_samples(&s.left));
            send(
                st,
                Command::SetWavetableTable {
                    track: track as usize,
                    osc: osc as usize,
                    table: Some(table),
                },
            )
        }
        Ok(None) => -2,
        Err(e) => e,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_a_staged_sample_through_the_exports() {
        rl_init(128, 4, 4, 0);
        let id = rl_sample_new(256);
        for ch in 0..2 {
            let p = rl_sample_ptr(id, ch) as *mut f32;
            assert_ne!(p as usize, 0);
            // SAFETY: the staging buffer has 256 frames.
            unsafe { std::slice::from_raw_parts_mut(p, 256).fill(0.5) };
        }
        assert_eq!(
            rl_clip_add(0, 1, id, 0.0, 0.0, 256.0, 1.0, 0, 0),
            -2,
            "not committed yet"
        );
        assert_eq!(rl_sample_commit(id), 0);
        assert_eq!(rl_clip_add(0, 1, id, 0.0, 0.0, 256.0, 1.0, 0, 0), 0);
        rl_sample_free(id);
        rl_play();
        rl_process(128);
        rl_process(128);
        // SAFETY: the output buffers hold max_block frames.
        let out = unsafe { std::slice::from_raw_parts(rl_out_ptr(0) as *const f32, 128) };
        // Centre pan is constant power: 0.5 · cos(π/4) on each side.
        assert!((out[10] - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
        assert_eq!(rl_position(), 256.0);
        assert!(rl_track_peak(0) > 0.3);
        // Both master channels report, read in order 0 then 1.
        assert!(rl_master_peak(0) > 0.3);
        assert!(rl_master_peak(1) > 0.3);
        assert_eq!(rl_master_peak(1), 0.0, "taken");

        // Recording: track 1 armed on input 0, record on, one block of input.
        rl_track_input(1, 0, 0);
        rl_track_arm(1, 1);
        rl_track_monitor(1, 2);
        rl_recording(1);
        rl_process(16); // commands apply
                        // SAFETY: the input buffer holds two channels of max_block frames.
        unsafe { std::slice::from_raw_parts_mut(rl_input_ptr() as *mut f32, 64).fill(0.75) };
        rl_process_in(64, 1);
        assert_eq!(rl_takes(), 1);
        assert_eq!(rl_take_track(0), 1);
        assert_eq!(rl_take_frames(0), 64);
        assert_eq!(rl_take_start(0), 256.0 + 16.0);
        // SAFETY: take 0 has 64 frames.
        let take = unsafe { std::slice::from_raw_parts(rl_take_ptr(0, 1) as *const f32, 64) };
        assert_eq!(take[63], 0.75);
        rl_takes_clear();
        assert_eq!(rl_takes(), 0);

        // Effects: every export is accepted, and a send makes the reverb return sound.
        assert_eq!(
            rl_track_eq(0, 1, 30.0, 120.0, 2.0, 1000.0, -3.0, 0.9, 8000.0, 1.0),
            0
        );
        assert_eq!(rl_track_comp(0, 1, -20.0, 4.0, 10.0, 100.0, 6.0, 0.0), 0);
        assert_eq!(rl_track_send(0, 0, 1.0), 0);
        assert_eq!(rl_return(0, 1.0, 0.0, 0), 0);
        // Return A's reverb and B's delay: the devices every track has, all wet.
        let effect = |track: u32, device: u32, v: &[f32]| {
            // SAFETY: the settings buffer holds EFFECT_FLOATS floats.
            let p = unsafe {
                std::slice::from_raw_parts_mut(rl_effect_ptr() as *mut f32, EFFECT_FLOATS)
            };
            p[..v.len()].copy_from_slice(v);
            rl_track_effect(track, device)
        };
        assert_eq!(effect(0x1000, 6, &[1.0, 0.5, 0.5, 1.0, 0.0, 1.0]), 0);
        assert_eq!(
            effect(0x1001, 7, &[1.0, 1.0, 0.5, 375.0, 0.3, 1.0, 5000.0, 1.0]),
            0
        );
        rl_seek(0.0);
        // The reverb's shortest comb is about 1200 frames.
        for _ in 0..16 {
            rl_process(128);
        }
        assert!(rl_return_peak(0) > 0.0);
        assert!(rl_track_reduction(0) > 0.0);

        // Return tracks by their track numbers: a pre-fader send to return F, which runs an
        // EQ and its reverb; a return sends only forward.
        let f = 0x1000 + 5;
        assert_eq!(rl_track_send(0, 5, 1.0), 0);
        assert_eq!(rl_send_pre(0, 5, 1), 0);
        assert_eq!(rl_track_chain(f, (1 | (6 << 4)) as f64, 0.0, 2), 0);
        assert_eq!(effect(f, 6, &[1.0, 0.5, 0.5, 1.0, 0.0, 0.7]), 0);
        assert_eq!(
            effect(f, 7, &[1.0, 1.0, 0.5, 375.0, 0.3, 0.0, 5000.0, 1.0]),
            0
        );
        assert_eq!(rl_track_gain(f, 0.8), 0);
        assert_eq!(rl_track_send(f, 6, 0.5), 0);
        rl_seek(0.0);
        for _ in 0..16 {
            rl_process(128);
        }
        // Its meter, read as the track it is (rl_return_peak(5) reads the same one).
        assert!(rl_track_peak(f) > 0.0);

        // The master chain: EQ and glue compressor by the MASTER track number, the limiter, and
        // the loudness readouts.
        assert_eq!(
            rl_track_eq(MASTER, 1, 0.0, 120.0, 1.0, 1000.0, 0.0, 0.9, 8000.0, 0.0),
            0
        );
        assert_eq!(
            rl_track_comp(MASTER, 1, -10.0, 2.0, 10.0, 100.0, 6.0, 0.0),
            0
        );
        assert_eq!(rl_limiter(1, 3.0, -1.0, 100.0), 0);
        rl_process(64);
        assert!(rl_master_reduction(0) >= 0.0 && rl_master_reduction(1) >= 0.0);
        assert!(rl_loudness(2) <= 0.0 || rl_loudness(2).is_infinite());
        assert_eq!(rl_loudness_reset(), 0);
        assert_eq!(rl_limiter(0, 0.0, -1.0, 100.0), 0);

        // Measuring a render: a second of a -20 dBFS tone in both channels is -20 LUFS.
        let n = 48_000;
        // SAFETY: room for n frames in each of two channels.
        let buf = unsafe {
            std::slice::from_raw_parts_mut(rl_analyse_ptr(n) as *mut f32, 2 * n as usize)
        };
        for (i, x) in buf.iter_mut().enumerate() {
            let t = (i % n as usize) as f32 / 48_000.0;
            *x = 0.1 * (std::f32::consts::TAU * 997.0 * t).sin();
        }
        rl_analyse();
        assert!((rl_analysed(0) + 20.0).abs() < 0.2, "{}", rl_analysed(0));
        assert!((rl_analysed(1) - 0.1).abs() < 0.01);

        // Automation: two points on track 0's fader, then taken off again.
        // SAFETY: two points, three f64 each (the first segment curved).
        let pts = unsafe { std::slice::from_raw_parts_mut(rl_auto_points_ptr(2) as *mut f64, 6) };
        pts.copy_from_slice(&[0.0, 0.0, 0.5, 4800.0, 1.0, 0.0]);
        assert_eq!(rl_automation(0, 0), 0);
        rl_auto_points_ptr(0);
        assert_eq!(rl_automation(0, 0), 0);

        // An instrument track: a MIDI clip of one note through the synth.
        // SAFETY: 20 settings at rl_synth_ptr.
        let p = unsafe { std::slice::from_raw_parts_mut(rl_synth_ptr() as *mut f32, 20) };
        p.copy_from_slice(&[
            2.0, 2.0, 0.0, 7.0, 0.5, 0.0, 3000.0, 0.2, 1.0, 0.5, 2.0, 200.0, 0.8, 100.0, 2.0,
            300.0, 0.3, 200.0, 0.0, 0.0,
        ]);
        assert_eq!(rl_instrument(2), 0);
        // SAFETY: one note, four f64.
        let n = unsafe { std::slice::from_raw_parts_mut(rl_notes_ptr(1) as *mut f64, 4) };
        n.copy_from_slice(&[0.0, 4800.0, 60.0, 0.9]);
        assert_eq!(rl_midi_clip_add(2, 1, 0.0, 9600.0), 0);
        rl_seek(0.0);
        for _ in 0..8 {
            rl_process(128);
        }
        assert!(rl_track_peak(2) > 0.01, "the synth played");
        assert_eq!(rl_midi_clip_move(2, 1, 100.0), 0);
        assert_eq!(rl_midi_clip_remove(2, 1), 0);
        assert_eq!(rl_instrument_off(2), 0);
        assert_eq!(rl_note_on(2, 60, 1.0), 0);
        assert_eq!(rl_note_off(2, 60), 0);
        assert_eq!(rl_control(2, 1, 0, 0.5), 0);
        assert_eq!(rl_control(2, 0, 64, 1.0), 0);
        assert_eq!(rl_control(2, 9, 0, 1.0), -2, "no such kind");
        // A clip with a bend lane and a sustain lane.
        // SAFETY: one note, four f64.
        let n = unsafe { std::slice::from_raw_parts_mut(rl_notes_ptr(1) as *mut f64, 4) };
        n.copy_from_slice(&[0.0, 4800.0, 60.0, 0.8]);
        // SAFETY: two steps, four f64 each.
        let k = unsafe { std::slice::from_raw_parts_mut(rl_controls_ptr(2) as *mut f64, 8) };
        k.copy_from_slice(&[0.0, 1.0, 0.0, -0.5, 100.0, 0.0, 64.0, 1.0]);
        assert_eq!(rl_midi_clip_add(2, 7, 0.0, 9600.0), 0);
        assert_eq!(rl_midi_clip_remove(2, 7), 0);

        // Session view: a sample looped on track 3, a loop of notes on track 2, a stop, and
        // back to the arrangement.
        let id = rl_sample_new(64);
        for ch in 0..2 {
            // SAFETY: the staging buffer has 64 frames.
            unsafe {
                std::slice::from_raw_parts_mut(rl_sample_ptr(id, ch) as *mut f32, 64).fill(0.5)
            };
        }
        rl_sample_commit(id);
        assert_eq!(
            rl_launch_audio(3, 99, 0.0, 32.0, 1.0, 0, 0, 64.0, 0.0, -1.0),
            -2
        );
        assert_eq!(
            rl_launch_audio(3, id, 0.0, 32.0, 1.0, 0, 0, 64.0, 0.0, 32.0),
            0
        );
        // SAFETY: one note, four f64.
        let n = unsafe { std::slice::from_raw_parts_mut(rl_notes_ptr(1) as *mut f64, 4) };
        n.copy_from_slice(&[0.0, 100.0, 64.0, 0.9]);
        assert_eq!(rl_launch_midi(2, 4800.0, 4800.0, 0.0, -1.0), 0);
        for _ in 0..4 {
            rl_process(128);
        }
        assert!(rl_track_peak(3) > 0.3, "the loop played");
        assert_eq!(rl_launch_stop(3, 0.0), 0);
        assert_eq!(rl_back_to_arrangement(), 0);
        rl_process(128);
        // A Drum Rack on track 3: a pad from a staged sample, auditioned; it lights.
        assert_eq!(rl_instrument(3), 0);
        assert_eq!(rl_instrument_kind(3, 2), 0);
        let kick = rl_sample_new(4800);
        assert_eq!(rl_pad_sample(3, 0, kick as i32), -2, "not committed yet");
        for ch in 0..2 {
            // SAFETY: the staging buffer has 4800 frames.
            unsafe { std::slice::from_raw_parts_mut(rl_sample_ptr(kick, ch) as *mut f32, 4800) }
                .fill(0.5);
        }
        assert_eq!(rl_sample_commit(kick), 0);
        assert_eq!(rl_pad_sample(3, 0, kick as i32), 0);
        // SAFETY: 12 settings at rl_pad_ptr.
        let p = unsafe { std::slice::from_raw_parts_mut(rl_pad_ptr() as *mut f32, 12) };
        p.copy_from_slice(&[
            0.0, 0.0, 0.0, 0.1, 1000.0, 1.0, 60.0, 1.0, 0.0, 0.5, 0.0, 1.0,
        ]);
        assert_eq!(rl_pad(3, 0), 0);
        rl_stop();
        rl_track_peak(3);
        assert_eq!(rl_audition(3, 36, 1.0), 0);
        rl_process(128);
        rl_process(128);
        assert!(rl_track_peak(3) > 0.1, "the pad played");
        assert_eq!(rl_track_pads(3), 1);
        // The Sampler on the same track.
        assert_eq!(rl_instrument_kind(3, 1), 0);
        // SAFETY: 25 settings at rl_sampler_ptr.
        let p = unsafe { std::slice::from_raw_parts_mut(rl_sampler_ptr() as *mut f32, 25) };
        p.copy_from_slice(&[
            60.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 500.0, 1.0, 200.0, 0.5, 1.0, 8000.0,
            0.2, 0.0, 1.0, 400.0, 0.0, 300.0, 0.0, 0.0, 0.0,
        ]);
        assert_eq!(rl_sampler(3), 0);
        assert_eq!(rl_sampler_sample(3, kick as i32), 0);
        assert_eq!(rl_audition(3, 67, 1.0), 0);
        rl_process(128);
        rl_process(128);
        assert!(rl_track_peak(3) > 0.1, "the sampler played");
        assert_eq!(rl_sampler_sample(3, -1), 0);
        // A zone: the kick on keys 60..72 only.
        // SAFETY: 9 settings at rl_sampler_zone_ptr.
        let z = unsafe { std::slice::from_raw_parts_mut(rl_sampler_zone_ptr() as *mut f32, 9) };
        z.copy_from_slice(&[60.0, 72.0, 1.0, 127.0, 60.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(rl_sampler_zone(3, 0), 0);
        assert_eq!(rl_sampler_zone_sample(3, 0, kick as i32), 0);
        rl_track_peak(3);
        assert_eq!(rl_audition(3, 40, 1.0), 0);
        rl_process(128);
        assert!(rl_track_peak(3) < 1e-6, "no zone there");
        assert_eq!(rl_audition(3, 64, 1.0), 0);
        rl_process(128);
        rl_process(128);
        assert!(rl_track_peak(3) > 0.1, "the zone played");
        assert_eq!(rl_sampler_zone_sample(3, 0, -1), 0);
        assert_eq!(rl_pad_sample(3, 0, -1), 0);

        // The Wavetable synth on the same track: a built-in table, then one from the kick.
        assert_eq!(rl_instrument_kind(3, 3), 0);
        // SAFETY: WAVETABLE_FLOATS settings at rl_wavetable_ptr.
        let p = unsafe {
            std::slice::from_raw_parts_mut(rl_wavetable_ptr() as *mut f32, WAVETABLE_FLOATS)
        };
        let defaults = [
            1.0, 0.5, 0.0, 0.0, 0.8, 0.0, 4.0, 0.3, 0.5, // A
            0.0, 0.0, 0.0, 0.0, 0.8, 0.0, 1.0, 0.0, 0.0, // B
            0.0, 0.0, 1.0, 6000.0, 0.2, 0.0, 0.0, 0.0, 0.0, 200.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        p.fill(0.0);
        p[..defaults.len()].copy_from_slice(&defaults);
        for e in 0..3 {
            p[33 + 4 * e..37 + 4 * e].copy_from_slice(&[2.0, 300.0, 0.8, 200.0]);
        }
        p[73] = 0.0;
        p[74] = -6.0;
        assert_eq!(rl_wavetable(3), 0);
        assert_eq!(rl_wavetable_builtin(3, 0, 2), 0);
        assert_eq!(rl_wavetable_builtin(3, 0, 99), -2);
        rl_track_peak(3);
        assert_eq!(rl_audition(3, 60, 1.0), 0);
        for _ in 0..4 {
            rl_process(128);
        }
        assert!(rl_track_peak(3) > 0.05, "the wavetable synth played");
        assert_eq!(rl_wavetable_sample(3, 1, kick as i32), 0);
        assert_eq!(rl_wavetable_sample(3, 1, -1), -2);
        assert_eq!(rl_audition(3, 60, 0.0), 0);

        // Drift and FM on the same track.
        for (kind, floats) in [
            (
                4,
                ripple_engine::drift::DriftSettings::default()
                    .to_floats()
                    .to_vec(),
            ),
            (
                5,
                ripple_engine::fm::FmSettings::default()
                    .to_floats()
                    .to_vec(),
            ),
        ] {
            assert_eq!(rl_instrument_kind(3, kind), 0);
            // SAFETY: SYNTH2_FLOATS settings at rl_synth2_ptr.
            let p = unsafe {
                std::slice::from_raw_parts_mut(rl_synth2_ptr() as *mut f32, SYNTH2_FLOATS)
            };
            p[..floats.len()].copy_from_slice(&floats);
            assert_eq!(if kind == 4 { rl_drift(3) } else { rl_fm(3) }, 0);
            rl_track_peak(3);
            assert_eq!(rl_audition(3, 60, 1.0), 0);
            for _ in 0..4 {
                rl_process(128);
            }
            assert!(rl_track_peak(3) > 0.02, "instrument {kind} played");
            assert_eq!(rl_audition(3, 60, 0.0), 0);
        }
        assert_eq!(rl_instrument_kind(3, 1), 0);

        // Warping: twice as long.
        // SAFETY: rl_warp_in gives two channels of 4800 frames.
        let p = unsafe { std::slice::from_raw_parts_mut(rl_warp_in(4800) as *mut f32, 9600) };
        p.fill(0.25);
        assert_eq!(rl_stretch(2.0), 9600);
        // SAFETY: the result holds 9600 frames.
        let out = unsafe { std::slice::from_raw_parts(rl_warp_out(1) as *const f32, 9600) };
        assert!((out[4800] - 0.25).abs() < 1e-3);
        assert_eq!(rl_detect_tempo(), 0.0, "too short");

        // A warp map: the first 2400 frames over 4800, the rest one to one, in Re-Pitch.
        // SAFETY: room for three points and one mark.
        let pts = unsafe { std::slice::from_raw_parts_mut(rl_warp_points_ptr(3) as *mut f64, 6) };
        pts.copy_from_slice(&[0.0, 0.0, 4800.0, 2400.0, 7200.0, 4800.0]);
        // SAFETY: room for one mark.
        unsafe { *(rl_warp_marks_ptr(1) as *mut f64) = 2400.0 };
        assert_eq!(rl_warp_render(3, 0.0, 7200.0, 1.0), 7200);
        // SAFETY: the result holds 7200 frames.
        let out = unsafe { std::slice::from_raw_parts(rl_warp_out(0) as *const f32, 7200) };
        assert!((out[6000] - 0.25).abs() < 1e-3);
        assert_eq!(
            rl_warp_render(0, 1000.0, 2000.0, 1.0),
            1000,
            "a part, in Beats"
        );
        // Hits: one click in silence.
        // SAFETY: rl_warp_in gives two channels of 48000 frames.
        let p = unsafe { std::slice::from_raw_parts_mut(rl_warp_in(48_000) as *mut f32, 96_000) };
        for i in 0..1000 {
            let x = (-(i as f32) / 200.0).exp() * (i as f32 * 0.3).sin();
            p[20_000 + i] = x;
            p[68_000 + i] = x;
        }
        assert_eq!(rl_transients(), 1);
        // SAFETY: one hit was found.
        let at = unsafe { *(rl_transients_ptr() as *const u32) };
        assert!((at as i64 - 20_000).abs() < 48, "{at}");

        // A tempo map goes to the engine, and off again.
        // SAFETY: room for two points and one meter.
        let m = unsafe { std::slice::from_raw_parts_mut(rl_tempo_map_ptr(2, 1) as *mut f64, 8) };
        m.copy_from_slice(&[0.0, 120.0, 1.0, 8.0, 90.0, 0.0, 2.0, 3.0]);
        assert_eq!(rl_tempo_map(2, 1, 0.0), 0);
        rl_process(128);
        rl_tempo_map_ptr(0, 0);
        assert_eq!(rl_tempo_map(0, 0, 0.0), 0);
        rl_process(128);

        // The session clock: two slots following each other every beat, launched, seen in
        // the session numbers; then a tempo change that keeps the beat.
        rl_stop();
        rl_seek(0.0);
        rl_retime(120.0, 4, 4, 0.0, 0, 0, 0, -1.0);
        rl_session_seed(3.0);
        for scene in 0..2 {
            assert_eq!(
                rl_slot_info(1, 1, 1, 0.0, 4, 0, 1.0, 0.0, -1, -1, 0, 1.0),
                0
            );
            assert_eq!(
                rl_slot_audio(3, scene, id, 0.0, 24_000.0, 1.0, 0, 0, 24_000.0),
                0
            );
        }
        rl_play();
        assert_eq!(rl_launch_slot(3, 0, 0.0, -1.0), 0);
        for _ in 0..200 {
            rl_process(128); // 25600 frames: past beat 2
        }
        // SAFETY: four tracks of SESSION_FIELDS numbers.
        let s = unsafe {
            std::slice::from_raw_parts(rl_session_ptr(4) as *const f64, 4 * SESSION_FIELDS)
        };
        let t = &s[3 * SESSION_FIELDS..];
        assert_eq!(t[0] as u32 & 0b10111, 0b10111, "playing, a follow waiting");
        assert_eq!((t[2], t[4], t[7], t[8]), (1.0, 24_000.0, 0.0, 48_000.0));
        assert_eq!(rl_repeat(3, 1, 2, 0.5), 0);
        assert_eq!(rl_retime(60.0, 4, 4, 0.0, 0, 0, 1, -1.0), 0);
        rl_process(128);
        assert_eq!(rl_position(), 2.0 * 25_600.0 + 128.0);
        assert_eq!(rl_slot_clear(3, 1), 0);
        rl_process(128);
    }
}
