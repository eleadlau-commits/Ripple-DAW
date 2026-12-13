//! Looplet: one sample of the song played by four playheads at once, each looping its own
//! region (start and length) at its own speed and pitch, forwards or backwards, as tape (speed
//! and pitch move together) or as grains (the playhead moves at its speed while the grains keep
//! their pitch). After Live 13's Looplet as Ableton's announcement describes it (four playheads
//! on one sample); nothing is taken from Ableton beyond that public description.
//!
//! M25 adds what Live 13's release notes name beyond that: ping-pong loops (a head runs back
//! and forth through its loop) and the artifacts of tape stop and reverse playback, from a
//! tape motor per note: it spins up from a stop at each new note, slows to a halt when the
//! note is let go, and slows through zero at each change of direction (a reverse, or a
//! ping-pong head's turn). A tape head's pitch follows the motor (the tape moves slower), and
//! so does its level: a playback head's output is proportional to the tape's speed (Faraday's
//! law: the voltage induced is the rate of change of flux, as any magnetic recording text
//! has it, e.g. M. Camras, *Magnetic Recording Handbook*, 1988, ch. 1), so a stopping tape
//! fades as it falls and a turn dips through silence. Grain heads keep their pitch; only their
//! playheads slow.
//!
//! The grain mode is plain overlap-add: two Hann-windowed grains half a grain apart, which sum
//! to one (J. O. Smith, *Spectral Audio Signal Processing*, "Overlap-Add (OLA) STFT
//! Processing", W3K 2011, the Hann window's constant overlap-add at 50%). The tape mode reads
//! with the same 4-point Hermite interpolation as the Granulator ([`crate::fx2::hermite`]) and
//! softens each loop's splice with a short fade at either end.
//!
//! Every voice holds its four heads' state in fixed arrays, so nothing allocates while it plays;
//! the sample comes and goes as an `Arc` on the control side
//! ([`crate::Command::SetInstrumentSample`]).

use ripple_device_sdk::{Field, Manifest, Saved};
use crate::chain::KindInfo;
use crate::drift::pick_voice;
use crate::fx2::hermite;
use crate::instrument::{Instrument, InstrumentInfo};
use crate::synth::{Adsr, Controls, Env, Rates, Stage};
use crate::{Sample, SAMPLE_RATE};
use std::sync::Arc;

// ---- In the device registry ([`crate::kinds`]) ----

