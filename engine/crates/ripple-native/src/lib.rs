//! The desktop app's engine side. The Lite page sends the same messages it sends the browser's
//! AudioWorklet (`app/web/engine-worklet.js`); [`Backend::handle`] turns them into engine
//! commands. Audio for clips arrives separately as raw samples ([`Backend::add_sample`]), and
//! [`Backend::status`] is what the page shows (the worklet's `status` message). VST3 plug-ins
//! go on tracks with the `plugin` messages. [`audio`] opens the interface.
//!
//! The engine half ([`ripple_engine::Engine`]) runs on the audio interface's thread; this side
//! never touches it.

pub mod ara;
pub mod audio;
pub mod audio_devices;
pub mod clock;
pub mod devices;
pub mod export;
pub mod external;
pub mod files;
pub mod link;
pub mod midi;
pub mod mpe;
pub mod pd_host;
pub mod plugin;
pub mod project;
pub mod push_display;
pub mod recording;
pub mod report;
pub mod routing;
#[cfg(feature = "sim")]
pub mod sim;
pub mod surface;
pub mod sync;
pub mod tap;
pub mod tempo_follow;
pub use ripple_vst3;

use ripple_engine::devices::{
    Chain, Curve, Device, GateSettings, SaturatorSettings, UtilitySettings,
};
use ripple_engine::effects::Effect;
use ripple_engine::fx::{CompSettings, EqSettings};
use ripple_engine::master::LimiterSettings;
use ripple_engine::odds::{unpack as unpack_odds, Odds};
use ripple_engine::sampler::{FilterKind, Kind, PadSettings, SamplerSettings, ZoneSettings};
use ripple_engine::synth::{Adsr, SynthSettings, Wave};
use ripple_engine::wavetable::{Wavetable, WavetableSettings};
use ripple_engine::{
    Clip, ClipShape, Command, Config, Control, Controller, Engine, Envelope, EventKind, MidiClip,
    Monitor, Note, Notes, Param, Recording, Sample, SessionClip, Slot, TrackInput,
};
use ripple_engine::{Follow, FollowAction, Quant, SlotEntry, SlotInfo};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Frames per block in an offline render: short, so automation is followed closely (it is
/// ramped from block to block), as the browser's export does.
pub const RENDER_BLOCK: usize = 256;

/// Renders `frames` frames of an offline engine (from [`Backend::offline`], which put it at the
/// start), calling `progress` with 0..1 now and then. The first block is one frame long: the engine's gains
/// start at zero and reach their level on its only frame, so the export doesn't fade in.
pub fn render(engine: &mut Engine, frames: u64, progress: impl FnMut(f32)) -> (Vec<f32>, Vec<f32>) {
    let total = frames as usize;
    let mut left = vec![0.0f32; total];
    let mut right = vec![0.0f32; total];
    render_blocks(engine, frames, progress, |part, at, l, r| {
        if part.is_none() {
            left[at..at + l.len()].copy_from_slice(l);
            right[at..at + r.len()].copy_from_slice(r);
        }
    });
    (left, right)
}

/// Where a block of `n` frames rendered from frame `a` lands in an export of `total` frames
/// that is `lag` frames late: (the first frame of the block to keep, where it goes, how many);
/// none when all of it falls before the export's start or after its end.
pub fn lined_up(a: usize, n: usize, lag: usize, total: usize) -> Option<(usize, usize, usize)> {
    let from = lag.saturating_sub(a).min(n);
    let at = (a + from).checked_sub(lag)?;
    let len = (n - from).min(total.saturating_sub(at));
    (len > 0).then_some((from, at, len))
}

/// [`render`]'s loop: the master's blocks go to `sink(None, first frame, left, right)`, each
/// tapped stem's to `sink(Some(i), ...)`. The plug-ins' and devices' delays, compensated, make
/// the song that late at the master ([`Engine::render_latency`]) and at each stem
/// ([`Engine::tap_latency`]): the engine renders that much longer and each output skips its
/// own lead, so every one starts on the timeline's frame (export delay compensation).
pub(crate) fn render_blocks(
    engine: &mut Engine,
    frames: u64,
    mut progress: impl FnMut(f32),
    mut sink: impl FnMut(Option<usize>, usize, &[f32], &[f32]),
) {
    // Denormals flushed on this thread too, as on the audio thread (put back afterwards).
    let _flush = audio::FlushDenormals::new();
    let total = frames as usize;
    let (mut sl, mut sr) = (vec![0.0f32; RENDER_BLOCK], vec![0.0f32; RENDER_BLOCK]);
    let lag = engine.render_latency() as usize;
    let tap_lags: Vec<usize> = engine.taps().map_or(Vec::new(), |t| {
        (0..t.len())
            .map(|i| engine.tap_latency(t.lane(i)) as usize)
            .collect()
    });
    let end = total + tap_lags.iter().copied().fold(lag, usize::max);
    let mut a = 0;
    while a < end {
        // The first block is one frame, so the faders start at full level.
        let n = if a == 0 { 1 } else { RENDER_BLOCK }.min(end - a);
        engine.process(&mut sl[..n], &mut sr[..n]);
        if let Some((from, at, len)) = lined_up(a, n, lag, total) {
            sink(None, at, &sl[from..from + len], &sr[from..from + len]);
        }
        if let Some(taps) = engine.taps() {
            for (i, &tl) in tap_lags.iter().enumerate() {
                if let Some((from, at, len)) = lined_up(a, n, tl, total) {
                    let (l, r) = (taps.channel(i, 0), taps.channel(i, 1));
                    sink(Some(i), at, &l[from..from + len], &r[from..from + len]);
                }
            }
        }
        a += n;
        if a % (RENDER_BLOCK * 512) < RENDER_BLOCK {
            progress(a as f32 / end as f32);
        }
    }
    progress(1.0);
}

/// The engine's size in the desktop app: as many tracks and clips as the browser's.
pub fn config(max_block: usize) -> Config {
    Config {
        max_block,
        tracks: midi::MIDI_TRACKS,
        clips_per_track: 256,
        queue: 16_384,
        record_buffer: 16 * 48_000,
        // Plug-in delay compensation up to a third of a second a track (512 tracks: 64 MB).
        max_latency: 16_384,
        returns: ripple_engine::RETURNS,
        voices: 16,
        // Independent tracks run side by side on the other cores (the audio thread is one).
        workers: ripple_engine::pool::default_workers(),
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Eq {
    pub on: bool,
    pub cut: f32,
    pub low_freq: f32,
    pub low: f32,
    pub mid_freq: f32,
    pub mid: f32,
    pub mid_q: f32,
    pub high_freq: f32,
    pub high: f32,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Comp {
    pub on: bool,
    pub threshold: f32,
    pub ratio: f32,
    pub attack: f32,
    pub release: f32,
    pub knee: f32,
    pub makeup: f32,
}

impl Eq {
    fn settings(&self) -> EqSettings {
        EqSettings {
            on: self.on,
            cut: self.cut,
            low_freq: self.low_freq,
            low_db: self.low,
            mid_freq: self.mid_freq,
            mid_db: self.mid,
            mid_q: self.mid_q,
            high_freq: self.high_freq,
            high_db: self.high,
        }
    }
}

impl Comp {
    fn settings(&self) -> CompSettings {
        CompSettings {
            on: self.on,
            threshold_db: self.threshold,
            ratio: self.ratio,
            attack_ms: self.attack,
            release_ms: self.release,
            knee_db: self.knee,
            makeup_db: self.makeup,
        }
    }
}

/// A track's saturator, as core/lite.js stores it.
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Saturator {
    pub on: bool,
    pub curve: String,
    pub drive: f32,
    pub tone: f32,
    pub mix: f32,
    pub output: f32,
    pub oversample: u32,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Gate {
    pub on: bool,
    pub threshold: f32,
    #[serde(rename = "return")]
    pub ret: f32,
    pub range: f32,
    pub attack: f32,
    pub hold: f32,
    pub release: f32,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Utility {
    pub on: bool,
    pub gain: f32,
    pub width: f32,
    pub mono: bool,
    pub bass_mono: f32,
    pub invert_left: bool,
    pub invert_right: bool,
    pub dc: bool,
}

impl Saturator {
    fn settings(&self) -> SaturatorSettings {
        let curve = match self.curve.as_str() {
            "soft" => Curve::Soft,
            "hard" => Curve::Hard,
            "tape" => Curve::Tape,
            "fold" => Curve::Fold,
            _ => Curve::Warm,
        };
        SaturatorSettings {
            on: self.on,
            curve,
            drive_db: self.drive,
            tone_db: self.tone,
            mix: self.mix,
            output_db: self.output,
            oversample: self.oversample.max(1),
        }
    }
}

impl Gate {
    fn settings(&self) -> GateSettings {
        GateSettings {
            on: self.on,
            threshold_db: self.threshold,
            return_db: self.ret,
            range_db: self.range,
            attack_ms: self.attack,
            hold_ms: self.hold,
            release_ms: self.release,
        }
    }
}

impl Utility {
    fn settings(&self) -> UtilitySettings {
        UtilitySettings {
            on: self.on,
            gain_db: self.gain,
            width: self.width,
            mono: self.mono,
            bass_mono_hz: self.bass_mono,
            invert_left: self.invert_left,
            invert_right: self.invert_right,
            dc: self.dc,
        }
    }
}

/// Which tracks a track's compressor and gate listen to.
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Sidechain {
    pub comp: Option<i64>,
    pub gate: Option<i64>,
    /// Listen before the source's fader and mute.
    #[serde(rename = "compPre")]
    pub comp_pre: bool,
    #[serde(rename = "gatePre")]
    pub gate_pre: bool,
}

/// A chain from the page's device names; names it doesn't know are skipped.
fn chain_of(names: &[String]) -> Option<Chain> {
    let list: Vec<Device> = names.iter().filter_map(|n| Device::from_name(n)).collect();
    Chain::new(&list)
}

/// The master's limiter, as core/lite.js stores it.
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Limiter {
    pub on: bool,
    pub gain: f32,
    pub ceiling: f32,
    pub release: f32,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Return {
    pub gain: f32,
    pub pan: f32,
    pub mute: bool,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Env {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

/// core/lite.js synthOf.
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Synth {
    pub osc1: String,
    pub osc2: String,
    pub semis: f32,
    pub cents: f32,
    pub mix: f32,
    pub sub: f32,
    pub cutoff: f32,
    pub resonance: f32,
    #[serde(rename = "filterEnv")]
    pub filter_env: f32,
    #[serde(rename = "velocityFilter")]
    pub velocity_filter: f32,
    pub amp: Env,
    pub filter: Env,
    pub gain: f32,
}

fn wave(name: &str) -> Wave {
    Wave::from_index(match name {
        "sine" => 0,
        "triangle" => 1,
        "square" => 3,
        _ => 2,
    })
}

fn adsr(e: &Env) -> Adsr {
    Adsr {
        attack_ms: e.attack,
        decay_ms: e.decay,
        sustain: e.sustain,
        release_ms: e.release,
    }
}

impl Synth {
    pub fn settings(&self) -> SynthSettings {
        SynthSettings {
            osc1: wave(&self.osc1),
            osc2: wave(&self.osc2),
            osc2_semis: self.semis,
            osc2_cents: self.cents,
            osc2_mix: self.mix,
            sub: self.sub,
            cutoff: self.cutoff,
            resonance: self.resonance,
            filter_env: self.filter_env,
            velocity_filter: self.velocity_filter,
            amp: adsr(&self.amp),
            filter: adsr(&self.filter),
            gain_db: self.gain,
        }
    }
}

/// A clip launched in the session view (`launch`): audio, notes, or both, looped every `len`
/// frames.
#[derive(Debug, Deserialize)]
pub struct LaunchClip {
    pub len: f64,
    /// The frame its loop is counted from, before it starts (legato).
    #[serde(default)]
    pub origin: Option<f64>,
    #[serde(default)]
    pub audio: Option<LaunchAudio>,
    #[serde(default)]
    pub midi: Option<LaunchMidi>,
    /// A slot's clip envelopes (song.js slotEnvelopes).
    #[serde(default)]
    pub env: Option<SlotEnvJson>,
}

/// A slot's clip envelopes: their own loop (frames, 0: with the clip's) and [param, points]
/// pairs, param an automation number or "clipGain" / "clipPan" (an audio clip's own).
#[derive(Debug, Deserialize, Default)]
pub struct SlotEnvJson {
    #[serde(default, rename = "loop")]
    pub len: f64,
    #[serde(default)]
    pub params: Vec<(Value, Vec<Vec<f64>>)>,
}

impl SlotEnvJson {
    /// The engine's envelopes, or none when they move nothing.
    pub fn env(&self) -> Option<Arc<ripple_engine::session::SlotEnv>> {
        let take = |p: &[Vec<f64>]| envelope_of(p).and_then(|e| Arc::try_unwrap(e).ok());
        let (mut gain, mut pan, mut params) = (None, None, Vec::new());
        for (param, points) in &self.params {
            match param.as_str() {
                Some("clipGain") => gain = take(points),
                Some("clipPan") => pan = take(points),
                Some(_) => {}
                None => {
                    if let (Some(p), Some(e)) = (
                        param.as_u64().and_then(|i| Param::from_index(i as usize)),
                        take(points),
                    ) {
                        params.push((p, e));
                    }
                }
            }
        }
        let env = ripple_engine::session::SlotEnv::new(frames(self.len), gain, pan, params);
        (!env.is_empty()).then(|| Arc::new(env))
    }
}

/// A tempo map from the page's points (beat, bpm, ramp 0|1) and meters (bar, beats, unit; a
/// meter without a unit is in quarters, as before denominators), bar one at `offset` frames;
/// none for no points.
fn tempo_map(
    offset: f64,
    points: &[[f64; 3]],
    meters: &[Vec<f64>],
) -> Option<Arc<ripple_engine::TempoMap>> {
    (!points.is_empty()).then(|| {
        let pts: Vec<(f64, f64, bool)> = points.iter().map(|p| (p[0], p[1], p[2] != 0.0)).collect();
        let at = |m: &[f64], i: usize, d: f64| m.get(i).copied().unwrap_or(d);
        let ms: Vec<(u32, u32, u32)> = meters
            .iter()
            .map(|m| {
                let bar = at(m, 0, 0.0).max(0.0) as u32;
                (
                    bar,
                    at(m, 1, 4.0).max(1.0) as u32,
                    at(m, 2, 4.0).max(0.0) as u32,
                )
            })
            .collect();
        Arc::new(ripple_engine::TempoMap::with_units(
            frames(offset),
            &pts,
            &ms,
        ))
    })
}

/// A slot's settings (`slot`): its follow action (actions numbered as
/// `FollowAction::from_index`, jumps as scene rows), legato and loop length in beats.
#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct SlotInfoJson {
    pub on: bool,
    pub linked: bool,
    pub times: u32,
    pub time: f64,
    pub a: u32,
    pub b: u32,
    pub chance_a: f32,
    pub chance_b: f32,
    pub jump_a: Option<u16>,
    pub jump_b: Option<u16>,
    pub legato: bool,
    pub beats: f64,
}

impl SlotInfoJson {
    fn info(&self) -> SlotInfo {
        SlotInfo {
            follow: Follow {
                on: self.on,
                linked: self.linked,
                times: self.times,
                time: self.time,
                actions: [
                    FollowAction::from_index(self.a),
                    FollowAction::from_index(self.b),
                ],
                chances: [self.chance_a, self.chance_b],
                jumps: [self.jump_a, self.jump_b],
            },
            legato: self.legato,
            beats: self.beats.max(0.0),
        }
    }
}

/// A session clip's audio: as a `clip` message, without a start.
#[derive(Debug, Deserialize)]
pub struct LaunchAudio {
    pub sample: u32,
    #[serde(default)]
    pub offset: f64,
    pub len: f64,
    #[serde(default = "one")]
    pub gain: f32,
    #[serde(default, rename = "fadeIn")]
    pub fade_in: f64,
    #[serde(default, rename = "fadeOut")]
    pub fade_out: f64,
}

/// A session clip's notes: frames from the loop's start, cut off at `len`.
#[derive(Debug, Deserialize)]
pub struct LaunchMidi {
    pub len: f64,
    pub notes: Vec<[f64; 4]>,
    /// Controller lanes' steps: [frame, kind (0 CC, 1 bend, 2 pressure), number, value].
    #[serde(default)]
    pub controls: Vec<[f64; 4]>,
}

/// core/lite.js samplerOf (the media reference stays in the page).
#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct SamplerJson {
    pub root: f32,
    pub transpose: f32,
    pub fine: f32,
    pub start: f32,
    pub end: f32,
    #[serde(rename = "loop")]
    pub loop_on: bool,
    pub loop_start: f32,
    pub loop_end: f32,
    pub one_shot: bool,
    pub amp: Env,
    pub velocity: f32,
    pub filter: String,
    pub cutoff: f32,
    pub resonance: f32,
    pub filter_env: f32,
    pub filter_amp: Env,
    pub gain: f32,
    pub pan: f32,
    pub loop_xfade: f32,
}

/// One Sampler zone of core/lite.js samplerOf's `zones` (the media reference stays in the
/// page): keys and velocities inclusive.
#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ZoneJson {
    pub lo: f32,
    pub hi: f32,
    pub vlo: f32,
    pub vhi: f32,
    pub root: f32,
    pub start: f32,
    pub end: f32,
    pub tune: f32,
    pub gain: f32,
}

impl ZoneJson {
    pub fn settings(&self) -> ZoneSettings {
        let key = |x: f32| x.clamp(0.0, 127.0) as u8;
        ZoneSettings {
            lo: key(self.lo),
            hi: key(self.hi),
            vlo: key(self.vlo),
            vhi: key(self.vhi),
            root: key(self.root),
            start: self.start,
            end: self.end,
            tune: self.tune,
            gain_db: self.gain,
        }
    }
}

fn filter_kind(name: &str) -> FilterKind {
    match name {
        "lowpass" => FilterKind::LowPass,
        "highpass" => FilterKind::HighPass,
        _ => FilterKind::Off,
    }
}

impl SamplerJson {
    pub fn settings(&self) -> SamplerSettings {
        SamplerSettings {
            root: self.root.clamp(0.0, 127.0) as u8,
            transpose: self.transpose,
            fine: self.fine,
            start: self.start,
            end: self.end,
            loop_on: self.loop_on,
            loop_start: self.loop_start,
            loop_end: self.loop_end,
            one_shot: self.one_shot,
            amp: adsr(&self.amp),
            velocity: self.velocity,
            filter: filter_kind(&self.filter),
            cutoff: self.cutoff,
            resonance: self.resonance,
            filter_env: self.filter_env,
            filter_adsr: adsr(&self.filter_amp),
            gain_db: self.gain,
            pan: self.pan,
            loop_xfade: self.loop_xfade,
        }
    }
}

/// Where an oscillator's table comes from: a built-in (`wavetable::BUILTINS` index), or a
/// sample (an id from POST /sample: a wavetable WAV's cycles); neither leaves it silent.
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct WavetableSource {
    pub builtin: Option<u32>,
    pub sample: Option<i64>,
}

/// One pad of core/lite.js drumsOf.
#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct PadJson {
    pub gain: f32,
    pub pan: f32,
    pub tune: f32,
    pub amp: Env,
    pub one_shot: bool,
    pub choke: u8,
    pub velocity: f32,
    pub start: f32,
    pub end: f32,
}

impl PadJson {
    pub fn settings(&self) -> PadSettings {
        PadSettings {
            gain_db: self.gain,
            pan: self.pan,
            tune: self.tune,
            amp: adsr(&self.amp),
            one_shot: self.one_shot,
            choke: self.choke.min(16),
            velocity: self.velocity,
            start: self.start,
            end: self.end,
        }
    }
}

/// One message from the page: the worklet's protocol, plus plug-ins.
/// A warped clip's warp as the page sends it (engine.js `addClip`): `mode` 0..3 or 6 (Beats,
/// Tones, Complex, Re-Pitch, Complex Pro; 4: a render). These are warped by the engine as they
/// play from the clip's sample (the recording), with its `marks` and sound: `points` (beats from `beat0`, the song beat
/// of the recording's first frame, to frames of the recording), from song beat `from` to `to`.
/// Anything else is the page's render, moved with its beat when the tempo changes; 5 a new
/// render of a playing clip, swapping in for its old one on the next bar line.
#[derive(Debug, Deserialize)]
pub struct ClipWarpMsg {
    mode: u32,
    #[serde(default)]
    beat0: f64,
    #[serde(default)]
    from: f64,
    #[serde(default)]
    to: f64,
    #[serde(default)]
    points: Vec<(f64, f64)>,
    /// The hits (source frames): Beats cuts there, Complex starts its phases afresh there.
    #[serde(default)]
    marks: Vec<f64>,
    /// Beats' envelope (0..1), the transposition in semitones, Complex Pro's formants (0..1).
    #[serde(default = "one")]
    envelope: f32,
    #[serde(default)]
    transpose: f32,
    #[serde(default = "one")]
    formants: f32,
}

impl ClipWarpMsg {
    fn make(&self) -> ripple_engine::stretch::ClipWarp {
        use ripple_engine::stretch::{ClipWarp, Mode, Sound};
        let live = self.mode != 4 && self.mode != 5;
        if live && self.points.len() >= 2 {
            let m = Mode::from_index(self.mode);
            ClipWarp::live(m, self.beat0, &self.points, self.from, self.to)
                .with_marks(&self.marks)
                .with_sound(Sound::transposed(
                    self.envelope,
                    self.transpose,
                    self.formants,
                ))
        } else if self.mode == 5 {
            ClipWarp::rendered().swapping()
        } else {
            ClipWarp::rendered()
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Msg {
    Clip {
        track: usize,
        clip: u32,
        sample: u32,
        start: f64,
        #[serde(default)]
        offset: f64,
        len: f64,
        #[serde(default = "one")]
        gain: f32,
        #[serde(default, rename = "fadeIn")]
        fade_in: f64,
        #[serde(default, rename = "fadeOut")]
        fade_out: f64,
        /// Equal-power fades (a crossfade), and clip envelopes: (frame from the clip's
        /// start, value) for gain and pan.
        #[serde(default, rename = "powerIn")]
        power_in: bool,
        #[serde(default, rename = "powerOut")]
        power_out: bool,
        #[serde(default, rename = "gainEnv")]
        gain_env: Vec<(f64, f32)>,
        #[serde(default, rename = "panEnv")]
        pan_env: Vec<(f64, f32)>,
        /// A warped clip: how its warp follows the tempo (see `ClipWarpMsg`).
        #[serde(default)]
        warp: Option<ClipWarpMsg>,
    },
    Free {
        sample: u32,
    },
    Remove {
        track: usize,
        clip: u32,
    },
    Move {
        track: usize,
        clip: u32,
        start: f64,
    },
    Clear,
    Play,
    Stop,
    /// Stop all sound: the transport stops, every note is released, and every audio
    /// effect starts afresh, so delays and reverbs ring no more ([`Backend::stop_all_sound`]).
    Panic,
    Seek {
        frame: f64,
        #[serde(default)]
        seq: u64,
    },
    Master {
        gain: f32,
    },
    /// The master chain: EQ, glue compressor, limiter.
    Masterfx {
        eq: Option<Eq>,
        comp: Option<Comp>,
        limiter: Option<Limiter>,
    },
    Loudreset,
    /// Whether the status carries the output's spectrum (while the analyser shows).
    Spectrum {
        on: bool,
    },
    /// The lane whose devices' CPU loads the status carries (a track, `RETURN_LANE + r`,
    /// `0xffff` the master), or none.
    Cpuwatch {
        #[serde(default)]
        lane: Option<usize>,
    },
    Gain {
        track: usize,
        gain: f32,
    },
    Pan {
        track: usize,
        pan: f32,
    },
    Mute {
        track: usize,
        on: bool,
    },
    /// Track Delay: the track heard `frames` later (negative: earlier).
    #[serde(rename = "trackDelay")]
    TrackDelay {
        track: usize,
        frames: i32,
    },
    /// A track heard only through its sends (a frozen group's track that sends to returns).
    #[serde(rename = "sendsOnly")]
    SendsOnly {
        track: usize,
        on: bool,
    },
    /// A track switched on or off (deactivated: no sound, no cost).
    Active {
        track: usize,
        on: bool,
    },
    Solo {
        track: usize,
        on: bool,
    },
    Input {
        track: usize,
        channel: Option<i32>,
        #[serde(default)]
        stereo: bool,
    },
    Arm {
        track: usize,
        on: bool,
    },
    Monitor {
        track: usize,
        mode: String,
    },
    Record {
        on: bool,
    },
    Offset {
        frames: f64,
    },
    Loop {
        start: f64,
        end: f64,
    },
    /// `unit`: the time signature's bottom (absent: 4).
    Tempo {
        bpm: f32,
        beats: u32,
        #[serde(default)]
        unit: u32,
        offset: f64,
    },
    /// The tempo as it changes: points (beat, bpm, ramp 0|1) and meters (bar, beats, unit),
    /// bar one at `offset` frames; no points takes the map off.
    Tempomap {
        offset: f64,
        points: Vec<[f64; 3]>,
        #[serde(default)]
        meters: Vec<Vec<f64>>,
    },
    Metronome {
        on: bool,
    },
    Countin {
        frames: f64,
    },
    /// Moves the playing transport by `frames` ([`Command::NudgePhase`]): MIDI clock in's
    /// phase lock (`midiclock.js`).
    Nudge {
        frames: f64,
    },
    /// A track's (or a return's, track `RETURN_LANE + r`) sends and devices.
    Fx {
        track: usize,
        sends: Option<Vec<f32>>,
        /// Which sends are taken before the fader.
        #[serde(default, rename = "sendsPre")]
        sends_pre: Option<Vec<bool>>,
        /// A return's reverb and delay devices.
        eq: Option<Eq>,
        comp: Option<Comp>,
        #[serde(default)]
        saturator: Option<Saturator>,
        #[serde(default)]
        gate: Option<Gate>,
        #[serde(default)]
        utility: Option<Utility>,
        /// The devices' order, by name; those left out don't run.
        #[serde(default)]
        chain: Option<Vec<String>>,
        /// The Reverb's, Delay's, Auto Filter's, Chorus's, Phaser's and Multiband's settings, by
        /// device name, as numbers in `Effect::from_floats`'s order (mixwasm.js effectFloats); a
        /// return's reverb and delay too; and `midifx`, a track's MIDI effects.
        #[serde(default)]
        effects: Option<HashMap<String, Vec<f32>>>,
        /// The group track it sends into (-1 or none: the master).
        #[serde(default)]
        output: Option<i64>,
        /// What its compressor and gate listen to (-1 or none: itself).
        #[serde(default)]
        sidechain: Option<Sidechain>,
    },
    Returns {
        list: Vec<Return>,
    },
    /// An owner's free device chain (core/lite.js devicesMessage): track, `RETURN_LANE + r` or
    /// the master (0xffff).
    Devices {
        track: usize,
        #[serde(default)]
        units: Vec<devices::UnitJson>,
        #[serde(default)]
        order: Vec<f64>,
        #[serde(default)]
        racks: Vec<devices::RackJson>,
        /// Instrument, Drum and MIDI Effect Racks' chains.
        #[serde(default)]
        chains: Vec<devices::ChainsJson>,
        /// W1: the sidechain each insert slot's plug-in hears (0..SIDECHAINS, -1 none).
        #[serde(default, rename = "plugKeys")]
        plug_keys: Option<Vec<i64>>,
    },
    Midi {
        track: usize,
        clip: u32,
        start: f64,
        len: f64,
        notes: Vec<[f64; 4]>,
        /// Controller lanes' steps: [frame, kind (0 CC, 1 bend, 2 pressure), number, value].
        #[serde(default)]
        controls: Vec<[f64; 4]>,
    },
    Midiremove {
        track: usize,
        clip: u32,
    },
    /// A track's automation: param 0 the fader, 1 pan, 2.. the sends, then the devices'
    /// parameters (`Param::index`); points (frame, value, curve?), none to take it off. The
    /// curve (-1..1, 0 or missing for a straight line) bends the segment to the next point.
    Automation {
        track: usize,
        param: usize,
        points: Vec<Vec<f64>>,
    },
    Midimove {
        track: usize,
        clip: u32,
        start: f64,
    },
    Instrument {
        track: usize,
        synth: Option<Synth>,
        /// Which built-in instrument plays: "synth" (or none), "sampler" or "drums".
        #[serde(default)]
        kind: Option<String>,
    },
    /// A track's Sampler: its settings, and its sample when that changed (an id from POST
    /// /sample; -1 for none; left out: keep the one it has).
    Sampler {
        track: usize,
        #[serde(default)]
        sample: Option<i64>,
        #[serde(default)]
        settings: Option<SamplerJson>,
    },
    /// A track's Wavetable synth: its settings as numbers (mixwasm.js `wavetableFloats`,
    /// `WavetableSettings::from_floats`'s order), and its oscillators' tables when they change.
    Wavetable {
        track: usize,
        #[serde(default)]
        floats: Option<Vec<f32>>,
        #[serde(default)]
        tables: Option<Vec<WavetableSource>>,
    },
    /// A track's Drift (`kind` "drift") or FM ("fm") synth: its settings as numbers
    /// (mixwasm.js `driftFloats` / `fmFloats`, `DriftSettings::from_floats` /
    /// `FmSettings::from_floats`'s order).
    Synth2 {
        track: usize,
        kind: String,
        floats: Vec<f32>,
    },
    /// Round four's instrument settings as numbers (mixwasm.js `synth3Floats`;
    /// `Builtin::set_synth3`): `kind` 1 the Sampler's mode, or a registered instrument's code (6
    /// Analog, 7 Electric).
    Synth3 {
        track: usize,
        kind: u8,
        floats: Vec<f32>,
    },
    /// A registered instrument's sample (the Granulator's; `code` its instrument code): an id
    /// from POST /sample, -1 for none.
    Instsample {
        track: usize,
        code: u8,
        sample: i64,
    },
    /// A patch device's Pure Data patch (its text): kept by its number, which the device's
    /// numbers name (`ripple_pd::register`), so a device made later loads it. Sent ahead of the
    /// devices and instruments that name it.
    Pdpatch {
        text: String,
    },
    /// Every loaded patch's console (what it printed, ticks it allocated in): answered as
    /// `{ type: 'pdconsole', list }` (ripple_pd::console::reports).
    Pdconsole,
    /// "Isolate patches": every patch in a process of its own (`pd_host`), or back in the app.
    /// Answered as `{ type: 'pdisolate', on, failed }`.
    Pdisolate {
        on: bool,
    },
    /// Restarts the crashed copies of the patch numbered `hash` (16 hex digits). Answered as
    /// `{ type: 'pdrestart', hash, restarted, error }`.
    Pdrestart {
        hash: String,
    },
    /// A Hybrid Reverb's own impulse response: the sample `sample` to the device in `slot`.
    Deviceir {
        track: usize,
        slot: usize,
        sample: i64,
    },
    /// Ping number `ping` for the External device with key `key` (its round trip, measured;
    /// the result comes back in the status, [`external::status`]).
    Externalping {
        key: u32,
        ping: u32,
    },
    /// Which probes (Spectrum and Tuner devices, 0..`spectrum::PROBES`) the status carries.
    Probes {
        ids: Vec<usize>,
    },
    /// Which board slots (the CV devices' and MIDI Monitors', 0..`cv_io::BOARD_SLOTS`) the
    /// status carries.
    CvBoards {
        ids: Vec<usize>,
    },
    /// One Sampler zone (0..32), as `sampler`.
    Zone {
        track: usize,
        zone: usize,
        #[serde(default)]
        sample: Option<i64>,
        #[serde(default)]
        settings: Option<ZoneJson>,
    },
    /// One Drum Rack pad (0..16), as `sampler`.
    Pad {
        track: usize,
        pad: usize,
        #[serde(default)]
        sample: Option<i64>,
        #[serde(default)]
        settings: Option<PadJson>,
    },
    /// Plays a note at once, armed or not (velocity 0 lets it go): a click on a pad.
    Audition {
        track: usize,
        pitch: u8,
        velocity: f32,
    },
    Note {
        track: usize,
        pitch: u8,
        velocity: f32,
        /// Its MPE channel plus one (0: none): two fingers on one pitch are two notes.
        #[serde(default)]
        channel: u8,
    },
    /// A controller moved live: kind 0 a CC (`number`), 1 pitch bend, 2 channel pressure;
    /// `value` in the kind's range (0..1, a bend's -1..1).
    Control {
        track: usize,
        kind: u32,
        #[serde(default)]
        number: u8,
        value: f32,
        /// A note's own expression's MPE channel plus one (0: none).
        #[serde(default)]
        channel: u8,
    },
    /// The messages the page maps to its controls: native MIDI doesn't play them. `maps` says
    /// each one's kind, channel and device ([`midi::MapEntry`]); without it, `ccs` and `notes`
    /// on any channel (as pages before it sent).
    Midimapped {
        #[serde(default)]
        ccs: Vec<u8>,
        #[serde(default)]
        notes: Vec<u8>,
        #[serde(default)]
        maps: Option<Vec<midi::MapEntry>>,
    },
    /// A grid controller's pads as notes, played by native MIDI ([`surface`]): (pad note, the
    /// note it plays) pairs, on `tracks`; none: its pads play nothing here.
    Surfacepads {
        device: String,
        #[serde(default)]
        pads: Vec<(u8, u8)>,
        #[serde(default)]
        tracks: Vec<usize>,
    },
    /// A frame for Push 2's display ([`push_display`]): its pixels packed as runs, in base64;
    /// empty lets the display go dark.
    Pushdisplay {
        #[serde(default)]
        data: String,
    },
    /// MPE input on or off for every MIDI input (one that sends its MPE Configuration Message
    /// is MPE anyway): [`mpe`].
    Midimpe {
        on: bool,
    },
    /// Session view: plays `clip` on a loop on a track from timeline frame `at`, or stops the
    /// track there (no clip).
    Launch {
        track: usize,
        at: f64,
        #[serde(default)]
        clip: Option<LaunchClip>,
    },
    /// Session view: every track back to the arrangement.
    Arrangement,
    /// The song's tempo all at once, keeping the music on its beat (`keep`), now or at frame
    /// `at` (a scene's tempo). As `tempo` and `tempomap` together; `seq` as a seek's.
    Timing {
        bpm: f32,
        beats: u32,
        #[serde(default)]
        unit: u32,
        offset: f64,
        #[serde(default)]
        points: Vec<[f64; 3]>,
        #[serde(default)]
        meters: Vec<Vec<f64>>,
        #[serde(default)]
        keep: bool,
        #[serde(default)]
        at: Option<f64>,
        #[serde(default)]
        seq: Option<u64>,
    },
    /// Session view: slot `scene` of a track's table (no clip empties it).
    Slot {
        track: usize,
        scene: usize,
        #[serde(default)]
        clip: Option<LaunchClip>,
        #[serde(default)]
        info: SlotInfoJson,
    },
    /// Session view: plays slot `scene` of a track's table from frame `at`.
    Launchslot {
        track: usize,
        scene: u16,
        at: f64,
        #[serde(default)]
        origin: Option<f64>,
    },
    /// Session view: Repeat held on a slot (none: let go), on lines of `quant` [kind (0 none,
    /// 1 bars, 2 beats), value].
    Repeat {
        track: usize,
        #[serde(default)]
        scene: Option<u16>,
        #[serde(default)]
        quant: [f64; 2],
    },
    /// Seeds the follow actions' dice.
    Sessionseed {
        seed: f64,
    },
    Takes {
        #[serde(rename = "ref")]
        ref_: Option<u64>,
    },
    /// The installed VST3 plug-ins.
    Plugins,
    /// A VST3 plug-in in a track's slot (`slot` -1 for the instrument, 0..3 for effects), or
    /// none (no `path`). `state` (base64-free byte array) brings back a saved setting.
    Plugin {
        track: usize,
        slot: i32,
        path: Option<String>,
        cid: Option<String>,
        state: Option<Vec<u8>>,
        /// Runs in the app even while plug-ins run in sandboxes (the plug-in's own opt-out).
        #[serde(default, rename = "inApp")]
        in_app: bool,
    },
    /// A plug-in's parameters, or one changed.
    Params {
        track: usize,
        slot: i32,
    },
    Param {
        track: usize,
        slot: i32,
        id: u32,
        value: f64,
    },
    /// A plug-in's state for the song file.
    State {
        track: usize,
        slot: i32,
    },
    /// Whether plug-ins loaded from now on run in a sandbox of their own (crash isolation).
    Sandbox {
        on: bool,
    },
    /// ARA: the tracks whose clips an ARA plug-in plays (in `slot`), with their clips; the
    /// song's tempo for the plug-ins' musical context ([`ara`]).
    Ara {
        #[serde(default)]
        tracks: Vec<ara::AraTrack>,
        #[serde(default)]
        bpm: f64,
        #[serde(default)]
        beats: u32,
        #[serde(default)]
        unit: u32,
    },
    /// ARA: every document controller's archive (the plug-ins' edits), for the song.
    Araarchive,
    /// ARA: an archive from the song for factory `factory`'s document (base64), restored
    /// once its clips are there.
    Araload {
        factory: String,
        #[serde(default)]
        archive: String,
        data: String,
    },
    /// ARA: another song; the documents go with their plug-ins.
    Araclear,
    /// Where a track (or a return, by its lane) plays instead of the master: the interface's
    /// pair `pair` (1: outputs 3/4, ...), or 0 for the master (Live's Ext. Out).
    Extout {
        track: usize,
        pair: u8,
    },
    /// Where previews and the metronome play: the interface's pair `pair`, or 0 for 1/2 (Live's
    /// Cue Out).
    Cueout {
        pair: u8,
    },
    /// Automation of a plug-in's parameter: points (frame, normalised value, curve?), none to
    /// stop. The plug-in's own window follows it ([`Backend::collect`]).
    Pluginauto {
        track: usize,
        slot: i32,
        id: u32,
        points: Vec<Vec<f64>>,
    },
    /// The tracks a MIDI keyboard plays (the armed instrument tracks), for native MIDI input.
    Miditargets {
        tracks: Vec<usize>,
    },
    /// A track's routes ([`routing::Route`]).
    Route(routing::Route),
    /// The crossfader, -1 (A) to 1 (B).
    Crossfader {
        pos: f32,
    },
    /// The punch-in and punch-out locators, frames (-1 off).
    Punch {
        start: f64,
        end: f64,
    },
    /// The cue bus: plays sample `sample` (an id from POST /sample; -1 stops) once, straight to
    /// the interface's output after the master, at `gain`: the browser's preview.
    Cue {
        sample: i64,
        #[serde(default = "one")]
        gain: f32,
    },
}

fn one() -> f32 {
    1.0
}

fn frames(x: f64) -> u64 {
    x.max(0.0) as u64
}

/// The page's automation points, [frame, value, curve?], as an envelope; none for no points.
fn envelope_of(points: &[Vec<f64>]) -> Option<Arc<Envelope>> {
    let points: Vec<(u64, f32, f32)> = points
        .iter()
        .filter(|p| p.len() >= 2)
        .map(|p| {
            let curve = p.get(2).copied().unwrap_or(0.0) as f32;
            (frames(p[0]), p[1] as f32, curve)
        })
        .collect();
    (!points.is_empty()).then(|| Arc::new(Envelope::with_curves(points)))
}

/// How often at most a plug-in's window is shown its automation's value, ms (UI thread).
const FOLLOW_MS: u128 = 33;

/// The page's notes: [start, length (frames), pitch, velocity 0..1], the pitch carrying the
/// note's chance and velocity range ([`ripple_engine::odds`]).
fn notes_of(notes: &[[f64; 4]]) -> (Vec<Note>, Vec<Odds>) {
    notes
        .iter()
        .map(|n| {
            let (pitch, odds) = unpack_odds(n[2]);
            let note = Note {
                start: frames(n[0]),
                len: frames(n[1]),
                pitch,
                velocity: n[3].clamp(0.0, 1.0) as f32,
            };
            (note, odds)
        })
        .unzip()
}

/// The page's controller steps: [frame, kind, number, value].
fn controls_of(controls: &[[f64; 4]]) -> Vec<Control> {
    controls
        .iter()
        .filter_map(|c| {
            Some(Control {
                at: frames(c[0]),
                kind: EventKind::from_code(c[1] as u32)?,
                number: c[2].clamp(0.0, 127.0) as u8,
                value: c[3] as f32,
            })
        })
        .collect()
}

/// A cid as 32 hex digits.
pub fn cid_hex(cid: &[u8; 16]) -> String {
    cid.iter().map(|b| format!("{b:02x}")).collect()
}

fn cid_of(hex: &str) -> Option<[u8; 16]> {
    let mut out = [0u8; 16];
    if hex.len() != 32 {
        return None;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

fn slot_of(slot: i32) -> Option<Slot> {
    match slot {
        -1 => Some(Slot::Instrument),
        0.. if (slot as usize) < ripple_engine::INSERTS => Some(Slot::Insert(slot as usize)),
        _ => None,
    }
}

/// The page's engine, on the control side.
/// What an export's engine shares with the live backend ([`Backend::offline_parts`]).
pub struct OfflineParts {
    samples: HashMap<u32, Arc<Sample>>,
    next_sample: u32,
    modules: HashMap<PathBuf, Arc<ripple_vst3::Module>>,
    folders: Vec<PathBuf>,
    sandbox: bool,
    ara: ara::Shared,
}

pub struct Backend {
    ctl: Controller,
    samples: HashMap<u32, Arc<Sample>>,
    next_sample: u32,
    tracks: usize,
    /// Plug-ins on tracks, by (track, slot).
    plugins: HashMap<(usize, i32), plugin::Control>,
    /// W1: each owner's insert slots' sidechains as last sent.
    plug_keys: HashMap<usize, [Option<usize>; ripple_engine::INSERTS]>,
    /// Plug-ins loaded from now on run in a sandbox, each in a child process of its own
    /// (`sandbox`): a crash takes only the plug-in down.
    sandbox: bool,
    /// Plug-in automation as the engine plays it, by (track, slot, id), and the value last
    /// shown in the plug-in's window, so its knobs follow ([`Backend::follow`]).
    #[allow(clippy::type_complexity)]
    plug_auto: HashMap<(usize, i32, u32), (Arc<Envelope>, f64)>,
    /// When the windows were last shown automation's values.
    followed: std::time::Instant,
    /// The plug-ins' own edits (their windows', their audio halves') since the page was last
    /// told, as JSON for the status.
    edits: Vec<Value>,
    modules: HashMap<PathBuf, Arc<ripple_vst3::Module>>,
    max_block: usize,
    /// How its plug-ins run: in real time, or offline for an export's engine.
    mode: ripple_vst3::Mode,
    /// The tracks native MIDI input plays, one bit each ([`midi::targets_mask`]).
    midi_targets: Arc<midi::SharedTracks>,
    /// The notes and CCs the page maps to its controls (`midimapped`).
    midi_mapped: Arc<midi::Mapped>,
    /// Grid controllers' pads as notes (`surfacepads`).
    surface_pads: Arc<surface::Pads>,
    /// Push 2's display over USB (`pushdisplay`).
    pub push_display: push_display::Display,
    /// Where plug-ins are looked for.
    pub folders: Vec<PathBuf>,
    takes: Vec<Recording>,
    /// Armed tracks and the interface inputs tracks listen to, as last sent (to say why a
    /// take came back empty), and the engine's record counters as of the last hand-out.
    armed: std::collections::BTreeSet<usize>,
    inputs: HashMap<usize, (usize, bool)>,
    rec_seen: recording::TakeReport,
    /// The analyser while the page shows it: frames in, bands out.
    #[allow(clippy::type_complexity)]
    spectrum: Option<(Box<ripple_engine::master::Spectrum>, Vec<f32>, Vec<f32>)>,
    /// The probes the status carries (Spectrum and Tuner devices), and room to read one.
    probes: Vec<usize>,
    probe_frames: Vec<f32>,
    /// The CV devices' and MIDI Monitors' board slots the status carries.
    cv_boards: Vec<usize>,
    probe_an: Option<(Box<ripple_engine::master::Spectrum>, Vec<f32>)>,
    /// The free device chains as last sent.
    devices: devices::Devices,
    /// The song's ARA document controllers (shared with an export's backend), the tracks
    /// whose clips ARA plug-ins play as the page last said, the song's tempo, and what the
    /// plug-ins have told so far.
    ara: ara::Shared,
    ara_tracks: Vec<ara::AraTrack>,
    ara_tempo: (f64, (u32, u32)),
    ara_updates: ripple_vst3::Updates,
    /// The CPU meters, and the lane whose devices the status carries (`cpuwatch`).
    cpu: ripple_engine::cpu::Meters,
    cpu_watch: Option<usize>,
}

impl Backend {
    /// The backend and the engine to run on the audio thread.
    pub fn new(config: Config) -> (Backend, Engine) {
        let tracks = config.tracks;
        let max_block = config.max_block;
        // The engine's workers run as audio threads do.
        ripple_engine::pool::set_thread_init(audio::worker_init);
        let (engine, ctl) = ripple_engine::new(config);
        let cpu = ripple_engine::cpu::Meters::new(ctl.status());
        let b = Backend {
            ctl,
            samples: HashMap::new(),
            next_sample: 1,
            tracks,
            plugins: HashMap::new(),
            plug_keys: HashMap::new(),
            sandbox: plugin::SANDBOX_BY_DEFAULT,
            plug_auto: HashMap::new(),
            followed: std::time::Instant::now(),
            edits: Vec::new(),
            modules: HashMap::new(),
            max_block,
            mode: ripple_vst3::Mode::Realtime,
            midi_targets: Default::default(),
            midi_mapped: Default::default(),
            surface_pads: Default::default(),
            push_display: Default::default(),
            folders: ripple_vst3::standard_folders(),
            takes: Vec::new(),
            armed: Default::default(),
            inputs: HashMap::new(),
            rec_seen: Default::default(),
            spectrum: None,
            probes: Vec::new(),
            probe_frames: Vec::new(),
            cv_boards: Vec::new(),
            probe_an: None,
            devices: Default::default(),
            ara: Default::default(),
            ara_tracks: Vec::new(),
            ara_tempo: (120.0, (4, 4)),
            ara_updates: Default::default(),
            cpu,
            cpu_watch: None,
        };
        (b, engine)
    }

    /// Sends the engine a command of its own (an export's taps, say).
    pub fn send_command(&mut self, c: Command) {
        self.send(c);
    }

    fn send(&mut self, c: Command) {
        // The queue holds 16k commands and is drained every block; if it is ever full, the
        // command is dropped and counted, as the browser's engine does.
        let _ = self.ctl.send(c);
    }

    /// Stop all sound (the page's and the native UI's panic): stops the transport, releases
    /// every held note (a seek to where it stands: instruments, MIDI effects and plug-ins let
    /// go, the sustain pedal comes up) and makes every audio effect afresh, so delays, reverbs
    /// and filters hold nothing. Returns how many effects were renewed.
    pub fn stop_all_sound(&mut self) -> usize {
        self.send(Command::Stop);
        let at = self.ctl.status().position();
        self.send(Command::Seek(at));
        let mut out = Vec::new();
        let n = self.devices.renew_effects(&self.ctl, |c| out.push(c));
        for c in out {
            self.send(c);
        }
        n
    }

    /// Audio for clips; returns the id clips use.
    pub fn add_sample(&mut self, left: Vec<f32>, right: Vec<f32>) -> u32 {
        let id = self.next_sample;
        self.next_sample += 1;
        self.samples.insert(id, Arc::new(Sample::new(left, right)));
        id
    }

    /// The audio with id `id` (from [`Backend::add_sample`]); none for -1 or an unknown id.
    fn sample_of(&self, id: i64) -> Option<Arc<Sample>> {
        u32::try_from(id)
            .ok()
            .and_then(|id| self.samples.get(&id).cloned())
    }

    /// Frees what the engine has let go of, and hears plug-ins that changed their latency
    /// (the engine then compensates again). Call it often (every UI frame).
    pub fn collect(&mut self) {
        self.ctl.collect();
        let mut changed = false;
        for p in self.plugins.values() {
            changed |= p.refresh_latency().is_some();
        }
        if changed {
            self.send(Command::LatencyChanged);
        }
        self.gather_edits();
        // Instances isolated patches moved from (into or out of their processes) close here.
        ripple_pd::remote::maintain();
        // ARA plug-ins tell their analysis and edits (the live backend only).
        if self.mode == ripple_vst3::Mode::Realtime {
            if let Ok(docs) = self.ara.lock() {
                self.ara_updates = docs.poll();
            }
        }
        if self.followed.elapsed().as_millis() >= FOLLOW_MS {
            self.followed = std::time::Instant::now();
            let at = self.ctl.status().position();
            self.follow(at);
        }
    }

    /// The plug-ins' own edits since last asked (a native UI's, as the status hands them to
    /// the page): `{track, slot, id, value, gesture}`, oldest first.
    pub fn take_edits(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.edits)
    }

    /// Hears what each plug-in changed itself (its window's gestures, its audio half's
    /// moves), for the page: recording automation, and overriding it.
    fn gather_edits(&mut self) {
        for (&(track, slot), p) in &self.plugins {
            for e in p.take_edits() {
                let gesture = match e.gesture {
                    ripple_vst3::Gesture::Begin => "begin",
                    ripple_vst3::Gesture::Move => "move",
                    ripple_vst3::Gesture::End => "end",
                };
                let value = e.value.is_finite().then_some(e.value);
                self.edits.push(json!({ "track": track, "slot": slot, "id": e.id, "value": value, "gesture": gesture }));
            }
        }
        // A page that stopped asking doesn't make this grow for ever.
        if self.edits.len() > 4096 {
            let extra = self.edits.len() - 4096;
            self.edits.drain(..extra);
        }
    }

    /// Shows each automated plug-in parameter's value at timeline frame `at` in the plug-in's
    /// own window (setParamNormalized, here on the UI thread), when it changed: its knobs move
    /// with the automation. Never on the audio thread; throttled by [`Backend::collect`].
    pub fn follow(&mut self, at: u64) {
        for (&(track, slot, id), (env, shown)) in self.plug_auto.iter_mut() {
            let Some(v) = env.at(at) else { continue };
            let v = (v as f64).clamp(0.0, 1.0);
            if (v - *shown).abs() < 1e-5 {
                continue;
            }
            if let Some(p) = self.plugins.get(&(track, slot)) {
                p.show_param(id, v);
                *shown = v;
            }
        }
    }

    /// Handles one message from the page; some have an answer.
    /// The engine's session clip for a page's one (`None` if its sample isn't known).
    fn session_clip(&self, c: LaunchClip) -> Option<Box<SessionClip>> {
        let audio = match c.audio {
            Some(a) => Some(Clip {
                id: 0,
                start: 0,
                offset: frames(a.offset),
                len: frames(a.len),
                gain: a.gain,
                fade_in: a.fade_in.max(0.0) as u32,
                fade_out: a.fade_out.max(0.0) as u32,
                sample: self.samples.get(&a.sample).cloned()?,
                shape: None,
            }),
            None => None,
        };
        let midi = c.midi.map(|m| MidiClip {
            id: 0,
            start: 0,
            len: frames(m.len),
            notes: {
                let (notes, odds) = notes_of(&m.notes);
                Arc::new(Notes::with_odds(notes, odds, controls_of(&m.controls)))
            },
        });
        Some(Box::new(SessionClip {
            audio,
            midi,
            len: frames(c.len),
            origin: c.origin.map(frames),
        }))
    }

    pub fn handle(&mut self, m: Msg) -> Option<Value> {
        match m {
            Msg::Clip {
                track,
                clip,
                sample,
                start,
                offset,
                len,
                gain,
                fade_in,
                fade_out,
                power_in,
                power_out,
                gain_env,
                pan_env,
                warp,
            } => {
                let s = self.samples.get(&sample).cloned()?;
                let pts = |p: Vec<(f64, f32)>| p.into_iter().map(|(f, v)| (frames(f), v)).collect();
                let shape = ClipShape::make(power_in, power_out, pts(gain_env), pts(pan_env));
                let clip = Clip {
                    id: clip,
                    start: frames(start),
                    offset: frames(offset),
                    len: frames(len),
                    gain,
                    fade_in: fade_in.max(0.0) as u32,
                    fade_out: fade_out.max(0.0) as u32,
                    sample: s,
                    shape,
                };
                self.send(match warp {
                    Some(w) => Command::AddWarpedClip {
                        track,
                        clip,
                        warp: Box::new(w.make()),
                    },
                    None => Command::AddClip { track, clip },
                });
            }
            Msg::Free { sample } => {
                self.samples.remove(&sample);
            }
            Msg::Remove { track, clip } => self.send(Command::RemoveClip { track, id: clip }),
            Msg::Move { track, clip, start } => self.send(Command::MoveClip {
                track,
                id: clip,
                start: frames(start),
            }),
            Msg::Clear => self.send(Command::RemoveAllClips),
            Msg::Play => self.send(Command::Play),
            Msg::Stop => self.send(Command::Stop),
            Msg::Panic => {
                let renewed = self.stop_all_sound();
                return Some(json!({ "type": "panic", "renewed": renewed }));
            }
            Msg::Seek { frame, seq } => {
                self.send(Command::Seek(frames(frame)));
                // The status says this seq only once the engine has moved (gaps-found 6).
                self.send(Command::Ack(seq));
            }
            Msg::Master { gain } => self.send(Command::SetMasterGain(gain)),
            Msg::Gain { track, gain } => self.send(Command::SetTrackGain { track, gain }),
            Msg::Pan { track, pan } => self.send(Command::SetTrackPan { track, pan }),
            Msg::Mute { track, on } => self.send(Command::SetTrackMute { track, mute: on }),
            Msg::SendsOnly { track, on } => self.send(Command::SetTrackSendsOnly { track, on }),
            Msg::TrackDelay { track, frames } => self.send(Command::SetTrackDelay {
                track,
                frames,
                line: None,
            }),
            Msg::Active { track, on } => self.send(Command::SetTrackActive {
                track,
                active: on,
                rings: None,
            }),
            Msg::Solo { track, on } => self.send(Command::SetTrackSolo { track, solo: on }),
            Msg::Input {
                track,
                channel,
                stereo,
            } => {
                let input = channel.filter(|c| *c >= 0).map(|c| TrackInput {
                    channel: c as u16,
                    stereo,
                });
                match input {
                    Some(i) => self.inputs.insert(track, (i.channel as usize, i.stereo)),
                    None => self.inputs.remove(&track),
                };
                self.send(Command::SetTrackInput { track, input });
            }
            Msg::Arm { track, on } => {
                if on {
                    self.armed.insert(track);
                } else {
                    self.armed.remove(&track);
                }
                self.send(Command::SetTrackArm { track, arm: on })
            }
            Msg::Monitor { track, mode } => {
                let monitor = match mode.as_str() {
                    "in" => Monitor::In,
                    "off" => Monitor::Off,
                    _ => Monitor::Auto,
                };
                self.send(Command::SetTrackMonitor { track, monitor });
            }
            Msg::Record { on } => self.send(Command::SetRecording(on)),
            Msg::Offset { frames: f } => self.ctl.set_record_offset(frames(f)),
            Msg::Loop { start, end } => self.send(Command::SetLoop(
                (end > start).then_some((frames(start), frames(end))),
            )),
            Msg::Tempo {
                bpm,
                beats,
                unit,
                offset,
            } => self.send(Command::SetTempo {
                bpm,
                beats,
                unit,
                offset: frames(offset),
            }),
            Msg::Tempomap {
                offset,
                points,
                meters,
            } => self.send(Command::SetTempoMap(tempo_map(offset, &points, &meters))),
            Msg::Metronome { on } => self.send(Command::SetMetronome(on)),
            Msg::Countin { frames: f } => self.send(Command::SetCountIn(frames(f))),
            Msg::Nudge { frames: f } => {
                if f.is_finite() {
                    self.send(Command::NudgePhase(f.round() as i64));
                }
            }
            Msg::Fx {
                track,
                sends,
                sends_pre,
                eq,
                comp,
                saturator,
                gate,
                utility,
                chain,
                effects,
                output,
                sidechain,
            } => {
                for (name, v) in effects.unwrap_or_default() {
                    // The MIDI effects come with them, as numbers in
                    // `MidiFxSettings::from_floats`'s order (core/lite.js midiFxFloats).
                    if name == "midifx" {
                        self.send(Command::SetMidiFx {
                            track,
                            settings: ripple_engine::midifx::MidiFxSettings::from_floats(&v),
                        });
                        continue;
                    }
                    let effect = Device::from_name(&name).and_then(|d| Effect::from_floats(d, &v));
                    if let Some(effect) = effect {
                        self.send(Command::SetTrackEffect { track, effect });
                    }
                }
                if let Some(x) = saturator {
                    self.send(Command::SetTrackSaturator {
                        track,
                        saturator: x.settings(),
                    });
                }
                if let Some(x) = gate {
                    self.send(Command::SetTrackGate {
                        track,
                        gate: x.settings(),
                    });
                }
                if let Some(x) = utility {
                    self.send(Command::SetTrackUtility {
                        track,
                        utility: x.settings(),
                    });
                }
                if let Some(chain) = chain.as_deref().and_then(chain_of) {
                    self.send(Command::SetTrackChain { track, chain });
                }
                if let Some(o) = output {
                    self.send(Command::SetTrackOutput {
                        track,
                        output: usize::try_from(o).ok(),
                    });
                }
                if let Some(k) = sidechain {
                    for (device, source, pre) in [
                        (Device::Comp, k.comp, k.comp_pre),
                        (Device::Gate, k.gate, k.gate_pre),
                    ] {
                        self.send(Command::SetSidechain {
                            track,
                            device,
                            source: source.and_then(|s| usize::try_from(s).ok()),
                            pre,
                        });
                    }
                }
                // A return sends only to the returns after it.
                let first = track
                    .checked_sub(ripple_engine::RETURN_LANE)
                    .map_or(0, |r| r + 1);
                for (send, amount) in sends.unwrap_or_default().into_iter().enumerate() {
                    if send < first {
                        continue;
                    }
                    self.send(Command::SetTrackSend {
                        track,
                        send,
                        amount,
                    });
                }
                for (send, pre) in sends_pre.unwrap_or_default().into_iter().enumerate() {
                    if send >= first {
                        self.send(Command::SetSendPre { track, send, pre });
                    }
                }
                if let Some(e) = eq {
                    self.send(Command::SetTrackEq {
                        track,
                        eq: e.settings(),
                    });
                }
                if let Some(c) = comp {
                    self.send(Command::SetTrackComp {
                        track,
                        comp: c.settings(),
                    });
                }
            }
            Msg::Masterfx { eq, comp, limiter } => {
                if let Some(e) = eq {
                    self.send(Command::SetMasterEq(e.settings()));
                }
                if let Some(c) = comp {
                    self.send(Command::SetMasterComp(c.settings()));
                }
                if let Some(l) = limiter {
                    self.send(Command::SetLimiter(LimiterSettings {
                        on: l.on,
                        gain_db: l.gain,
                        ceiling_db: l.ceiling,
                        release_ms: l.release,
                    }));
                }
            }
            Msg::Loudreset => self.send(Command::ResetLoudness),
            Msg::Cpuwatch { lane } => {
                self.cpu.watch(self.ctl.status(), lane);
                self.cpu_watch = lane;
            }
            Msg::Spectrum { on } => {
                self.spectrum = on.then(|| {
                    use ripple_engine::master::{Spectrum, BANDS, SCOPE};
                    (
                        Box::new(Spectrum::new()),
                        vec![0.0; SCOPE],
                        vec![0.0; BANDS],
                    )
                });
            }
            Msg::Returns { list } => {
                for (ret, r) in list.into_iter().enumerate() {
                    self.send(Command::SetReturnGain { ret, gain: r.gain });
                    self.send(Command::SetReturnPan { ret, pan: r.pan });
                    self.send(Command::SetReturnMute { ret, mute: r.mute });
                }
            }
            Msg::Midi {
                track,
                clip,
                start,
                len,
                notes,
                controls,
            } => {
                let (notes, odds) = notes_of(&notes);
                let clip = MidiClip {
                    id: clip,
                    start: frames(start),
                    len: frames(len),
                    notes: Arc::new(Notes::with_odds(notes, odds, controls_of(&controls))),
                };
                self.send(Command::AddMidiClip { track, clip });
            }
            Msg::Devices {
                track,
                units,
                order,
                racks,
                chains,
                plug_keys,
            } => {
                if let Some(keys) = plug_keys {
                    self.set_plug_keys(track, &keys);
                }
                let mut out = Vec::new();
                self.devices
                    .apply(&self.ctl, track, units, order, racks, chains, |c| {
                        out.push(c)
                    });
                for c in out {
                    self.send(c);
                }
            }
            Msg::Automation {
                track,
                param,
                points,
            } => {
                let param = Param::from_index(param)?;
                let envelope = envelope_of(&points);
                self.send(Command::SetAutomation {
                    track,
                    param,
                    envelope,
                });
            }
            Msg::Timing {
                bpm,
                beats,
                unit,
                offset,
                points,
                meters,
                keep,
                at,
                seq,
            } => {
                let map = tempo_map(offset, &points, &meters);
                self.send(Command::Retime {
                    bpm,
                    beats,
                    unit,
                    offset: frames(offset),
                    map,
                    keep,
                    at: at.filter(|a| *a >= 0.0).map(frames),
                });
                if let Some(seq) = seq {
                    self.send(Command::Ack(seq));
                }
            }
            Msg::Slot {
                track,
                scene,
                clip,
                info,
            } => {
                let slot = match clip {
                    Some(c) => Some(Box::new(SlotEntry {
                        env: c.env.as_ref().and_then(SlotEnvJson::env),
                        clip: *self.session_clip(c)?,
                        info: info.info(),
                    })),
                    None => None,
                };
                self.send(Command::SetSlot { track, scene, slot })
            }
            Msg::Launchslot {
                track,
                scene,
                at,
                origin,
            } => self.send(Command::LaunchSlot {
                track,
                scene,
                at: frames(at),
                origin: origin.filter(|o| *o >= 0.0).map(frames),
            }),
            Msg::Repeat {
                track,
                scene,
                quant,
            } => {
                let q = match quant[0] as u32 {
                    1 => Quant::Bars(quant[1].max(1.0) as u32),
                    2 => Quant::Beats(quant[1]),
                    _ => Quant::None,
                };
                self.send(Command::Repeat {
                    track,
                    repeat: scene.map(|s| (s, q)),
                })
            }
            Msg::Sessionseed { seed } => self.send(Command::SeedSession(seed.max(0.0) as u64)),
            Msg::Launch { track, at, clip } => {
                let clip = match clip {
                    Some(c) => Some(self.session_clip(c)?),
                    None => None,
                };
                self.send(Command::Launch {
                    track,
                    clip,
                    at: frames(at),
                });
            }
            Msg::Arrangement => self.send(Command::BackToArrangement),
            Msg::Midiremove { track, clip } => {
                self.send(Command::RemoveMidiClip { track, id: clip })
            }
            Msg::Midimove { track, clip, start } => self.send(Command::MoveMidiClip {
                track,
                id: clip,
                start: frames(start),
            }),
            Msg::Instrument { track, synth, kind } => {
                let on = synth.is_some();
                self.send(Command::SetInstrument {
                    track,
                    synth: synth.map(|s| s.settings()),
                });
                if on {
                    // The fixed kinds, or a registered instrument by name (ripple_engine::kinds).
                    let kind = Kind::named(kind.as_deref().unwrap_or("synth"));
                    self.send(Command::SetInstrumentKind { track, kind });
                }
            }
            Msg::Sampler {
                track,
                sample,
                settings,
            } => {
                if let Some(s) = settings {
                    self.send(Command::SetSampler {
                        track,
                        settings: s.settings(),
                    });
                }
                if let Some(id) = sample {
                    let sample = self.sample_of(id);
                    self.send(Command::SetSamplerSample { track, sample });
                }
            }
            Msg::Synth3 {
                track,
                kind,
                floats,
            } => {
                let mut v = Box::new([0.0f32; ripple_engine::instrument::SYNTH3_FLOATS]);
                for (a, b) in v.iter_mut().zip(&floats) {
                    *a = *b;
                }
                self.send(Command::SetSynth3 {
                    track,
                    kind,
                    floats: v,
                });
            }
            Msg::Instsample {
                track,
                code,
                sample,
            } => {
                let sample = self.sample_of(sample);
                self.send(Command::SetInstrumentSample {
                    track,
                    code,
                    sample,
                });
            }
            Msg::Pdpatch { text } => {
                ripple_engine::kinds::pd_effect::register(&text);
            }
            Msg::Pdisolate { on } => {
                let failed = pd_host::set_isolated(on);
                return Some(json!({ "type": "pdisolate", "on": on, "failed": failed }));
            }
            Msg::Pdrestart { hash } => {
                let r = u64::from_str_radix(&hash, 16)
                    .map_err(|_| "no such patch".to_string())
                    .and_then(ripple_pd::remote::restart);
                return Some(match r {
                    Ok(n) => json!({ "type": "pdrestart", "hash": hash, "restarted": n }),
                    Err(e) => json!({ "type": "pdrestart", "hash": hash, "error": e }),
                });
            }
            Msg::Pdconsole => {
                let list = ripple_engine::kinds::pd_effect::consoles_json();
                let list: Value = serde_json::from_str(&list).unwrap_or_else(|_| json!([]));
                return Some(json!({ "type": "pdconsole", "list": list }));
            }
            Msg::Deviceir {
                track,
                slot,
                sample,
            } => {
                if let Some(s) = self.sample_of(sample) {
                    let _ = self.ctl.device_ir(track, slot, &s);
                }
            }
            Msg::CvBoards { ids } => {
                use ripple_engine::kinds::cv_io::BOARD_SLOTS;
                self.cv_boards = ids.into_iter().filter(|&i| i < BOARD_SLOTS).collect();
                self.cv_boards.truncate(BOARD_SLOTS);
            }
            Msg::Externalping { key, ping } => {
                let ok = ripple_engine::external::bus().is_some_and(|b| b.ask_ping(key, ping));
                return Some(serde_json::json!({ "type": "externalping", "key": key, "ok": ok }));
            }
            Msg::Probes { ids } => {
                self.probes = ids
                    .into_iter()
                    .filter(|&i| i < ripple_engine::kinds::spectrum::PROBES)
                    .take(ripple_engine::kinds::spectrum::PROBES)
                    .collect();
                if self.probe_frames.is_empty() {
                    self.probe_frames = vec![0.0; ripple_engine::kinds::spectrum::PROBE_FRAMES];
                }
            }
            Msg::Synth2 {
                track,
                kind,
                floats,
            } => match kind.as_str() {
                "drift" => self.send(Command::SetDrift {
                    track,
                    settings: Box::new(ripple_engine::drift::DriftSettings::from_floats(&floats)),
                }),
                "fm" => self.send(Command::SetFm {
                    track,
                    settings: Box::new(ripple_engine::fm::FmSettings::from_floats(&floats)),
                }),
                _ => {}
            },
            Msg::Zone {
                track,
                zone,
                sample,
                settings,
            } => {
                if let Some(s) = settings {
                    self.send(Command::SetSamplerZone {
                        track,
                        zone,
                        settings: s.settings(),
                    });
                }
                if let Some(id) = sample {
                    let sample = self.sample_of(id);
                    self.send(Command::SetSamplerZoneSample {
                        track,
                        zone,
                        sample,
                    });
                }
            }
            Msg::Wavetable {
                track,
                floats,
                tables,
            } => {
                if let Some(v) = floats {
                    self.send(Command::SetWavetable {
                        track,
                        settings: Box::new(WavetableSettings::from_floats(&v)),
                    });
                }
                for (osc, src) in tables.unwrap_or_default().iter().enumerate().take(2) {
                    let table = match (src.builtin, src.sample) {
                        (Some(i), _) => Wavetable::shared(i as usize),
                        (None, Some(id)) => self
                            .sample_of(id)
                            .map(|s| Arc::new(Wavetable::from_samples(&s.left))),
                        _ => None,
                    };
                    self.send(Command::SetWavetableTable { track, osc, table });
                }
            }
            Msg::Pad {
                track,
                pad,
                sample,
                settings,
            } => {
                if let Some(s) = settings {
                    self.send(Command::SetDrumPad {
                        track,
                        pad,
                        settings: s.settings(),
                    });
                }
                if let Some(id) = sample {
                    let sample = self.sample_of(id);
                    self.send(Command::SetDrumPadSample { track, pad, sample });
                }
            }
            Msg::Audition {
                track,
                pitch,
                velocity,
            } => self.send(Command::Audition {
                track,
                pitch: pitch.min(127),
                velocity,
            }),
            Msg::Note {
                track,
                pitch,
                velocity,
                channel,
            } if channel > 0 => {
                let event = ripple_engine::NoteEvent::note(
                    0,
                    velocity > 0.0,
                    pitch.min(127),
                    velocity.max(0.0),
                );
                self.send(Command::Played {
                    track,
                    event: event.on_channel(channel.min(16)),
                });
            }
            Msg::Note {
                track,
                pitch,
                velocity,
                ..
            } => {
                if velocity > 0.0 {
                    self.send(Command::NoteOn {
                        track,
                        pitch,
                        velocity,
                    });
                } else {
                    self.send(Command::NoteOff { track, pitch });
                }
            }
            Msg::Control {
                track,
                kind,
                number,
                value,
                channel,
            } => {
                if let Some(kind) = EventKind::from_code(kind) {
                    if channel > 0 {
                        let event =
                            ripple_engine::NoteEvent::control(0, kind, number.min(127), value);
                        self.send(Command::Played {
                            track,
                            event: event.on_channel(channel.min(16)),
                        });
                    } else {
                        self.send(Command::Control {
                            track,
                            kind,
                            number: number.min(127),
                            value,
                        });
                    }
                }
            }
            Msg::Midimpe { on } => self
                .midi_mapped
                .mpe
                .store(on, std::sync::atomic::Ordering::Relaxed),
            Msg::Surfacepads {
                device,
                pads,
                tracks,
            } => self.surface_pads.set(&device, &pads, &tracks),
            Msg::Pushdisplay { data } => {
                let runs = if data.is_empty() {
                    Some(Vec::new())
                } else {
                    ara::unbase64(&data)
                };
                if let Some(runs) = runs {
                    self.push_display.show(&runs);
                }
            }
            Msg::Midimapped { ccs, notes, maps } => match maps {
                Some(list) => self.midi_mapped.set_entries(list),
                None => self.midi_mapped.set(&ccs, &notes),
            },
            Msg::Takes { ref_ } => {
                let more = self.ctl.take_recordings();
                self.takes.extend(more);
                return Some(json!({ "type": "takes", "ref": ref_, "count": self.takes.len() }));
            }
            Msg::Plugins => return Some(json!({ "type": "plugins", "list": self.plugin_list() })),
            Msg::Plugin {
                track,
                slot,
                path,
                cid,
                state,
                in_app,
            } => {
                return Some(
                    match self.set_plugin(track, slot, path, cid, state, in_app) {
                        Ok(v) => v,
                        Err(e) => {
                            json!({ "type": "plugin", "track": track, "slot": slot, "error": e })
                        }
                    },
                );
            }
            Msg::Params { track, slot } => {
                let list: Vec<Value> = self.plugins.get(&(track, slot)).map_or(Vec::new(), |p| {
                    p.params()
                        .into_iter()
                        .map(|q| json!({ "id": q.id, "name": q.name, "units": q.units, "steps": q.steps, "default": q.default, "value": q.value, "text": p.param_text(q.id, q.value) }))
                        .collect()
                });
                return Some(
                    json!({ "type": "params", "track": track, "slot": slot, "list": list }),
                );
            }
            Msg::Param {
                track,
                slot,
                id,
                value,
            } => {
                if let Some(p) = self.plugins.get(&(track, slot)) {
                    p.set_param(id, value);
                    return Some(
                        json!({ "type": "param", "track": track, "slot": slot, "id": id, "text": p.param_text(id, value) }),
                    );
                }
            }
            Msg::Pluginauto {
                track,
                slot,
                id,
                points,
            } => {
                let s = slot_of(slot)?;
                let envelope = envelope_of(&points);
                // Kept here too, so the plug-in's window can show what automation plays.
                match &envelope {
                    Some(e) => {
                        self.plug_auto
                            .insert((track, slot, id), (e.clone(), f64::NAN));
                    }
                    None => {
                        self.plug_auto.remove(&(track, slot, id));
                    }
                }
                self.send(Command::SetPluginAutomation {
                    track,
                    slot: s,
                    id,
                    envelope,
                });
            }
            Msg::Miditargets { tracks } => self.midi_targets.store(midi::targets_mask(&tracks)),
            Msg::Route(r) => {
                for c in r.commands() {
                    self.send(c);
                }
            }
            Msg::Crossfader { pos } => self.send(Command::SetCrossfader(pos)),
            Msg::Punch { start, end } => self.send(routing::punch(start, end)),
            Msg::Cue { sample, gain } => {
                let sample = self.sample_of(sample);
                self.send(Command::SetCue { sample, gain });
            }
            Msg::Sandbox { on } => self.sandbox = on,
            Msg::Ara {
                tracks,
                bpm,
                beats,
                unit,
            } => {
                self.ara_tracks = tracks;
                if bpm > 0.0 {
                    self.ara_tempo = (bpm, (beats.max(1), unit));
                }
                self.sync_ara();
            }
            Msg::Araarchive => {
                let list: Vec<Value> = self
                    .ara
                    .lock()
                    .map(|d| d.archives())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(factory, name, archive, bytes)| {
                        json!({ "factory": factory, "name": name, "archive": archive, "data": ara::base64(&bytes) })
                    })
                    .collect();
                return Some(json!({ "type": "araarchive", "list": list }));
            }
            Msg::Araload {
                factory,
                archive,
                data,
            } => {
                if let (Some(bytes), Ok(mut docs)) = (ara::unbase64(&data), self.ara.lock()) {
                    docs.load(factory, archive, bytes);
                }
            }
            Msg::Araclear => {
                self.ara_tracks.clear();
                if let Ok(mut d) = self.ara.lock() {
                    d.clear();
                }
            }
            Msg::Extout { track, pair } => self.send(Command::SetTrackExtOut { track, pair }),
            Msg::Cueout { pair } => self.send(Command::SetCueOutput(pair)),
            Msg::State { track, slot } => {
                let state = self.plugins.get(&(track, slot)).map(|p| p.state());
                return Some(
                    json!({ "type": "state", "track": track, "slot": slot, "state": state }),
                );
            }
        }
        None
    }

    /// The playhead as the engine last told it, frames.
    pub fn position(&self) -> u64 {
        self.ctl.status().position()
    }

    /// Recording ends now and every take comes back whole (gaps-found 5): the record switch
    /// goes off here, and the takes wait for the engine to have turned it off (at most a
    /// quarter of a second, should the interface have stopped), so a take is never cut while
    /// the engine is still writing it. The desktop app's page asks this way (`GET
    /// /takes?end=1`), as its own `record` message may come after the request.
    pub fn finish_takes(&mut self) -> Vec<Recording> {
        self.send(Command::SetRecording(false));
        let until = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while self.ctl.status().recording() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.take_takes()
    }

    /// What the engine lost recording since the last call: blocks the record ring had no room
    /// for, and blocks armed tracks had no input for.
    pub fn take_report(&mut self) -> recording::TakeReport {
        let st = self.ctl.status();
        let now = recording::TakeReport {
            dropped: st.record_dropped(),
            missed: st.record_missed(),
        };
        let seen = std::mem::replace(&mut self.rec_seen, now);
        recording::TakeReport {
            dropped: now.dropped - seen.dropped,
            missed: now.missed - seen.missed,
        }
    }

    /// The armed tracks recording the interface: (track, channel, stereo).
    pub fn armed_inputs(&self) -> Vec<recording::ArmedInput> {
        self.armed
            .iter()
            .filter_map(|&t| self.inputs.get(&t).map(|&(c, s)| (t, c, s)))
            .collect()
    }

    /// The finished takes (ending any in progress), handed over once.
    pub fn take_takes(&mut self) -> Vec<Recording> {
        let more = self.ctl.take_recordings();
        self.takes.extend(more);
        std::mem::take(&mut self.takes)
    }

    /// Renumbers the tracks in one step ([`Command::Relane`], as the browser's engine does):
    /// lane `i` (`i < to.len()`) becomes lane `to[i]`, with everything the engine holds for it,
    /// and this side's free device chains as last sent move with them. False (nothing done)
    /// where it can't: `to` isn't a renumbering of the engine's tracks, the queue is full, or
    /// plug-ins or ARA hold tracks by lane on this side (the caller then sends the renumbered
    /// tracks again). For ripple-bridge's song sync (a native UI); the page doesn't send it.
    pub fn relane(&mut self, to: &[u32]) -> bool {
        if !self.plugins.is_empty()
            || !self.plug_keys.is_empty()
            || !self.plug_auto.is_empty()
            || !self.ara_tracks.is_empty()
        {
            return false;
        }
        if !matches!(self.ctl.relane(to), Ok(true)) {
            return false;
        }
        let Some(r) = ripple_engine::relane::Relane::new(to) else {
            return true;
        };
        self.devices.relane(|l| r.lane(l));
        self.cpu_watch = self.cpu_watch.map(|l| r.lane(l));
        true
    }

    /// How far recordings move earlier: the interface's round trip, in frames.
    pub fn set_record_offset(&mut self, frames: u64) {
        self.ctl.set_record_offset(frames);
    }

    fn module(&mut self, path: &str) -> Result<Arc<ripple_vst3::Module>, String> {
        let p = PathBuf::from(path);
        if let Some(m) = self.modules.get(&p) {
            return Ok(m.clone());
        }
        let m = ripple_vst3::Module::load(&p).map_err(|e| e.to_string())?;
        self.modules.insert(p, m.clone());
        Ok(m)
    }

    /// W1: the sidechain each insert slot's plug-in hears (from the page's devices message),
    /// sending only the slots that changed.
    fn set_plug_keys(&mut self, track: usize, keys: &[i64]) {
        let want: [Option<usize>; ripple_engine::INSERTS] = std::array::from_fn(|i| {
            keys.get(i)
                .and_then(|&k| usize::try_from(k).ok())
                .filter(|&k| k < ripple_engine::routing::SIDECHAINS)
        });
        let had = self.plug_keys.insert(track, want).unwrap_or_default();
        for (slot, (&key, was)) in want.iter().zip(had).enumerate() {
            if key != was {
                self.send(Command::SetPluginKey { track, slot, key });
            }
        }
    }

    fn plugin_list(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        for path in ripple_vst3::find(&self.folders) {
            let Some(path) = path.to_str().map(String::from) else {
                continue;
            };
            match self.module(&path) {
                Ok(m) => {
                    for c in m.classes() {
                        out.push(json!({
                            "path": path, "cid": cid_hex(&c.cid), "name": c.name, "vendor": c.vendor,
                            "categories": c.categories, "instrument": c.is_instrument(),
                        }));
                    }
                }
                Err(e) => out.push(json!({ "path": path, "error": e })),
            }
        }
        out
    }

    fn set_plugin(
        &mut self,
        track: usize,
        slot: i32,
        path: Option<String>,
        cid: Option<String>,
        state: Option<Vec<u8>>,
        in_app: bool,
    ) -> Result<Value, String> {
        let is_return = track
            .checked_sub(ripple_engine::RETURN_LANE)
            .is_some_and(|r| r < ripple_engine::RETURNS);
        // A rack chain's instrument: its chain's lane, the instrument slot.
        let is_chain = slot == -1
            && ripple_engine::racks::chain_of(track).is_some_and(|(t, _)| t < self.tracks);
        if track >= self.tracks && !is_return && !is_chain {
            return Err("no such track".into());
        }
        let s = slot_of(slot).ok_or("no such slot")?;
        let Some(path) = path else {
            self.send(Command::SetPlugin {
                track,
                slot: s,
                plugin: None,
            });
            self.plugins.remove(&(track, slot));
            self.plug_auto.retain(|k, _| (k.0, k.1) != (track, slot));
            // Its sidechain goes with it (W1): a plug-in put there later hears none until keyed.
            if let Some(k) = usize::try_from(slot)
                .ok()
                .and_then(|i| self.plug_keys.get_mut(&track)?.get_mut(i))
            {
                if k.take().is_some() {
                    self.send(Command::SetPluginKey {
                        track,
                        slot: slot as usize,
                        key: None,
                    });
                }
            }
            return Ok(json!({ "type": "plugin", "track": track, "slot": slot, "name": null }));
        };
        let module = self.module(&path)?;
        let cid = match cid.as_deref().and_then(cid_of) {
            Some(c) => c,
            None => module
                .classes()
                .first()
                .map(|c| c.cid)
                .ok_or("the plug-in file holds no plug-in")?,
        };
        // An ARA plug-in in an effect slot of a track joins its factory's document (in this
        // process: ARA can't cross into a sandbox's).
        let ara_doc = if slot >= 0 && track < self.tracks {
            let mut docs = self.ara.lock().map_err(|_| "ARA is unavailable")?;
            match docs.factory(&module) {
                Some(f) => Some(docs.document(&f)?),
                None => None,
            }
        } else {
            None
        };
        let (control, processor): (plugin::Control, Box<dyn ripple_engine::Plugin>) =
            if let Some(doc) = &ara_doc {
                let (c, p) = module
                    .instantiate_ara(&cid, self.max_block, self.mode, doc)
                    .map_err(|e| e.to_string())?;
                (plugin::Control::Local(c), Box::new(p))
            } else if self.sandbox && !in_app {
                let info = module
                    .classes()
                    .into_iter()
                    .find(|c| c.cid == cid)
                    .ok_or("the plug-in file doesn't hold that plug-in")?;
                let (c, p) =
                    ripple_vst3::sandbox::spawn(&module.path, info, self.max_block, self.mode)
                        .map_err(|e| e.to_string())?;
                (plugin::Control::Sandboxed(c), Box::new(p))
            } else {
                let (c, p) = module
                    .instantiate_in(&cid, self.max_block, self.mode)
                    .map_err(|e| e.to_string())?;
                (plugin::Control::Local(c), Box::new(p))
            };
        if let Some(st) = state.filter(|s| !s.is_empty()) {
            control.set_state(&st).map_err(|e| e.to_string())?;
        }
        let name = control.info().name.clone();
        let instrument = control.info().is_instrument();
        let sandboxed = control.sandboxed();
        let editor = control.has_editor();
        let buses = control.buses();
        self.send(Command::SetPlugin {
            track,
            slot: s,
            plugin: Some(processor),
        });
        // The old control half goes after the engine has let go of its processor (collect()).
        self.plugins.insert((track, slot), control);
        // A new plug-in is shown its automation afresh.
        for (k, v) in self.plug_auto.iter_mut() {
            if (k.0, k.1) == (track, slot) {
                v.1 = f64::NAN;
            }
        }
        // An ARA plug-in takes its track's clips, if the page has said it plays them.
        let ara = ara_doc.map(|d| d.factory().id.clone());
        if ara.is_some() {
            self.sync_ara();
        }
        Ok(
            json!({ "type": "plugin", "track": track, "slot": slot, "name": name, "cid": cid_hex(&cid), "instrument": instrument, "sandboxed": sandboxed, "editor": editor, "ara": ara,
                // W1: its sidechain input's name, and its extra outputs (Audio From picks them).
                "key": buses.key,
                "outs": buses.outs.iter().map(|o| json!({ "name": o.name, "label": o.label(), "first": o.first, "channels": o.channels })).collect::<Vec<_>>() }),
        )
    }

    /// The ARA documents' models from the page's tracks (the live backend only: an export's
    /// plays what is there), then each ARA plug-in made the renderer of its track's clips, or
    /// of nothing.
    fn sync_ara(&mut self) {
        let ara_of = |p: &plugin::Control| {
            p.local()
                .and_then(|v| v.ara_document())
                .map(|d| d.factory().id.clone())
        };
        if self.mode == ripple_vst3::Mode::Realtime {
            let models = ara::models(
                &self.ara_tracks,
                self.ara_tempo.0,
                self.ara_tempo.1,
                |t, sl| self.plugins.get(&(t, sl)).and_then(ara_of),
                |id| self.sample_of(id),
            );
            if let Ok(mut docs) = self.ara.lock() {
                docs.apply(models);
            }
        }
        for (&(track, slot), p) in &self.plugins {
            if let Some(v) = p.local().filter(|v| v.is_ara()) {
                let plays = self
                    .ara_tracks
                    .iter()
                    .any(|t| t.track == track && t.slot == slot);
                v.ara_track(plays.then_some(track as i64));
            }
        }
    }

    /// The song's ARA documents (tests).
    pub fn ara_document(&self, factory: &str) -> Option<ripple_vst3::Document> {
        self.ara.lock().ok().and_then(|d| d.document_of(factory))
    }

    /// Opens a sandboxed plug-in's own window in its sandbox, owned by `owner` (the app's main
    /// window, an HWND) so it stays above it, and placed over it; or brings it to the front.
    /// `None` when the plug-in there runs in the app (its window is [`Self::open_editor`]'s).
    pub fn open_sandboxed_editor(
        &self,
        track: usize,
        slot: i32,
        owner: isize,
    ) -> Option<Result<(), String>> {
        let plugin::Control::Sandboxed(p) = self.plugins.get(&(track, slot))? else {
            return None;
        };
        // Each window opened a step down and right of the last (eight places, then over).
        static OPENED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(p.open_editor(owner, n).map(|_| ()).map_err(|e| {
            format!(
                "{}'s window didn't open in its sandbox: {}",
                p.info.name, e.0
            )
        }))
    }

    /// Opens a plug-in's own window inside `parent` (an HWND); returns it, its size and name.
    ///
    /// # Safety
    /// `parent` must be a live window, on the UI thread.
    pub unsafe fn open_editor(
        &self,
        track: usize,
        slot: i32,
        parent: *mut std::ffi::c_void,
        on_resize: Box<dyn Fn(i32, i32)>,
    ) -> Result<(ripple_vst3::Editor, (i32, i32), String), String> {
        let p = self.plugins.get(&(track, slot)).ok_or("no plug-in there")?;
        let p = p
            .local()
            .ok_or("this plug-in's window opens in its sandbox")?;
        let (editor, size) = p
            .open_editor(parent, on_resize)
            .map_err(|e| e.to_string())?;
        Ok((editor, size, p.info.name.clone()))
    }

    /// A second engine holding the song the page describes in `messages` (the same messages it
    /// sends live, from a fresh start), for an export: it shares this backend's audio and
    /// plug-in files, and loads its own plug-ins from their saved states, in VST3's offline
    /// mode (they may take their time for better quality). Messages that ask for
    /// an answer have it dropped. Render with [`render`] (on any thread); drop the backend on
    /// this one afterwards (it holds the plug-ins' control halves).
    pub fn offline(&mut self, messages: Vec<Msg>, start: u64) -> (Backend, Engine) {
        export::OfflineBuild::new(self.offline_parts(), messages, start).finish()
    }

    /// What an export's engine shares with this backend: its audio and plug-in files. Cheap
    /// (the audio is shared, not copied), so a lock on this backend is held only for this.
    pub fn offline_parts(&self) -> OfflineParts {
        OfflineParts {
            samples: self.samples.clone(),
            next_sample: self.next_sample,
            modules: self.modules.clone(),
            folders: self.folders.clone(),
            sandbox: self.sandbox,
            ara: self.ara.clone(),
        }
    }

    /// A fresh offline backend (VST3's offline mode) and engine from [`Backend::offline_parts`].
    pub(crate) fn from_parts(parts: OfflineParts) -> (Backend, Engine) {
        let (mut b, engine) = Backend::new(config(RENDER_BLOCK));
        b.samples = parts.samples;
        b.next_sample = parts.next_sample;
        b.modules = parts.modules;
        b.folders = parts.folders;
        b.sandbox = parts.sandbox;
        b.ara = parts.ara;
        b.mode = ripple_vst3::Mode::Offline;
        (b, engine)
    }

    /// Puts an offline engine at `start`, playing.
    pub(crate) fn start_offline(&mut self, engine: &mut Engine, start: u64) {
        let (mut l, mut r) = ([0.0f32; 0], [0.0f32; 0]);
        engine.process(&mut l, &mut r);
        self.collect();
        self.send(Command::Seek(start));
        self.send(Command::Play);
        engine.process(&mut l, &mut r);
        self.collect();
    }

    /// The engine's timed live-note input, for native MIDI ([`midi::MidiInputs`]); once.
    pub fn live_input(&mut self) -> Option<ripple_engine::LiveInput> {
        self.ctl.live_input()
    }

    /// The tracks native MIDI plays, as the page last said (`miditargets`).
    pub fn midi_targets(&self) -> Arc<midi::SharedTracks> {
        self.midi_targets.clone()
    }

    /// The notes and CCs the page maps to its controls, as it last said (`midimapped`).
    pub fn midi_mapped(&self) -> Arc<midi::Mapped> {
        self.midi_mapped.clone()
    }

    /// Grid controllers' pads as notes, as the page last said (`surfacepads`), for
    /// [`midi::MidiInputs::set_pads`].
    pub fn surface_pads(&self) -> Arc<surface::Pads> {
        self.surface_pads.clone()
    }

    /// How its plug-ins run: offline for an export's engine ([`Backend::offline`]).
    pub fn mode(&self) -> ripple_vst3::Mode {
        self.mode
    }

    /// The engine's shared status (transport, beat), for the clock and Link threads.
    pub fn engine_status(&self) -> Arc<ripple_engine::Status> {
        self.ctl.status().clone()
    }

    /// The CPU meters for the status (engine.js `status.cpu`): the engine's load, each
    /// track's, return's and the master's Performance Impact, each track's instrument's, and
    /// the watched lane's devices ([`ripple_engine::cpu::ROW`]), as shares of the deadline.
    fn cpu_status(&mut self) -> Value {
        let st = self.ctl.status().clone();
        self.cpu.update(&st);
        let r = |v: f32| (v * 10_000.0).round() / 10_000.0;
        let m = &self.cpu;
        let tracks: Vec<f32> = (0..self.tracks).map(|t| r(m.lane(t, &st))).collect();
        let inst: Vec<f32> = (0..self.tracks).map(|t| r(m.instrument(t, &st))).collect();
        let returns: Vec<f32> = (0..ripple_engine::RETURNS)
            .map(|i| r(m.lane(ripple_engine::RETURN_LANE + i, &st)))
            .collect();
        json!({
            "load": r(m.load()),
            "tracks": tracks,
            "inst": inst,
            "returns": returns,
            "master": r(m.lane(ripple_engine::MASTER_TRACK, &st)),
            "watch": self.cpu_watch,
            "row": self.cpu_watch.map(|_| m.row().iter().map(|&v| r(v)).collect::<Vec<f32>>()),
        })
    }

    /// What the page shows: the worklet's `status` message.
    pub fn status(&mut self) -> Value {
        let cpu = self.cpu_status();
        let st = self.ctl.status();
        // Sandboxed plug-ins whose process crashed: the page shows them as "crashed: reload".
        let pd_crashed: Vec<String> = ripple_pd::remote::crashed()
            .iter()
            .map(|h| format!("{h:016x}"))
            .collect();
        let crashed: Vec<[i64; 2]> = self
            .plugins
            .iter()
            .filter(|(_, p)| p.crashed())
            .map(|(&(t, sl), _)| [t as i64, sl as i64])
            .collect();
        // Sandboxed plug-ins that have come late (M26): [track, slot, late blocks, blocks], so
        // the page can show which one costs.
        let late: Vec<[i64; 4]> = self
            .plugins
            .iter()
            .filter_map(|(&(t, sl), p)| {
                let (late, blocks) = p.late();
                (late > 0).then_some([t as i64, sl as i64, late as i64, blocks as i64])
            })
            .collect();
        let mut peaks = Vec::with_capacity(self.tracks);
        let mut reductions = Vec::with_capacity(self.tracks);
        let mut pads = Vec::with_capacity(self.tracks);
        for t in 0..self.tracks {
            peaks.push(st.take_track_peak(t));
            reductions.push(st.take_track_reduction(t));
            pads.push(st.take_track_pads(t));
        }
        // Each track in (or once in) the session: [lane, then as rl_session_ptr's numbers].
        // The returns' rows (their envelope clips) at `RETURN_LANE + r`.
        let lanes = (0..self.tracks)
            .chain((0..ripple_engine::RETURNS).map(|r| ripple_engine::RETURN_LANE + r));
        let session: Vec<[f64; 10]> = lanes
            .filter_map(|t| {
                let v = st.session(t);
                if !v.active && v.launches == 0 && v.playing.is_none() && v.next.is_none() {
                    return None;
                }
                let p = v.playing.unwrap_or_default();
                let n = v.next.unwrap_or_default();
                let flags = v.active as u32
                    | (v.playing.is_some() as u32) << 1
                    | (v.next.is_some() as u32) << 2
                    | (n.stop as u32) << 3
                    | (n.auto as u32) << 4
                    | (n.follow as u32) << 5;
                let scene = |s: Option<u16>| s.map_or(-1.0, |s| s as f64);
                Some([
                    t as f64,
                    flags as f64,
                    v.launches as f64,
                    scene(p.scene),
                    p.base as f64,
                    p.start as f64,
                    p.loop_start as f64,
                    p.loop_len as f64,
                    scene(n.scene),
                    n.at as f64,
                ])
            })
            .collect();
        let master = st.take_master_peak();
        let mr = st.take_master_reduction();
        // JSON has no infinity: an unmeasured loudness goes as null.
        let loud = st.loudness().map(|v| v.is_finite().then_some(v));
        let spectrum = self.spectrum.as_mut().map(|(sp, frames, bands)| {
            st.scope(frames);
            sp.analyse(frames, bands);
            bands
                .iter()
                .map(|v| (v * 10.0).round() / 10.0)
                .collect::<Vec<f32>>()
        });
        // Each probe shown: its spectrum (the output analyser's bands) and its pitch.
        let probes: Vec<serde_json::Value> = if self.probes.is_empty() {
            Vec::new()
        } else {
            let (an, bands) = self.probe_an.get_or_insert_with(|| {
                use ripple_engine::master::{Spectrum, BANDS};
                (Box::new(Spectrum::new()), vec![0.0; BANDS])
            });
            let frames = &mut self.probe_frames;
            self.probes
                .iter()
                .map(|&i| {
                    ripple_engine::kinds::spectrum::read_probe(i, frames);
                    an.analyse(frames, bands);
                    let pitch = ripple_engine::kinds::tuner::pitch_of(frames);
                    json!({
                        "id": i,
                        "bands": bands.iter().map(|v| (v * 10.0).round() / 10.0).collect::<Vec<f32>>(),
                        "pitch": pitch.map(|p| [p.0, p.1]),
                    })
                })
                .collect()
        };
        // Each CV board slot asked for: its numbers.
        let cv_boards: Vec<serde_json::Value> = self
            .cv_boards
            .iter()
            .map(|&i| {
                let mut words = [0.0f32; ripple_engine::kinds::cv_io::BOARD_WORDS];
                ripple_engine::kinds::cv_io::board_read(i, &mut words);
                json!({ "id": i, "words": words.to_vec() })
            })
            .collect();
        json!({
            "cpu": cpu,
            "cvBoards": cv_boards,
            "probes": probes,
            "spectrum": spectrum,
            "type": "status",
            "position": st.position(),
            "playing": st.playing(),
            "counting": st.counting(),
            "cue": st.cue_playing(),
            // The last seek (or tempo move) the engine has made: a status of an older seq has
            // the position from before it, which the page skips (gaps-found 6).
            "seq": st.ack(),
            "master": [master[0], master[1]],
            "peaks": peaks,
            "reductions": reductions,
            "pads": pads,
            "returns": (0..ripple_engine::RETURNS).map(|r| st.take_return_peak(r)).collect::<Vec<f32>>(),
            "masterReductions": [mr[0], mr[1]],
            "pdc": st.latency(),
            "loudness": loud,
            "session": session,
            "retimed": st.retimed(),
            "edits": std::mem::take(&mut self.edits),
            "crashed": crashed,
            "late": late,
            // Isolated patches whose process crashed (by number): the page shows a card with
            // Restart on each of their devices.
            "pdCrashed": pd_crashed,
            // What ARA plug-ins told so far: their edits (the song changed) and analyses.
            "ara": { "edits": self.ara_updates.edits, "analysed": self.ara_updates.analysed },
            // The External devices' meters and pings, and the interface's channels.
            "external": external::status(),
        })
    }
}