/// Its code (the page's `rl_instrument_kind` and `rl_synth3` kind; songs keep its name).
pub const CODE: u8 = 9;
/// Its parameters' holder's code ([`KindInfo::instrument_params`]): the page's `looplet` kind
/// code.
pub const PARAMS: u16 = 106;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/looplet.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 106,
    key: "looplet",
    name: "Looplet",
    role: crate::chain::Role::Params,
    about: "Plays one sample with four playheads at once. Each loops its own part of the sample at its own speed and pitch, forwards, backwards or back and forth, as tape or as grains. The tape motor spins up, stops and turns round with the pitch dips real tape makes. Layering the heads turns a short sound into a moving texture.",
    tags: &["instrument", "looplet", "loop", "loops", "sample", "playheads", "tape", "grain", "granular", "stutter", "ping-pong", "pingpong", "tape", "stop", "reverse"],
    fields: &[
        Field::int("root", "Root", 0.0, 127.0, 60.0),
        Field::linear("gain", "Volume", -60.0, 12.0, -6.0, "dB")
            .param("Looplet volume"),
        Field::linear("attack", "Attack", 0.0, 20000.0, 5.0, "ms")
            .param("Looplet attack"),
        Field::log("decay", "Decay", 1.0, 20000.0, 300.0, "ms")
            .param("Looplet decay"),
        Field::linear("sustain", "Sustain", 0.0, 1.0, 1.0, "%")
            .param("Looplet sustain"),
        Field::log("release", "Release", 1.0, 20000.0, 300.0, "ms")
            .param("Looplet release"),
        Field::linear("velocity", "Velocity", 0.0, 1.0, 0.5, ""),
        Field::log("grain", "Grain size", 10.0, 500.0, 80.0, "ms")
            .param("Looplet grain size"),
        Field::flag("heads.0.on", "On", true).saved(Saved::Truthy),
        Field::linear("heads.0.start", "Head 1 start", 0.0, 1.0, 0.0, "%")
            .param("Looplet head 1 start"),
        Field::log("heads.0.length", "Head 1 length", 0.001, 1.0, 1.0, "")
            .param("Looplet head 1 length"),
        Field::linear("heads.0.speed", "Head 1 speed", 0.0, 4.0, 1.0, "")
            .param("Looplet head 1 speed"),
        Field::linear("heads.0.pitch", "Head 1 pitch", -24.0, 24.0, 0.0, "st")
            .param("Looplet head 1 pitch"),
        Field::flag("heads.0.reverse", "Reverse", false).saved(Saved::Truthy),
        Field::choice("heads.0.mode", "Mode", &["tape", "grain"], 0),
        Field::linear("heads.0.level", "Head 1 level", 0.0, 1.0, 1.0, "%")
            .param("Looplet head 1 level"),
        Field::linear("heads.0.pan", "Head 1 pan", -1.0, 1.0, 0.0, "")
            .param("Looplet head 1 pan"),
        Field::flag("heads.1.on", "On", false).saved(Saved::Truthy),
        Field::linear("heads.1.start", "Head 2 start", 0.0, 1.0, 0.25, "%")
            .param("Looplet head 2 start"),
        Field::log("heads.1.length", "Head 2 length", 0.001, 1.0, 0.25, "")
            .param("Looplet head 2 length"),
        Field::linear("heads.1.speed", "Head 2 speed", 0.0, 4.0, 1.0, "")
            .param("Looplet head 2 speed"),
        Field::linear("heads.1.pitch", "Head 2 pitch", -24.0, 24.0, 12.0, "st")
            .param("Looplet head 2 pitch"),
        Field::flag("heads.1.reverse", "Reverse", false).saved(Saved::Truthy),
        Field::choice("heads.1.mode", "Mode", &["tape", "grain"], 1),
        Field::linear("heads.1.level", "Head 2 level", 0.0, 1.0, 0.7, "%")
            .param("Looplet head 2 level"),
        Field::linear("heads.1.pan", "Head 2 pan", -1.0, 1.0, -0.5, "")
            .param("Looplet head 2 pan"),
        Field::flag("heads.2.on", "On", false).saved(Saved::Truthy),
        Field::linear("heads.2.start", "Head 3 start", 0.0, 1.0, 0.5, "%")
            .param("Looplet head 3 start"),
        Field::log("heads.2.length", "Head 3 length", 0.001, 1.0, 0.125, "")
            .param("Looplet head 3 length"),
        Field::linear("heads.2.speed", "Head 3 speed", 0.0, 4.0, 0.5, "")
            .param("Looplet head 3 speed"),
        Field::linear("heads.2.pitch", "Head 3 pitch", -24.0, 24.0, 0.0, "st")
            .param("Looplet head 3 pitch"),
        Field::flag("heads.2.reverse", "Reverse", true).saved(Saved::Truthy),
        Field::choice("heads.2.mode", "Mode", &["tape", "grain"], 0),
        Field::linear("heads.2.level", "Head 3 level", 0.0, 1.0, 0.7, "%")
            .param("Looplet head 3 level"),
        Field::linear("heads.2.pan", "Head 3 pan", -1.0, 1.0, 0.5, "")
            .param("Looplet head 3 pan"),
        Field::flag("heads.3.on", "On", false).saved(Saved::Truthy),
        Field::linear("heads.3.start", "Head 4 start", 0.0, 1.0, 0.75, "%")
            .param("Looplet head 4 start"),
        Field::log("heads.3.length", "Head 4 length", 0.001, 1.0, 0.0625, "")
            .param("Looplet head 4 length"),
        Field::linear("heads.3.speed", "Head 4 speed", 0.0, 4.0, 2.0, "")
            .param("Looplet head 4 speed"),
        Field::linear("heads.3.pitch", "Head 4 pitch", -24.0, 24.0, -12.0, "st")
            .param("Looplet head 4 pitch"),
        Field::flag("heads.3.reverse", "Reverse", false).saved(Saved::Truthy),
        Field::choice("heads.3.mode", "Mode", &["tape", "grain"], 1),
        Field::linear("heads.3.level", "Head 4 level", 0.0, 1.0, 0.5, "%")
            .param("Looplet head 4 level"),
        Field::linear("heads.3.pan", "Head 4 pan", -1.0, 1.0, 0.0, "")
            .param("Looplet head 4 pan"),
        Field::linear("spin", "Spin up", 0.0, 5000.0, 0.0, "ms")
            .param("Looplet spin up"),
        Field::linear("stop", "Tape stop", 0.0, 10000.0, 0.0, "ms")
            .param("Looplet tape stop"),
        Field::linear("turn", "Turn", 0.0, 2000.0, 0.0, "ms")
            .param("Looplet turn"),
        Field::flag("heads.0.pingpong", "Pingpong", false).saved(Saved::Truthy),
        Field::flag("heads.1.pingpong", "Pingpong", false).saved(Saved::Truthy),
        Field::flag("heads.2.pingpong", "Pingpong", false).saved(Saved::Truthy),
        Field::flag("heads.3.pingpong", "Pingpong", false).saved(Saved::Truthy),
    ],
    param_order: &["gain", "attack", "decay", "sustain", "release", "grain", "spin", "stop", "turn", "heads.0.start", "heads.0.length", "heads.0.speed", "heads.0.pitch", "heads.0.level", "heads.0.pan", "heads.1.start", "heads.1.length", "heads.1.speed", "heads.1.pitch", "heads.1.level", "heads.1.pan", "heads.2.start", "heads.2.length", "heads.2.speed", "heads.2.pitch", "heads.2.level", "heads.2.pan", "heads.3.start", "heads.3.length", "heads.3.speed", "heads.3.pitch", "heads.3.level", "heads.3.pan"],
    // The order the page writes its settings in.
    saved_order: &["root", "gain", "attack", "decay", "sustain", "release", "velocity", "grain", "spin", "stop", "turn", "heads.0.on", "heads.0.start", "heads.0.length", "heads.0.speed", "heads.0.pitch", "heads.0.reverse", "heads.0.pingpong", "heads.0.mode", "heads.0.level", "heads.0.pan", "heads.1.on", "heads.1.start", "heads.1.length", "heads.1.speed", "heads.1.pitch", "heads.1.reverse", "heads.1.pingpong", "heads.1.mode", "heads.1.level", "heads.1.pan", "heads.2.on", "heads.2.start", "heads.2.length", "heads.2.speed", "heads.2.pitch", "heads.2.reverse", "heads.2.pingpong", "heads.2.mode", "heads.2.level", "heads.2.pan", "heads.3.on", "heads.3.start", "heads.3.length", "heads.3.speed", "heads.3.pitch", "heads.3.reverse", "heads.3.pingpong", "heads.3.mode", "heads.3.level", "heads.3.pan"],
    round_trip: Some(|v| LoopletSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::instrument_params(
    PARAMS,
    "loopletParams",
    CODE,
    LOOPLET_FLOATS,
)
.manifest(&MANIFEST)];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "looplet",
    floats: LOOPLET_FLOATS,
    make: |m| Box::new(Looplet::at_rate(m.voices.min(VOICES), m.sample_rate)),
}];

impl Instrument for Looplet {
    fn set(&mut self, v: &[f32]) {
        Looplet::set(self, &LoopletSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Looplet::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Looplet::note_off(self, pitch);
    }
    fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        Looplet::control(self, kind, number, value);
    }
    fn reset_controls(&mut self) {
        Looplet::reset_controls(self);
    }
    fn release_all(&mut self) {
        Looplet::release_all(self);
    }
    fn active(&self) -> bool {
        Looplet::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Looplet::process(self, left, right)
    }
    fn set_sample(&mut self, sample: Option<Arc<Sample>>) -> Option<Arc<Sample>> {
        Looplet::set_sample(self, sample)
    }
}

// ---- Settings ----

const FS: f32 = SAMPLE_RATE as f32;
/// Playheads.
pub const HEADS: usize = 4;
/// Numbers a head takes: on, start, length, speed, pitch, reverse, mode, level, pan.
pub const HEAD_FLOATS: usize = 9;
/// Numbers before the heads: root, gain, attack, decay, sustain, release, velocity, grain.
pub const GLOBAL_FLOATS: usize = 8;
/// Numbers after the heads (M25, so the older ones keep their places): spin, stop and turn
/// (ms), then each head's ping-pong.
pub const TAPE_FLOATS: usize = 3 + HEADS;
/// How many numbers [`LoopletSettings::from_floats`] reads.
pub const LOOPLET_FLOATS: usize = GLOBAL_FLOATS + HEADS * HEAD_FLOATS + TAPE_FLOATS;
/// The longest spin up and turn, and the longest tape stop, ms.
pub const MAX_SPIN_MS: f32 = 5000.0;
pub const MAX_STOP_MS: f32 = 10_000.0;
pub const MAX_TURN_MS: f32 = 2000.0;
/// Voices made by [`Looplet::default`].
pub const VOICES: usize = 8;
/// Frames rendered at a time (an envelope's worth on the stack).
const CHUNK: usize = 64;
/// The shortest loop, frames (1.3 ms).
pub const MIN_LOOP: f64 = 64.0;
/// The splice fade at either end of a tape loop, frames (5 ms; a quarter of a shorter loop).
const SPLICE: f64 = 240.0;
/// The slowest a tape head plays (four octaves down).
const MIN_TAPE: f32 = 1.0 / 16.0;

/// One playhead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Head {
    pub on: bool,
    /// Where its loop starts, a share of the sample 0..1.
    pub start: f32,
    /// How long its loop is, a share of the sample (0.001..1).
    pub length: f32,
    /// How fast it moves through its loop, times real time (0..4; tape: at least 1/16).
    pub speed: f32,
    /// Semitones on top of the key (-24..24).
    pub pitch: f32,
    pub reverse: bool,
    /// Back and forth through its loop (ping-pong) rather than round it.
    pub pingpong: bool,
    /// Grains (true: the speed moves the playhead, the grains keep their pitch) or tape.
    pub grain: bool,
    /// Its level 0..1 and its place left to right -1..1.
    pub level: f32,
    pub pan: f32,
}

impl Head {
    const OFF: Head = Head {
        on: false,
        start: 0.0,
        length: 1.0,
        speed: 1.0,
        pitch: 0.0,
        reverse: false,
        pingpong: false,
        grain: false,
        level: 1.0,
        pan: 0.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopletSettings {
    /// The key that plays the sample at its own pitch.
    pub root: u8,
    pub gain_db: f32,
    pub attack_ms: f32,
    pub decay_ms: f32,
    pub sustain: f32,
    pub release_ms: f32,
    /// How much velocity sets the level, 0..1.
    pub velocity: f32,
    /// A grain's length in grain mode, ms (10..500).
    pub grain_ms: f32,
    pub heads: [Head; HEADS],
    /// The tape motor (0: off, at once): how long it takes to come up to speed at a new note,
    /// to stop when the note is let go, and to turn round, ms.
    pub spin_ms: f32,
    pub stop_ms: f32,
    pub turn_ms: f32,
}

impl Default for LoopletSettings {
    fn default() -> Self {
        // The first head plays the whole sample as it is; the others wait with loops of their
        // own (switched on one by one, they layer).
        LoopletSettings {
            root: 60,
            gain_db: -6.0,
            attack_ms: 5.0,
            decay_ms: 300.0,
            sustain: 1.0,
            release_ms: 300.0,
            velocity: 0.5,
            grain_ms: 80.0,
            spin_ms: 0.0,
            stop_ms: 0.0,
            turn_ms: 0.0,
            heads: [
                Head {
                    on: true,
                    ..Head::OFF
                },
                Head {
                    start: 0.25,
                    length: 0.25,
                    pitch: 12.0,
                    grain: true,
                    level: 0.7,
                    pan: -0.5,
                    ..Head::OFF
                },
                Head {
                    start: 0.5,
                    length: 0.125,
                    speed: 0.5,
                    reverse: true,
                    level: 0.7,
                    pan: 0.5,
                    ..Head::OFF
                },
                Head {
                    start: 0.75,
                    length: 0.0625,
                    speed: 2.0,
                    pitch: -12.0,
                    grain: true,
                    level: 0.5,
                    ..Head::OFF
                },
            ],
        }
    }
}

impl LoopletSettings {
    /// root, gain (dB), attack, decay (ms), sustain, release (ms), velocity, grain (ms), then
    /// per head: on, start, length, speed, pitch (st), reverse, mode (0 tape, 1 grain), level,
    /// pan.
    pub fn to_floats(&self) -> [f32; LOOPLET_FLOATS] {
        let mut v = [0.0; LOOPLET_FLOATS];
        v[..GLOBAL_FLOATS].copy_from_slice(&[
            self.root as f32,
            self.gain_db,
            self.attack_ms,
            self.decay_ms,
            self.sustain,
            self.release_ms,
            self.velocity,
            self.grain_ms,
        ]);
        for (k, h) in self.heads.iter().enumerate() {
            let at = GLOBAL_FLOATS + k * HEAD_FLOATS;
            v[at..at + HEAD_FLOATS].copy_from_slice(&[
                h.on as u8 as f32,
                h.start,
                h.length,
                h.speed,
                h.pitch,
                h.reverse as u8 as f32,
                h.grain as u8 as f32,
                h.level,
                h.pan,
            ]);
        }
        let t = GLOBAL_FLOATS + HEADS * HEAD_FLOATS;
        v[t..t + 3].copy_from_slice(&[self.spin_ms, self.stop_ms, self.turn_ms]);
        for (k, h) in self.heads.iter().enumerate() {
            v[t + 3 + k] = h.pingpong as u8 as f32;
        }
        v
    }

    /// Reads the numbers [`Self::to_floats`] writes, each held to its range (a missing or
    /// broken one reads 0, then is held).
    pub fn from_floats(v: &[f32]) -> LoopletSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        let mut heads = [Head::OFF; HEADS];
        for (k, h) in heads.iter_mut().enumerate() {
            let b = GLOBAL_FLOATS + k * HEAD_FLOATS;
            *h = Head {
                on: at(b) >= 0.5,
                start: u(b + 1),
                length: at(b + 2).clamp(0.001, 1.0),
                speed: at(b + 3).clamp(0.0, 4.0),
                pitch: at(b + 4).clamp(-24.0, 24.0),
                reverse: at(b + 5) >= 0.5,
                grain: at(b + 6) >= 0.5,
                level: u(b + 7),
                pan: at(b + 8).clamp(-1.0, 1.0),
                pingpong: at(GLOBAL_FLOATS + HEADS * HEAD_FLOATS + 3 + k) >= 0.5,
            };
        }
        let t = GLOBAL_FLOATS + HEADS * HEAD_FLOATS;
        LoopletSettings {
            root: at(0).round().clamp(0.0, 127.0) as u8,
            gain_db: at(1).clamp(-60.0, 12.0),
            attack_ms: at(2).clamp(0.0, 20_000.0),
            decay_ms: at(3).clamp(1.0, 20_000.0),
            sustain: u(4),
            release_ms: at(5).clamp(1.0, 20_000.0),
            velocity: u(6),
            grain_ms: at(7).clamp(10.0, 500.0),
            heads,
            spin_ms: at(t).clamp(0.0, MAX_SPIN_MS),
            stop_ms: at(t + 1).clamp(0.0, MAX_STOP_MS),
            turn_ms: at(t + 2).clamp(0.0, MAX_TURN_MS),
        }
    }
}

// ---- The arithmetic (pure) ----

/// A head's loop in a sample `len` frames long: its first frame and how many frames it holds
/// (at least [`MIN_LOOP`], at most the sample). A loop past the end goes on from the start.
pub fn loop_frames(start: f32, length: f32, len: usize) -> (f64, f64) {
    let lenf = len as f64;
    let n = (length.clamp(0.0, 1.0) as f64 * lenf).clamp(MIN_LOOP.min(lenf), lenf);
    let lo = (start.clamp(0.0, 1.0) as f64 * lenf).min(lenf - 1.0).max(0.0);
    (lo, n)
}

/// `p` brought into 0..n.
#[inline]
pub fn wrap(p: f64, n: f64) -> f64 {
    if (0.0..n).contains(&p) {
        p
    } else {
        p.rem_euclid(n)
    }
}

/// A tape loop's level at `p` of `n` frames: rising over the first splice and falling over the
/// last, so the jump from its end to its start is soft.
#[inline]
pub fn splice_gain(p: f64, n: f64) -> f32 {
    let f = SPLICE.min(0.25 * n).max(1.0);
    (p / f).min((n - p) / f).clamp(0.0, 1.0) as f32
}

/// One frame of a ramp from `x` toward `target` that covers `full` (the ramp's whole span) in
/// `ms`; 0 ms (or less) is there at once.
#[inline]
pub fn ramp_toward(x: f32, target: f32, full: f32, ms: f32) -> f32 {
    ramp_toward_at(x, target, full, ms, FS)
}

/// [`ramp_toward`] at the sample rate `fs`.
#[inline]
pub fn ramp_toward_at(x: f32, target: f32, full: f32, ms: f32, fs: f32) -> f32 {
    if ms <= 0.0 {
        return target;
    }
    let step = full / (ms * 0.001 * fs);
    if x < target {
        (x + step).min(target)
    } else {
        (x - step).max(target)
    }
}

/// A ping-pong head at `pos` in a loop of `n` frames, `forward` while it runs up the loop:
/// past an end it turns round there, coming back by as far as it went past.
#[inline]
pub fn bounce(pos: f64, n: f64, forward: bool) -> (f64, bool) {
    if pos >= n && forward {
        ((2.0 * n - pos).max(0.0), false)
    } else if pos < 0.0 && !forward {
        ((-pos).min(n), true)
    } else {
        (pos, forward)
    }
}

/// How far (frames) a tape head moving `rate` frames a frame at direction `dir` (-1..1) runs
/// on while a turn of `turn_ms` (from -1 to 1) slows it to a stop: a ping-pong head starts
/// its turn that far from the end, so it turns inside its loop.
#[inline]
pub fn brake_frames(rate: f64, dir: f32, turn_ms: f32) -> f64 {
    brake_frames_at(rate, dir, turn_ms, FS)
}

/// [`brake_frames`] at the sample rate `fs`.
#[inline]
pub fn brake_frames_at(rate: f64, dir: f32, turn_ms: f32, fs: f32) -> f64 {
    let step = 2.0 / (turn_ms.max(1e-3) as f64 * 0.001 * fs as f64);
    rate * (dir * dir) as f64 / (2.0 * step)
}

/// The Hann window at `phase` 0..1 (two half a grain apart sum to one).
#[inline]
pub fn hann(phase: f32) -> f32 {
    let s = (std::f32::consts::PI * phase).sin();
    s * s
}

/// A head's levels on the left and the right for its pan -1..1 (the centre at full level on
/// both, as the Granulator's).
#[inline]
pub fn pan_gains(pan: f32) -> (f32, f32) {
    ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0))
}

/// Both channels at frame `pos` (fractional; read around the whole sample, so a loop that runs
/// past the end carries on from the start). Away from the ends it indexes directly; only the
/// last few frames wrap.
#[inline]
fn read(l: &[f32], r: &[f32], pos: f64) -> (f32, f32) {
    let len = l.len().min(r.len());
    let i = pos.floor();
    let t = (pos - i) as f32;
    let i = i as isize;
    if i >= 1 && ((i + 2) as usize) < len {
        let k = (i - 1) as usize;
        let (a, b) = (&l[k..k + 4], &r[k..k + 4]);
        return (hermite(a[0], a[1], a[2], a[3], t), hermite(b[0], b[1], b[2], b[3], t));
    }
    let at = |x: &[f32], k: isize| x[k.rem_euclid(len as isize) as usize];
    (
        hermite(at(l, i - 1), at(l, i), at(l, i + 1), at(l, i + 2), t),
        hermite(at(r, i - 1), at(r, i), at(r, i + 1), at(r, i + 2), t),
    )
}

// ---- The instrument ----

/// A grain of a head in grain mode: where it reads (frames from the loop's start), and how far
/// through its window it is.
#[derive(Debug, Clone, Copy)]
struct Grain {
    on: bool,
    pos: f64,
    phase: f32,
}

impl Grain {
    const IDLE: Grain = Grain {
        on: false,
        pos: 0.0,
        phase: 0.0,
    };
}

/// One head's place in one voice.
#[derive(Debug, Clone, Copy)]
struct Play {
    /// Frames into its loop (tape: where it reads; grain: where the next grain starts).
    pos: f64,
    /// Its direction now, -1..1 (it passes through zero as it turns), whether it has started,
    /// and whether a ping-pong head is running up its loop.
    dir: f32,
    started: bool,
    forward: bool,
    /// Frames to the next grain.
    next: f32,
    grains: [Grain; 2],
}

impl Play {
    const START: Play = Play {
        pos: 0.0,
        dir: 0.0,
        started: false,
        forward: true,
        next: 0.0,
        grains: [Grain::IDLE; 2],
    };
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    gate: bool,
    pedal: bool,
    age: u64,
    level: f32,
    amp: Env,
    heads: [Play; HEADS],
    /// The tape motor's speed 0..1, and whether it is stopping (let go with a tape stop: the
    /// envelope's release waits for it).
    motor: f32,
    stopping: bool,
}

impl Voice {
    const IDLE: Voice = Voice {
        note: 0,
        gate: false,
        pedal: false,
        age: 0,
        level: 0.0,
        amp: Env::IDLE,
        heads: [Play::START; HEADS],
        motor: 0.0,
        stopping: false,
    };

    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }

    /// Lets the note go: at once, or (`tape_stop`) once the tape has stopped.
    fn release(&mut self, tape_stop: bool) {
        self.gate = false;
        self.pedal = false;
        if tape_stop {
            self.stopping = true;
        } else {
            self.amp.stage = Stage::Release;
        }
    }
}

#[derive(Debug, Clone)]
pub struct Looplet {
    s: LoopletSettings,
    amp: Rates,
    gain: f32,
    sample: Option<Arc<Sample>>,
    voices: Box<[Voice]>,
    clock: u64,
    controls: Controls,
    fs: f32,
}

impl Default for Looplet {
    fn default() -> Self {
        Self::new(VOICES)
    }
}

impl Looplet {
    /// A Looplet with `voices` voices (made here).
    pub fn new(voices: usize) -> Self {
        Self::at_rate(voices, FS)
    }

    /// A Looplet with `voices` voices at the sample rate `fs`.
    pub fn at_rate(voices: usize, fs: f32) -> Self {
        let mut l = Looplet {
            s: LoopletSettings::default(),
            amp: Rates::default(),
            gain: 0.0,
            sample: None,
            voices: vec![Voice::IDLE; voices.max(1)].into_boxed_slice(),
            clock: 0,
            controls: Controls::default(),
            fs,
        };
        l.set(&LoopletSettings::default());
        l
    }

    pub fn set(&mut self, s: &LoopletSettings) {
        self.s = *s;
        self.amp = Rates::at(
            &Adsr {
                attack_ms: s.attack_ms,
                decay_ms: s.decay_ms,
                sustain: s.sustain,
                release_ms: s.release_ms,
            },
            self.fs,
        );
        self.gain = crate::fx::db_to_gain(s.gain_db);
    }

    pub fn settings(&self) -> &LoopletSettings {
        &self.s
    }

    /// Sets the sample the heads play; gives back the one it replaces (to be freed off the
    /// audio thread). The heads go back to their loops' starts; the notes keep going.
    pub fn set_sample(&mut self, sample: Option<Arc<Sample>>) -> Option<Arc<Sample>> {
        for v in self.voices.iter_mut() {
            v.heads = [Play::START; HEADS];
        }
        std::mem::replace(&mut self.sample, sample)
    }

    pub fn sample(&self) -> Option<&Arc<Sample>> {
        self.sample.as_ref()
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        let vs = &self.voices;
        let i = pick_voice(
            vs.len(),
            |i| vs[i].active(),
            |i| vs[i].note == note,
            |i| vs[i].gate,
            |i| vs[i].amp.level,
            |i| vs[i].age,
        );
        self.clock += 1;
        let vel = velocity.clamp(0.0, 1.0);
        let v = &mut self.voices[i];
        // A new note starts every head at its loop's start (its end when reversed: set on
        // the first frame); the same note again picks up where it is.
        if !(v.active() && v.note == note) {
            v.heads = [Play::START; HEADS];
            v.amp = Env::IDLE;
            v.motor = if self.s.spin_ms > 0.0 { 0.0 } else { 1.0 };
        }
        v.stopping = false;
        v.note = note;
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.level = 1.0 - self.s.velocity * (1.0 - vel * vel);
        v.amp.stage = Stage::Attack;
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.controls.sustain;
        let stop = self.s.stop_ms > 0.0;
        for v in self.voices.iter_mut().filter(|v| v.gate && v.note == note) {
            if held {
                v.pedal = true;
            } else {
                v.release(stop);
            }
        }
    }

    /// Pitch bend and the sustain pedal.
    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        if self.controls.set(kind, number, value) {
            let stop = self.s.stop_ms > 0.0;
            for v in self.voices.iter_mut().filter(|v| v.gate && v.pedal) {
                v.release(stop);
            }
        }
    }

    pub fn reset_controls(&mut self) {
        self.control(crate::EventKind::Bend, 0, 0.0);
        self.control(crate::EventKind::Cc, 64, 0.0);
    }

    pub fn release_all(&mut self) {
        let stop = self.s.stop_ms > 0.0;
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            v.release(stop);
        }
    }

    /// Adds the voices into `left` and `right`; whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if !self.active() {
            return false;
        }
        let n = left.len().min(right.len());
        let amp = self.amp;
        let fs = self.fs;
        let Some(sample) = self.sample.as_deref() else {
            // No sample: the envelopes still run, so notes end as they should.
            for v in self.voices.iter_mut().filter(|v| v.active()) {
                if v.stopping {
                    v.stopping = false;
                    v.amp.stage = Stage::Release;
                }
                for _ in 0..n {
                    v.amp.next(&amp);
                }
            }
            return false;
        };
        let len = sample.left.len().min(sample.right.len());
        if len < 4 {
            return false;
        }
        let (sl, sr) = (&sample.left[..len], &sample.right[..len]);
        let s = self.s;
        let bend = crate::dsp::bend_semitones(self.controls.bend, 0.0, 0.0);
        let grain_frames = (s.grain_ms * 0.001 * fs).max(16.0);
        let grain_inc = 1.0 / grain_frames;
        let lenf = len as f64;
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            let key = v.note as f32 - s.root as f32 + bend;
            let mut done = 0;
            while done < n {
                let m = (n - done).min(CHUNK);
                let mut env = [0.0f32; CHUNK];
                let mut motor = [0.0f32; CHUNK];
                // Whether the motor runs at speed the whole chunk (the usual case).
                let mut flat = true;
                for (e, mo) in env.iter_mut().zip(motor.iter_mut()).take(m) {
                    // The motor: up to speed while the note is held, down to a halt once a
                    // tape stop lets it go; then the envelope's release.
                    if v.stopping {
                        v.motor = ramp_toward_at(v.motor, 0.0, 1.0, s.stop_ms, fs);
                        if v.motor <= 0.0 {
                            v.stopping = false;
                            v.amp.stage = Stage::Release;
                        }
                    } else if v.motor < 1.0 {
                        v.motor = ramp_toward_at(v.motor, 1.0, 1.0, s.spin_ms, fs);
                    }
                    *mo = v.motor;
                    flat &= v.motor == 1.0;
                    *e = v.amp.next(&amp) * v.level * self.gain;
                }
                let (ol, or) = (&mut left[done..done + m], &mut right[done..done + m]);
                for (h, p) in s.heads.iter().zip(v.heads.iter_mut()) {
                    if !h.on || h.level <= 0.0 {
                        continue;
                    }
                    let (lo, span) = loop_frames(h.start, h.length, len);
                    let ratio = ((key + h.pitch) / 12.0).exp2() as f64;
                    let (gl, gr) = pan_gains(h.pan);
                    let (gl, gr) = (gl * h.level, gr * h.level);
                    // A turn takes at most half a pass through the loop, so a short loop
                    // still turns inside itself.
                    let pass_ms = (span / (h.speed.max(MIN_TAPE) as f64 * ratio) / fs as f64
                        * 1000.0) as f32;
                    let turn_ms = s.turn_ms.min(0.5 * pass_ms);
                    let reflect = turn_ms <= 0.0;
                    let target = |p: &Play| {
                        let forward = if h.pingpong { p.forward } else { !h.reverse };
                        if forward {
                            1.0
                        } else {
                            -1.0
                        }
                    };
                    if !p.started {
                        p.started = true;
                        p.forward = !h.reverse;
                        p.dir = target(p);
                    }
                    if h.grain {
                        // The playhead moves at the speed; each grain reads at the key's pitch,
                        // the way the head is going.
                        let steady = flat && !h.pingpong && p.dir == target(p);
                        for i in 0..m {
                            let (step, read_step) = if steady {
                                (h.speed as f64 * p.dir as f64, ratio * p.dir as f64)
                            } else {
                                let aim = target(p);
                                if p.dir != aim {
                                    p.dir = ramp_toward_at(p.dir, aim, 2.0, turn_ms, fs);
                                }
                                (h.speed as f64 * (p.dir * motor[i]) as f64, ratio * aim as f64)
                            };
                            if p.next <= 0.0 {
                                let g = if p.grains[0].on { 1 } else { 0 };
                                let g = if p.grains[g].on { 1 - g } else { g };
                                p.grains[g] = Grain {
                                    on: true,
                                    pos: p.pos,
                                    phase: 0.0,
                                };
                                p.next += 0.5 * grain_frames;
                            }
                            p.next -= 1.0;
                            let (mut a, mut b) = (0.0f32, 0.0f32);
                            for g in p.grains.iter_mut().filter(|g| g.on) {
                                let w = hann(g.phase);
                                let at = wrap(lo + g.pos, lenf);
                                let (x, y) = read(sl, sr, at);
                                a += w * x;
                                b += w * y;
                                g.pos += read_step;
                                g.phase += grain_inc;
                                if g.phase >= 1.0 {
                                    g.on = false;
                                }
                            }
                            if h.pingpong {
                                (p.pos, p.forward) = bounce(p.pos + step, span, p.forward);
                                p.pos = p.pos.clamp(0.0, span);
                            } else {
                                p.pos = wrap(p.pos + step, span);
                            }
                            ol[i] += a * gl * env[i];
                            or[i] += b * gr * env[i];
                        }
                    } else if flat && !h.pingpong && p.dir == target(p) {
                        // Tape at speed, going one way: speed and pitch together, the splice
                        // softened (what it was before the motor; the same sound, cheaper).
                        let rate = (h.speed.max(MIN_TAPE) as f64) * ratio * p.dir as f64;
                        for i in 0..m {
                            let at = wrap(lo + p.pos, lenf);
                            let g = splice_gain(p.pos, span);
                            let (x, y) = read(sl, sr, at);
                            ol[i] += x * g * gl * env[i];
                            or[i] += y * g * gr * env[i];
                            p.pos = wrap(p.pos + rate, span);
                        }
                    } else {
                        // Tape: speed and pitch together, the splice softened; the motor and
                        // a turn slow it, and its level follows its speed.
                        let rate = (h.speed.max(MIN_TAPE) as f64) * ratio;
                        for i in 0..m {
                            let aim = target(p);
                            if p.dir != aim {
                                p.dir = ramp_toward_at(p.dir, aim, 2.0, turn_ms, fs);
                            }
                            let moving = p.dir * motor[i];
                            let at = wrap(lo + p.pos, lenf);
                            let g = if h.pingpong {
                                moving.abs()
                            } else {
                                splice_gain(p.pos, span) * moving.abs()
                            };
                            let (x, y) = read(sl, sr, at);
                            ol[i] += x * g * gl * env[i];
                            or[i] += y * g * gr * env[i];
                            let next = p.pos + rate * moving as f64;
                            if h.pingpong && reflect {
                                (p.pos, p.forward) = bounce(next, span, p.forward);
                            } else if h.pingpong {
                                // Turn early enough to stop at the end.
                                p.pos = next;
                                let brake = brake_frames_at(rate, p.dir, turn_ms, fs);
                                if p.forward && p.pos + brake >= span {
                                    p.forward = false;
                                } else if !p.forward && p.pos - brake <= 0.0 {
                                    p.forward = true;
                                }
                            } else {
                                p.pos = wrap(next, span);
                            }
                        }
                    }
                }
                done += m;
                if !v.active() {
                    v.heads = [Play::START; HEADS];
                    break;
                }
            }
        }
        true
    }
}

impl Looplet {
    /// Stops every voice at once.
    pub fn choke(&mut self) {
        for v in self.voices.iter_mut() {
            *v = Voice::IDLE;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, secs: f32) -> Arc<Sample> {
        let n = (secs * FS) as usize;
        let x: Vec<f32> = (0..n)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / FS).sin() * 0.5)
            .collect();
        Arc::new(Sample::new(x.clone(), x))
    }

    /// A sample whose value is where it is (0..1 along it): what a head reads shows where.
    fn ramp(frames: usize) -> Arc<Sample> {
        let x: Vec<f32> = (0..frames).map(|i| i as f32 / frames as f32).collect();
        Arc::new(Sample::new(x.clone(), x))
    }

    fn only(head: Head) -> LoopletSettings {
        let mut s = LoopletSettings {
            attack_ms: 0.0,
            velocity: 0.0,
            gain_db: 0.0,
            ..LoopletSettings::default()
        };
        s.heads = [Head::OFF; HEADS];
        s.heads[0] = Head { on: true, ..head };
        s
    }

    fn play(l: &mut Looplet, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut a = vec![0.0; frames];
        let mut b = vec![0.0; frames];
        for (x, y) in a.chunks_mut(100).zip(b.chunks_mut(100)) {
            l.process(x, y);
        }
        (a, b)
    }

    /// The frequency with the most energy between lo and hi Hz (1 Hz steps).
    fn strongest(x: &[f32], lo: f32, hi: f32) -> f32 {
        let mut best = (0.0f64, lo);
        let mut f = lo;
        while f <= hi {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &v) in x.iter().enumerate() {
                let p = std::f64::consts::TAU * f as f64 * i as f64 / FS as f64;
                re += v as f64 * p.cos();
                im += v as f64 * p.sin();
            }
            let e = re * re + im * im;
            if e > best.0 {
                best = (e, f);
            }
            f += 1.0;
        }
        best.1
    }

    #[test]
    fn reading_wraps_around_the_ends_and_indexes_directly_between() {
        let l: Vec<f32> = (0..10).map(|i| (i * i) as f32).collect();
        let r: Vec<f32> = l.iter().map(|x| -x).collect();
        let naive = |pos: f64| {
            let i = pos.floor() as isize;
            let at = |k: isize| l[k.rem_euclid(10) as usize];
            hermite(at(i - 1), at(i), at(i + 1), at(i + 2), (pos - pos.floor()) as f32)
        };
        for k in 0..100 {
            let pos = k as f64 * 0.1;
            let (a, b) = read(&l, &r, pos);
            assert_eq!(a, naive(pos), "{pos}");
            assert_eq!(b, -a, "{pos}");
        }
    }

    #[test]
    fn settings_round_trip() {
        let s = LoopletSettings::default();
        assert_eq!(LoopletSettings::from_floats(&s.to_floats()), s);
        let wild = LoopletSettings::from_floats(&[f32::NAN; LOOPLET_FLOATS]);
        assert_eq!(wild.heads[0].length, 0.001);
        assert!(!wild.heads[0].on);
        let big = LoopletSettings::from_floats(&[1e9; LOOPLET_FLOATS]);
        assert_eq!(big.heads[3].speed, 4.0);
        assert_eq!(big.grain_ms, 500.0);
        assert_eq!(LOOPLET_FLOATS, 51);
        let mut t = LoopletSettings {
            spin_ms: 300.0,
            stop_ms: 1200.0,
            turn_ms: 80.0,
            ..LoopletSettings::default()
        };
        t.heads[2].pingpong = true;
        let f = t.to_floats();
        assert_eq!(LoopletSettings::from_floats(&f), t);
        // The older numbers keep their places; the new ones follow the heads.
        assert_eq!(f[44..48], [300.0, 1200.0, 80.0, 0.0]);
        assert_eq!(f[49], 1.0);
        // An older song's numbers (44 of them) read as no motor and no ping-pong.
        let old = LoopletSettings::from_floats(&f[..44]);
        assert_eq!((old.spin_ms, old.stop_ms, old.heads[2].pingpong), (0.0, 0.0, false));
    }

    #[test]
    fn the_loop_arithmetic() {
        assert_eq!(loop_frames(0.5, 0.25, 1000), (500.0, 250.0));
        // Never shorter than MIN_LOOP, never longer than the sample.
        assert_eq!(loop_frames(0.0, 0.0, 10_000).1, MIN_LOOP);
        let (lo, n) = loop_frames(0.9, 1.0, 1000);
        assert!((lo - 900.0).abs() < 1e-3 && n == 1000.0);
        assert_eq!(wrap(-1.0, 10.0), 9.0);
        assert_eq!(wrap(12.5, 10.0), 2.5);
        assert_eq!(splice_gain(0.0, 48_000.0), 0.0);
        assert_eq!(splice_gain(24_000.0, 48_000.0), 1.0);
        assert!((splice_gain(120.0, 48_000.0) - 0.5).abs() < 1e-6);
        // Two Hann windows half a grain apart add up to one.
        for k in 0..20 {
            let p = k as f32 / 40.0;
            assert!((hann(p) + hann(p + 0.5) - 1.0).abs() < 1e-5);
        }
        assert_eq!(pan_gains(0.0), (1.0, 1.0));
        assert_eq!(pan_gains(1.0), (0.0, 1.0));
    }

    #[test]
    fn tape_speed_moves_the_pitch_and_grains_keep_it() {
        let mut l = Looplet::new(4);
        l.set_sample(Some(sine(440.0, 1.0)));
        let heard = |l: &mut Looplet, head: Head, note: u8| {
            l.set(&only(head));
            l.note_on(note, 1.0);
            let (a, _) = play(l, 9600);
            l.note_off(note);
            l.choke();
            strongest(&a[2400..], 100.0, 1000.0)
        };
        let tape = Head::OFF;
        assert!((heard(&mut l, tape, 60) - 440.0).abs() < 3.0);
        assert!((heard(&mut l, Head { speed: 2.0, ..tape }, 60) - 880.0).abs() < 4.0);
        // The key moves it as it would a sampler's.
        assert!((heard(&mut l, tape, 72) - 880.0).abs() < 4.0);
        let grain = Head {
            grain: true,
            ..Head::OFF
        };
        // Grains: twice as fast through the sample, at its own pitch; the key moves the pitch.
        let f = heard(&mut l, Head { speed: 2.0, ..grain }, 60);
        // (Grains from places a hop apart beat a little: the strongest is near, not on, it.)
        assert!((f - 440.0).abs() < 15.0, "{f}");
        let f = heard(&mut l, Head { speed: 0.5, ..grain }, 72);
        assert!((f - 880.0).abs() < 15.0, "{f}");
        let f = heard(&mut l, Head { pitch: -12.0, ..grain }, 60);
        assert!((f - 220.0).abs() < 15.0, "{f}");
    }

    #[test]
    fn a_head_stays_in_its_loop_and_reverse_runs_back() {
        let frames = 48_000;
        let mut l = Looplet::new(2);
        l.set_sample(Some(ramp(frames)));
        for (grain, reverse) in [(false, false), (false, true), (true, false), (true, true)] {
            l.set(&only(Head {
                start: 0.5,
                length: 0.25,
                reverse,
                grain,
                ..Head::OFF
            }));
            l.note_on(60, 1.0);
            let (a, _) = play(&mut l, 40_000);
            l.choke();
            // Every frame read is in the loop (0.5..0.75 of the ramp), weighted by its fade.
            let w: Vec<f32> = a[2000..].to_vec();
            let top = w.iter().cloned().fold(0.0f32, f32::max);
            // (A grain may read on past the loop's end by its own length: 80 ms, 0.08.)
            let reach = if grain { 0.081 } else { 0.001 };
            assert!(top <= 0.75 + reach && top > 0.6, "{grain} {reverse}: {top}");
            // Tape reads every frame of its loop: up to its end, never past it; outside the
            // splices (most frames) it reads the loop's values at full level.
            if !grain {
                assert!(top > 0.74, "{reverse}: {top}");
                let inside = w.iter().filter(|x| (0.499..0.751).contains(*x)).count();
                assert!(inside as f32 > 0.95 * w.len() as f32, "{reverse}: {inside}");
                // Forwards it rises between splices, backwards it falls.
                let rising = w.windows(2).filter(|p| p[1] > p[0] + 1e-6).count();
                let falling = w.windows(2).filter(|p| p[1] < p[0] - 1e-6).count();
                assert!(if reverse { falling > rising * 3 } else { rising > falling * 3 });
            }
        }
    }

    #[test]
    fn the_motor_and_bounce_arithmetic() {
        assert_eq!(ramp_toward(0.3, 1.0, 1.0, 0.0), 1.0);
        // 1000 ms from 0 to 1: a 48,000th of the way a frame.
        assert!((ramp_toward(0.0, 1.0, 1.0, 1000.0) - 1.0 / 48_000.0).abs() < 1e-9);
        assert_eq!(ramp_toward(0.5, 0.0, 1.0, 1e-9), 0.0);
        // A turn from -1 to 1 covers 2.
        let mut d = -1.0;
        for _ in 0..4800 {
            d = ramp_toward(d, 1.0, 2.0, 100.0);
        }
        assert!((d - 1.0).abs() < 1e-3);
        assert_eq!(bounce(5.0, 10.0, true), (5.0, true));
        assert_eq!(bounce(12.0, 10.0, true), (8.0, false));
        assert_eq!(bounce(-2.0, 10.0, false), (2.0, true));
        // Going the way it is already turned does nothing.
        assert_eq!(bounce(-1.0, 10.0, true), (-1.0, true));
        // At full speed (one frame a frame), a 100 ms turn (4,800 frames from -1 to 1, so
        // 2,400 to stop) runs on half of that: 1,200 frames.
        assert!((brake_frames(1.0, 1.0, 100.0) - 1200.0).abs() < 1e-6);
        assert_eq!(brake_frames(1.0, 0.0, 100.0), 0.0);
    }

    #[test]
    fn ping_pong_runs_back_and_forth_inside_its_loop() {
        let frames = 48_000;
        let mut l = Looplet::new(2);
        l.set_sample(Some(ramp(frames)));
        for (turn, reverse) in [(0.0, false), (0.0, true), (40.0, false)] {
            let mut s = only(Head {
                start: 0.5,
                length: 0.25,
                pingpong: true,
                reverse,
                ..Head::OFF
            });
            s.turn_ms = turn;
            l.set(&s);
            l.note_on(60, 1.0);
            let (a, _) = play(&mut l, 40_000);
            l.choke();
            let w = &a[100..];
            let rising = w.windows(2).filter(|p| p[1] > p[0] + 1e-6).count();
            let falling = w.windows(2).filter(|p| p[1] < p[0] - 1e-6).count();
            // About as long each way (a 12,000-frame loop, 40,000 frames: three passes).
            assert!(rising > 9000 && falling > 9000, "{turn}: {rising} {falling}");
            // It never jumps: no splice, every step small.
            let jump = w.windows(2).map(|p| (p[1] - p[0]).abs()).fold(0.0f32, f32::max);
            assert!(jump < 1e-3, "{turn} {reverse}: {jump}");
            let top = w.iter().cloned().fold(0.0f32, f32::max);
            assert!(top <= 0.751 && top > 0.7, "{turn}: {top}");
            // Turning at once, it reads the loop at full level all the way; turning slowly,
            // its level dips through each turn (the tape stops there).
            let low = w.iter().cloned().fold(1.0f32, f32::min);
            if turn == 0.0 {
                assert!(low >= 0.499, "{low}");
            } else {
                assert!(low < 0.05, "{low}");
            }
        }
    }

    #[test]
    fn tape_stop_slows_drops_and_ends_and_spin_up_starts_from_still() {
        let mut l = Looplet::new(2);
        l.set_sample(Some(sine(440.0, 2.0)));
        let mut s = only(Head::OFF);
        s.stop_ms = 500.0;
        s.release_ms = 5.0;
        l.set(&s);
        l.note_on(60, 1.0);
        play(&mut l, 4800);
        l.note_off(60);
        // Still sounding a quarter second on (the envelope waits for the tape), lower and
        // quieter.
        let (a, _) = play(&mut l, 12_000);
        assert!(l.active());
        let early = strongest(&a[..4800], 100.0, 600.0);
        assert!(early < 430.0 && early > 250.0, "{early}");
        let late = a[9600..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let first = a[..2400].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(late < 0.7 * first, "{late} {first}");
        // Stopped by half a second, then released.
        play(&mut l, 14_400);
        assert!(!l.active());
        // Spin up: silent at the start, up to pitch after.
        s.stop_ms = 0.0;
        s.spin_ms = 200.0;
        l.set(&s);
        l.note_on(60, 1.0);
        let (a, _) = play(&mut l, 19_200);
        let start = a[..240].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(start < 0.05, "{start}");
        assert!((strongest(&a[12_000..], 100.0, 1000.0) - 440.0).abs() < 4.0);
    }

    #[test]
    fn a_turn_dips_through_silence_when_reversed() {
        let mut l = Looplet::new(2);
        l.set_sample(Some(sine(440.0, 2.0)));
        let mut s = only(Head::OFF);
        s.turn_ms = 200.0;
        l.set(&s);
        l.note_on(60, 1.0);
        play(&mut l, 4800);
        s.heads[0].reverse = true;
        l.set(&s);
        let (a, _) = play(&mut l, 9600);
        // Halfway through the turn (100 ms) it is all but still and silent.
        let mid = a[4600..5000].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let after = a[9000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(mid < 0.1 * after, "{mid} {after}");
    }

    #[test]
    fn four_heads_layer_and_each_has_its_place() {
        let mut l = Looplet::new(2);
        l.set_sample(Some(sine(440.0, 1.0)));
        let mut s = only(Head::OFF);
        let one = {
            l.set(&s);
            l.note_on(60, 1.0);
            let (a, _) = play(&mut l, 9600);
            l.choke();
            a[4800..].iter().map(|x| x * x).sum::<f32>()
        };
        for h in s.heads.iter_mut() {
            *h = Head { on: true, ..Head::OFF };
        }
        l.set(&s);
        l.note_on(60, 1.0);
        let (a, _) = play(&mut l, 9600);
        l.choke();
        let four = a[4800..].iter().map(|x| x * x).sum::<f32>();
        // Four in step: four times the level, sixteen times the energy.
        assert!((four / one - 16.0).abs() < 0.5, "{}", four / one);
        // A head panned hard left is silent on the right.
        let mut s = only(Head {
            pan: -1.0,
            ..Head::OFF
        });
        s.heads[0].on = true;
        l.set(&s);
        l.note_on(60, 1.0);
        let (a, b) = play(&mut l, 4800);
        assert!(a.iter().any(|x| x.abs() > 0.1) && b.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn without_a_sample_notes_still_end() {
        let mut l = Looplet::new(2);
        l.set(&LoopletSettings {
            release_ms: 10.0,
            ..LoopletSettings::default()
        });
        l.note_on(60, 1.0);
        assert!(l.active());
        let (a, _) = play(&mut l, 4800);
        assert!(a.iter().all(|x| *x == 0.0));
        l.note_off(60);
        play(&mut l, 9600);
        assert!(!l.active());
        // A sample comes and goes; the old one is handed back.
        assert!(l.set_sample(Some(sine(100.0, 0.1))).is_none());
        assert!(l.set_sample(None).is_some());
    }

    #[test]
    fn velocity_and_the_envelope_set_the_level() {
        let mut l = Looplet::new(2);
        l.set_sample(Some(sine(440.0, 1.0)));
        let mut s = only(Head::OFF);
        s.velocity = 1.0;
        l.set(&s);
        let peak = |l: &mut Looplet, vel: f32| {
            l.note_on(60, vel);
            let (a, _) = play(l, 4800);
            l.choke();
            a.iter().fold(0.0f32, |m, x| m.max(x.abs()))
        };
        let loud = peak(&mut l, 1.0);
        let soft = peak(&mut l, 0.5);
        assert!((loud - 0.5).abs() < 0.02, "{loud}");
        assert!((soft / loud - 0.25).abs() < 0.02, "{soft}");
    }
}
