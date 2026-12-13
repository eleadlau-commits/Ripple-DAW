//! Granulator: a sample-based granular instrument. Each note plays a cloud of short grains cut
//! from one sample: where in the sample (`position`, moved along by `scan` and scattered by
//! `spray`), how long each grain is (`size`), how many start a second (`density`, at a steady
//! rate or at random), their pitch (the key played against `root`, plus `pitch` and a random
//! `variation`), their window (`shape`) and how wide they spread in the stereo field.
//! `freeze` holds the scan where it is. Every voice has its own cloud, envelope and per-note
//! expression (MPE): its own bend retunes its grains, slide moves its position, pressure makes
//! it louder.
//!
//! Ported from Mutable Instruments Clouds (`clouds/dsp/grain.h` and
//! `clouds/dsp/granular_sample_player.h`, Copyright 2014 Emilie Gillet, MIT licence; see
//! THIRD_PARTY.md for the licence text), translated into Rust and changed for a sample player:
//! * the grain window is Clouds' `Grain::RenderEnvelope`: a phase running 0..2 folded into a
//!   triangle, sharpened into a trapezoid by a slope (shape below one half) or blended towards
//!   a raised cosine (above one half);
//! * a grain's stereo gains are Clouds' (a pan spread at random around the centre; a stereo
//!   sample cross-feeds its sides as it pans);
//! * the grain timing is Clouds' two seeds, deterministic (a steady rate) and probabilistic
//!   (here as exponential gaps between grains, a Poisson process), one per mode;
//! * the level is normalised by the square root of the grains that overlap, as Clouds does
//!   (`fast_rsqrt_carmack(num_grains - 1)`), here from the expected overlap and the window's
//!   mean square so it does not pump;
//! * Clouds reads a circular recording buffer; here the grains read the sample as a loop with
//!   4-point Hermite interpolation ([`crate::fx2::hermite`]).
//!
//! Granular synthesis in general: C. Roads, *Microsound* (MIT Press, 2001). Nothing is
//! allocated after [`Granulator::new`]: the voices and their grains are made up front, and the
//! sample arrives shared (`Arc`), the replaced one handed back to be freed on the control side.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::KindInfo;
use crate::drift::pick_voice;
use crate::instrument::InstrumentInfo;

// ---- The instrument as the registry sees it ----

/// Its code (the page's `rl_instrument_kind` and `rl_synth3` kind; songs keep its name).
pub const CODE: u8 = 10;
/// Its parameters' holder's code ([`KindInfo::instrument_params`]): the page's `granulator`
/// kind code.
pub const PARAMS: u16 = 104;
/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/granulator.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 104,
    key: "granulator",
    name: "Granulator",
    role: crate::chain::Role::Params,
    about: "Plays a sample of the song as clouds of small grains. Position picks where in the sample they come from, Size and Density how long and how many they are, and Spray how far they wander. Freeze holds the moment; Scan moves through the sample on its own.",
    tags: &["instrument", "granular", "granulator", "grains", "sample", "cloud", "texture"],
    fields: &[
        Field::choice("mode", "Mode", &["classic", "cloud"], 0),
        Field::linear("position", "Position", 0.0, 1.0, 0.25, "%")
            .param("Granulator position"),
        Field::linear("spray", "Spray", 0.0, 2000.0, 20.0, "ms")
            .param("Granulator spray"),
        Field::log("size", "Grain size", 5.0, 1000.0, 80.0, "ms")
            .param("Granulator grain size"),
        Field::log("density", "Density", 1.0, 200.0, 30.0, "/s")
            .param("Granulator density"),
        Field::linear("pitch", "Pitch", -48.0, 48.0, 0.0, "st")
            .param("Granulator pitch"),
        Field::linear("variation", "Pitch variation", 0.0, 24.0, 0.0, "st")
            .param("Granulator pitch variation"),
        Field::linear("shape", "Grain shape", 0.0, 1.0, 0.75, "%")
            .param("Granulator grain shape"),
        Field::linear("scan", "Scan", -4.0, 4.0, 0.0, "")
            .param("Granulator scan"),
        Field::flag("freeze", "Freeze", false),
        Field::linear("spread", "Spread", 0.0, 1.0, 0.3, "%")
            .param("Granulator spread"),
        Field::int("root", "Root", 0.0, 127.0, 60.0),
        Field::linear("amp.attack", "Attack", 0.0, 20000.0, 10.0, "ms")
            .param("Granulator attack"),
        Field::log("amp.decay", "Decay", 1.0, 20000.0, 300.0, "ms")
            .param("Granulator decay"),
        Field::linear("amp.sustain", "Sustain", 0.0, 1.0, 1.0, "%")
            .param("Granulator sustain"),
        Field::log("amp.release", "Release", 1.0, 20000.0, 400.0, "ms")
            .param("Granulator release"),
        Field::linear("velocity", "Velocity", 0.0, 1.0, 0.5, "%")
            .param("Granulator velocity"),
        Field::linear("reverse", "Reverse", 0.0, 1.0, 0.0, "%")
            .param("Granulator reverse"),
        Field::linear("gain", "Volume", -60.0, 12.0, -6.0, "dB")
            .param("Granulator volume"),
    ],
    round_trip: Some(|v| GranulatorSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::instrument_params(
    PARAMS,
    "granulatorParams",
    CODE,
    GRANULATOR_FLOATS,
)
.manifest(&MANIFEST)];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "granulator",
    floats: GRANULATOR_FLOATS,
    make: |m| Box::new(Granulator::at_rate(m.voices.min(VOICES), m.sample_rate)),
}];

impl crate::instrument::Instrument for Granulator {
    fn set(&mut self, v: &[f32]) {
        Granulator::set(self, &GranulatorSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Granulator::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Granulator::note_off(self, pitch);
    }
    fn set_channel(&mut self, ch: u8) -> bool {
        self.ch = ch;
        true
    }
    fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        Granulator::control(self, kind, number, value);
    }
    fn reset_controls(&mut self) {
        Granulator::reset_controls(self);
    }
    fn release_all(&mut self) {
        Granulator::release_all(self);
    }
    fn active(&self) -> bool {
        Granulator::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Granulator::process(self, left, right)
    }
    fn set_sample(&mut self, sample: Option<Arc<Sample>>) -> Option<Arc<Sample>> {
        Granulator::set_sample(self, sample)
    }
}

// ---- The DSP ----
use crate::fx2::{hermite, Noise};
use crate::mpe::Expr;
use crate::synth::{Adsr, Controls, Env, Rates, Stage};
use crate::{Sample, SAMPLE_RATE};
use std::sync::Arc;

const FS: f32 = SAMPLE_RATE as f32;
/// How many numbers [`GranulatorSettings::from_floats`] reads.
pub const GRANULATOR_FLOATS: usize = 19;
/// Grains one voice can sound at once (Clouds' `kMaxNumGrains` is 64 for the whole module).
pub const GRAINS: usize = 32;
/// Voices made by [`Granulator::default`].
pub const VOICES: usize = 8;
/// Frames rendered at a time (the grains are summed into a buffer this long on the stack).
const CHUNK: usize = 64;
/// Points in the raised-cosine table (plus one for interpolation).
const TABLE: usize = 256;
/// How far a full MPE slide moves a voice's position, as a share of the sample.
pub const SLIDE_REACH: f32 = 0.5;
/// The fastest a grain reads (four octaves up) and the slowest (six down).
const MAX_RATE: f32 = 16.0;
const MIN_RATE: f32 = 1.0 / 64.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GranulatorSettings {
    /// 0 classic (grains at a steady rate), 1 cloud (at random, as many on average).
    pub mode: u32,
    /// Where in the sample the grains come from, 0..1.
    pub position: f32,
    /// How far either side of it a grain may start at random, ms (0..2000).
    pub spray_ms: f32,
    /// A grain's length, ms (5..1000).
    pub size_ms: f32,
    /// Grains a second (1..200).
    pub density: f32,
    /// Semitones on top of the key (-48..48), and a random variation either way (0..24).
    pub pitch: f32,
    pub variation: f32,
    /// The grain window: 0 a box, 0.5 a triangle, 1 a raised cosine.
    pub shape: f32,
    /// How fast the position moves on while a note is held, times real time (-4..4).
    pub scan: f32,
    /// Holds the scan where it is.
    pub freeze: bool,
    /// How widely grains spread across the stereo field, 0..1.
    pub spread: f32,
    /// The key that plays the sample at its own pitch.
    pub root: u8,
    pub attack_ms: f32,
    pub decay_ms: f32,
    pub sustain: f32,
    pub release_ms: f32,
    /// How much velocity sets the level, 0..1.
    pub velocity: f32,
    /// The chance a grain plays backwards, 0..1.
    pub reverse: f32,
    pub gain_db: f32,
}

impl Default for GranulatorSettings {
    fn default() -> Self {
        Self {
            mode: 0,
            position: 0.25,
            spray_ms: 20.0,
            size_ms: 80.0,
            density: 30.0,
            pitch: 0.0,
            variation: 0.0,
            shape: 0.75,
            scan: 0.0,
            freeze: false,
            spread: 0.3,
            root: 60,
            attack_ms: 10.0,
            decay_ms: 300.0,
            sustain: 1.0,
            release_ms: 400.0,
            velocity: 0.5,
            reverse: 0.0,
            gain_db: -6.0,
        }
    }
}

impl GranulatorSettings {
    /// mode, position, spray (ms), size (ms), density (/s), pitch (st), variation (st), shape,
    /// scan, freeze, spread, root, attack, decay (ms), sustain, release (ms), velocity, reverse,
    /// gain (dB).
    pub fn to_floats(&self) -> [f32; GRANULATOR_FLOATS] {
        [
            self.mode as f32,
            self.position,
            self.spray_ms,
            self.size_ms,
            self.density,
            self.pitch,
            self.variation,
            self.shape,
            self.scan,
            if self.freeze { 1.0 } else { 0.0 },
            self.spread,
            self.root as f32,
            self.attack_ms,
            self.decay_ms,
            self.sustain,
            self.release_ms,
            self.velocity,
            self.reverse,
            self.gain_db,
        ]
    }

    /// Reads the numbers [`Self::to_floats`] writes, each held to its range (a missing or
    /// broken one reads 0, then is held).
    pub fn from_floats(v: &[f32]) -> GranulatorSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        GranulatorSettings {
            mode: u32::from(at(0) >= 0.5),
            position: u(1),
            spray_ms: at(2).clamp(0.0, 2000.0),
            size_ms: at(3).clamp(5.0, 1000.0),
            density: at(4).clamp(1.0, 200.0),
            pitch: at(5).clamp(-48.0, 48.0),
            variation: at(6).clamp(0.0, 24.0),
            shape: u(7),
            scan: at(8).clamp(-4.0, 4.0),
            freeze: at(9) >= 0.5,
            spread: u(10),
            root: at(11).round().clamp(0.0, 127.0) as u8,
            attack_ms: at(12).clamp(0.0, 20_000.0),
            decay_ms: at(13).clamp(1.0, 20_000.0),
            sustain: u(14),
            release_ms: at(15).clamp(1.0, 20_000.0),
            velocity: u(16),
            reverse: u(17),
            gain_db: at(18).clamp(-60.0, 12.0),
        }
    }
}

/// Clouds' window parameters for a shape 0..1: (slope, smoothness). Below one half the
/// triangle is steepened into a trapezoid (slope above 1, smoothness 0); above, it is blended
/// towards a raised cosine by the smoothness (slope 0, unused).
pub fn window_params(shape: f32) -> (f32, f32) {
    let shape = shape.clamp(0.0, 1.0);
    if shape >= 0.5 {
        (0.0, (shape - 0.5) * 2.0)
    } else {
        (0.5 / (shape + 0.01), 0.0)
    }
}

/// The window's mean square over a grain, for the level normalisation: a trapezoid whose
/// ramps fill `1 / slope` of each half has (1 - f) + f / 3 (f that share), a triangle 1/3, a
/// raised cosine 3/8 (the smooth windows lie between the last two).
pub fn window_power(shape: f32) -> f32 {
    let (slope, smooth) = window_params(shape);
    if smooth > 0.0 {
        1.0 / 3.0 + smooth * (3.0 / 8.0 - 1.0 / 3.0)
    } else {
        let f = (1.0 / slope).min(1.0);
        (1.0 - f) + f / 3.0
    }
}

/// The level a voice's cloud is scaled by: grains add up as if uncorrelated, so the sum's RMS
/// grows as the square root of how many overlap (`density` × size, at most [`GRAINS`]) times
/// the window's mean square. A sparse cloud (less than one grain's worth) plays at full level.
pub fn cloud_gain(density: f32, size_s: f32, shape: f32) -> f32 {
    let overlap = (density * size_s).clamp(0.0, GRAINS as f32);
    let power = overlap * window_power(shape);
    if power > 1.0 {
        1.0 / power.sqrt()
    } else {
        1.0
    }
}

/// The window at `tri` (0..1 up and back down, Clouds' folded phase).
#[inline]
fn window(tri: f32, slope: f32, smooth: f32, table: &[f32; TABLE + 1]) -> f32 {
    if smooth > 0.0 {
        let x = tri * TABLE as f32;
        let i = (x as usize).min(TABLE - 1);
        let t = x - i as f32;
        let w = table[i] + t * (table[i + 1] - table[i]);
        tri + smooth * (w - tri)
    } else {
        (tri * slope).min(1.0)
    }
}

/// A sample channel at a fractional frame, the sample taken as a loop (`pos` in 0..len).
#[inline]
fn read(ch: &[f32], pos: f64) -> f32 {
    let len = ch.len();
    let i = pos as usize;
    let t = (pos - i as f64) as f32;
    if i >= 1 && i + 2 < len {
        hermite(ch[i - 1], ch[i], ch[i + 1], ch[i + 2], t)
    } else {
        let at = |k: isize| ch[(i as isize + k).rem_euclid(len as isize) as usize];
        hermite(at(-1), at(0), at(1), at(2), t)
    }
}

/// `pos` brought into 0..len.
#[inline]
fn wrap(pos: f64, len: f64) -> f64 {
    let p = pos % len;
    if p < 0.0 {
        p + len
    } else {
        p
    }
}

/// Adds one grain into `bl`/`br` (the frames of the chunk from where it starts), and ends it
/// when its window is done. A run that stays clear of the sample's ends reads straight; one
/// that crosses an end wraps (the sample is a loop).
#[inline]
fn render(
    g: &mut Grain,
    sl: &[f32],
    sr: &[f32],
    d: &Derived,
    table: &[f32; TABLE + 1],
    out: (&mut [f32], &mut [f32]),
) {
    let (bl, br) = out;
    let lenf = sl.len() as f64;
    // Frames left in its window.
    let left = ((2.0 - g.phase) / g.inc).ceil().max(0.0) as usize;
    let k = bl.len().min(br.len()).min(left);
    let (ll, rl, rr, lr) = (g.gain_l, 1.0 - g.gain_r, g.gain_r, 1.0 - g.gain_l);
    let end = g.pos + g.rate * k as f64;
    if g.pos.min(end) >= 1.0 && g.pos.max(end) < lenf - 3.0 {
        for (yl, yr) in bl[..k].iter_mut().zip(br[..k].iter_mut()) {
            let w = window(1.0 - (g.phase - 1.0).abs(), d.slope, d.smooth, table);
            let i = g.pos as usize;
            let t = (g.pos - i as f64) as f32;
            let l = hermite(sl[i - 1], sl[i], sl[i + 1], sl[i + 2], t) * w;
            let r = hermite(sr[i - 1], sr[i], sr[i + 1], sr[i + 2], t) * w;
            *yl += l * ll + r * rl;
            *yr += r * rr + l * lr;
            g.pos += g.rate;
            g.phase += g.inc;
        }
    } else {
        for (yl, yr) in bl[..k].iter_mut().zip(br[..k].iter_mut()) {
            let w = window(1.0 - (g.phase - 1.0).abs(), d.slope, d.smooth, table);
            let l = read(sl, g.pos) * w;
            let r = read(sr, g.pos) * w;
            *yl += l * ll + r * rl;
            *yr += r * rr + l * lr;
            g.pos += g.rate;
            if g.pos >= lenf {
                g.pos -= lenf;
            } else if g.pos < 0.0 {
                g.pos += lenf;
            }
            g.phase += g.inc;
        }
    }
    if k >= left || g.phase >= 2.0 {
        g.active = false;
    }
}

/// One grain (Clouds' `Grain`).
#[derive(Debug, Clone, Copy)]
struct Grain {
    active: bool,
    /// Frames to wait before it starts, within the chunk it was started in.
    pre: usize,
    /// Where it reads, frames into the sample, and how far it moves each frame.
    pos: f64,
    rate: f64,
    /// The window's phase (0..2) and its step.
    phase: f32,
    inc: f32,
    gain_l: f32,
    gain_r: f32,
}

impl Grain {
    const IDLE: Grain = Grain {
        active: false,
        pre: 0,
        pos: 0.0,
        rate: 1.0,
        phase: 2.0,
        inc: 0.0,
        gain_l: 1.0,
        gain_r: 1.0,
    };
}

#[derive(Debug, Clone)]
struct Voice {
    note: u8,
    /// The MPE channel it was played on, plus one (0: none); with `note`, which note it is.
    ch: u8,
    gate: bool,
    pedal: bool,
    age: u64,
    level: f32,
    amp: Env,
    x: Expr,
    /// How far the scan has moved the position, frames.
    scan: f64,
    /// Frames until the next grain.
    next: f32,
    rng: Noise,
    grains: [Grain; GRAINS],
}

impl Voice {
    fn idle(seed: u32) -> Voice {
        Voice {
            note: 0,
            ch: 0,
            gate: false,
            pedal: false,
            age: 0,
            level: 0.0,
            amp: Env::IDLE,
            x: Expr::REST,
            scan: 0.0,
            next: 0.0,
            rng: Noise(seed.max(1)),
            grains: [Grain::IDLE; GRAINS],
        }
    }

    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }

    fn release(&mut self) {
        self.gate = false;
        self.pedal = false;
        self.amp.stage = Stage::Release;
    }

    /// A random number 0..1.
    #[inline]
    fn uniform(&mut self) -> f32 {
        0.5 * self.rng.sample() + 0.5
    }
}

/// What the settings come to, worked out when they change.
#[derive(Debug, Clone, Copy, Default)]
struct Derived {
    amp: Rates,
    gain: f32,
    /// Frames between grains (on average, in cloud mode).
    gap: f32,
    size: f32,
    spray: f32,
    slope: f32,
    smooth: f32,
    norm: f32,
}

#[derive(Debug, Clone)]
pub struct Granulator {
    s: GranulatorSettings,
    d: Derived,
    sample: Option<Arc<Sample>>,
    voices: Box<[Voice]>,
    clock: u64,
    /// The channel of the note being played or moved now (MPE, plus one; 0: none), set
    /// around each call ([`crate::instrument::Instrument::set_channel`]).
    pub(crate) ch: u8,
    controls: Controls,
    table: [f32; TABLE + 1],
    fs: f32,
}

impl Default for Granulator {
    fn default() -> Self {
        Self::new(VOICES)
    }
}

impl Granulator {
    /// A Granulator with `voices` voices (made here, with all their grains).
    pub fn new(voices: usize) -> Self {
        Self::at_rate(voices, FS)
    }

    /// A Granulator with `voices` voices at the sample rate `fs`.
    pub fn at_rate(voices: usize, fs: f32) -> Self {
        let mut table = [0.0; TABLE + 1];
        for (i, t) in table.iter_mut().enumerate() {
            *t = 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / TABLE as f32).cos();
        }
        let voices: Vec<Voice> = (0..voices.max(1))
            .map(|i| Voice::idle(0x2545_f491 ^ (i as u32).wrapping_mul(0x9e37_79b9)))
            .collect();
        let mut g = Self {
            s: GranulatorSettings::default(),
            d: Derived::default(),
            sample: None,
            voices: voices.into_boxed_slice(),
            clock: 0,
            ch: 0,
            controls: Controls::default(),
            table,
            fs,
        };
        g.set(&GranulatorSettings::default());
        g
    }

    pub fn set(&mut self, s: &GranulatorSettings) {
        self.s = *s;
        let (slope, smooth) = window_params(s.shape);
        self.d = Derived {
            amp: Rates::at(
                &Adsr {
                    attack_ms: s.attack_ms,
                    decay_ms: s.decay_ms,
                    sustain: s.sustain,
                    release_ms: s.release_ms,
                },
                self.fs,
            ),
            gain: crate::fx::db_to_gain(s.gain_db),
            gap: self.fs / s.density.max(1.0),
            size: (s.size_ms * 0.001 * self.fs).max(16.0),
            spray: s.spray_ms * 0.001 * self.fs,
            slope,
            smooth,
            norm: cloud_gain(s.density, s.size_ms * 0.001, s.shape),
        };
    }

    pub fn settings(&self) -> &GranulatorSettings {
        &self.s
    }

    /// Sets the sample the grains are cut from; gives back the one it replaces (to be freed
    /// off the audio thread). The grains sounding stop; the notes keep going.
    pub fn set_sample(&mut self, sample: Option<Arc<Sample>>) -> Option<Arc<Sample>> {
        for v in self.voices.iter_mut() {
            v.grains = [Grain::IDLE; GRAINS];
            v.scan = 0.0;
        }
        std::mem::replace(&mut self.sample, sample)
    }

    pub fn sample(&self) -> Option<&Arc<Sample>> {
        self.sample.as_ref()
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    /// Voices sounding now (for tests and meters).
    pub fn voices_sounding(&self) -> usize {
        self.voices.iter().filter(|v| v.active()).count()
    }

    /// Grains sounding now, over all voices.
    pub fn grains_sounding(&self) -> usize {
        self.voices
            .iter()
            .map(|v| v.grains.iter().filter(|g| g.active).count())
            .sum()
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        let vs = &self.voices;
        let i = pick_voice(
            vs.len(),
            |i| vs[i].active(),
            |i| vs[i].note == note && vs[i].ch == self.ch,
            |i| vs[i].gate,
            |i| vs[i].amp.level,
            |i| vs[i].age,
        );
        self.clock += 1;
        let vel = velocity.clamp(0.0, 1.0);
        let level = 1.0 - self.s.velocity * (1.0 - vel * vel);
        let v = &mut self.voices[i];
        let keep = v.active() && v.note == note && v.ch == self.ch;
        if !keep {
            v.grains = [Grain::IDLE; GRAINS];
            v.amp = Env::IDLE;
            v.scan = 0.0;
            v.next = 0.0;
        }
        v.note = note;
        v.ch = self.ch;
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.level = level;
        v.x = Expr::REST;
        v.amp.stage = Stage::Attack;
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.controls.sustain;
        for v in self.voices.iter_mut() {
            if v.gate && v.note == note && v.ch == self.ch {
                if held {
                    v.pedal = true;
                } else {
                    v.release();
                }
            }
        }
    }

    /// A controller: per-note expression goes to the note's voice, the rest to all.
    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        if crate::mpe::per_note(kind) {
            for v in self
                .voices
                .iter_mut()
                .filter(|v| v.active() && v.note == number && v.ch == self.ch)
            {
                v.x.set(kind, value);
            }
            return;
        }
        if self.controls.set(kind, number, value) {
            for v in self.voices.iter_mut().filter(|v| v.gate && v.pedal) {
                v.release();
            }
        }
    }

    pub fn controls(&self) -> &Controls {
        &self.controls
    }

    pub fn reset_controls(&mut self) {
        self.control(crate::EventKind::Cc, 121, 0.0);
    }

    pub fn release_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            v.release();
        }
    }

    /// Stops every voice at once.
    pub fn choke(&mut self) {
        for v in self.voices.iter_mut() {
            v.amp = Env::IDLE;
            v.gate = false;
            v.grains = [Grain::IDLE; GRAINS];
        }
    }

    /// Starts a grain in `v`, `pre` frames into the chunk.
    fn start(s: &GranulatorSettings, d: &Derived, bend: f32, len: f64, v: &mut Voice, pre: usize) {
        let Some(g) = v.grains.iter().position(|g| !g.active) else {
            return;
        };
        let var = if s.variation > 0.0 {
            (2.0 * v.uniform() - 1.0) * s.variation
        } else {
            0.0
        };
        let semis = v.note as f32 - s.root as f32 + s.pitch + bend + v.x.bend + var;
        let mut rate = (semis / 12.0).exp2().clamp(MIN_RATE, MAX_RATE);
        if s.reverse > 0.0 && v.uniform() < s.reverse {
            rate = -rate;
        }
        let jitter = if d.spray > 0.0 {
            (v.uniform() - 0.5) * d.spray
        } else {
            0.0
        };
        let at = (s.position + v.x.slide * SLIDE_REACH) as f64 * len + v.scan + jitter as f64;
        // Clouds' pan: random around the centre; past it, the far side fades.
        let pan = 0.5 + s.spread * (v.uniform() - 0.5);
        let (gain_l, gain_r) = if pan < 0.5 {
            (1.0, 2.0 * pan)
        } else {
            (2.0 * (1.0 - pan), 1.0)
        };
        v.grains[g] = Grain {
            active: true,
            pre,
            pos: wrap(at, len),
            rate: rate as f64,
            phase: 0.0,
            inc: 2.0 / d.size,
            gain_l,
            gain_r,
        };
    }

    /// Adds the voices into `left` and `right`; whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if !self.active() {
            return false;
        }
        let n = left.len().min(right.len());
        let Some(sample) = self.sample.as_deref() else {
            // No sample: the envelopes still run, so notes end as they should.
            for v in self.voices.iter_mut().filter(|v| v.active()) {
                for _ in 0..n {
                    v.amp.next(&self.d.amp);
                }
            }
            return false;
        };
        let (sl, sr) = (&sample.left[..], &sample.right[..]);
        let len = sl.len().min(sr.len());
        if len < 4 {
            return false;
        }
        let lenf = len as f64;
        let (sl, sr) = (&sl[..len], &sr[..len]);
        let s = self.s;
        let d = self.d;
        let bend = crate::dsp::bend_semitones(self.controls.bend, 0.0, 0.0);
        let table = &self.table;
        let scan_step = if s.freeze { 0.0 } else { s.scan as f64 };
        let cloud = s.mode == 1;
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            let mut done = 0;
            while done < n {
                let m = (n - done).min(CHUNK);
                // New grains this chunk (while the note sounds).
                if v.amp.stage != Stage::Release || v.amp.level > 1e-3 {
                    while v.next < m as f32 {
                        let pre = v.next.max(0.0) as usize;
                        Self::start(&s, &d, bend, lenf, v, pre);
                        v.next += if cloud {
                            // Exponential gaps: a Poisson process at the density.
                            -d.gap * (1.0 - v.uniform()).max(1e-6).ln()
                        } else {
                            d.gap
                        };
                    }
                }
                v.next -= m as f32;
                let mut bl = [0.0f32; CHUNK];
                let mut br = [0.0f32; CHUNK];
                for g in v.grains.iter_mut().filter(|g| g.active) {
                    let from = g.pre.min(m);
                    g.pre -= from;
                    if g.pre > 0 {
                        continue;
                    }
                    render(g, sl, sr, &d, table, (&mut bl[from..m], &mut br[from..m]));
                }
                let k = d.norm * d.gain * v.level * v.x.gain();
                let (ol, or) = (&mut left[done..done + m], &mut right[done..done + m]);
                for i in 0..m {
                    let e = v.amp.next(&d.amp) * k;
                    ol[i] += bl[i] * e;
                    or[i] += br[i] * e;
                }
                v.scan = wrap(v.scan + scan_step * m as f64, lenf);
                done += m;
                if !v.active() {
                    v.grains = [Grain::IDLE; GRAINS];
                    break;
                }
            }
        }
        true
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

    fn play(g: &mut Granulator, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            g.process(bl, br);
        }
        (l, r)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// Zero crossings a second (twice the frequency of a sine).
    fn crossings(x: &[f32]) -> f32 {
        let c = x
            .windows(2)
            .filter(|w| (w[0] <= 0.0) != (w[1] <= 0.0))
            .count();
        c as f32 / (x.len() as f32 / FS)
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = GranulatorSettings {
            mode: 1,
            position: 0.6,
            freeze: true,
            root: 48,
            reverse: 0.25,
            ..GranulatorSettings::default()
        };
        assert_eq!(GranulatorSettings::from_floats(&s.to_floats()), s);
        let wild = GranulatorSettings::from_floats(&[9.0, 4.0, -3.0, 1e9, f32::NAN, 99.0]);
        assert_eq!(wild.mode, 1);
        assert_eq!(wild.position, 1.0);
        assert_eq!(wild.spray_ms, 0.0);
        assert_eq!(wild.size_ms, 1000.0);
        assert_eq!(wild.density, 1.0);
        assert_eq!(wild.pitch, 48.0);
    }

    #[test]
    fn the_window_follows_clouds_shapes() {
        let t = Granulator::default().table;
        // A box-like trapezoid, a triangle, a raised cosine.
        let (s0, m0) = window_params(0.0);
        assert!((window(0.1, s0, m0, &t) - 1.0).abs() < 1e-6);
        let (s1, m1) = window_params(0.49);
        assert!((window(0.5, s1, m1, &t) - 0.5).abs() < 0.01);
        let (s2, m2) = window_params(1.0);
        assert!((window(0.5, s2, m2, &t) - 0.5).abs() < 1e-3);
        assert!((window(0.25, s2, m2, &t) - 0.1464).abs() < 1e-3);
        assert!(window(0.0, s2, m2, &t).abs() < 1e-6);
        assert!((window(1.0, s2, m2, &t) - 1.0).abs() < 1e-6);
        // Smoother windows hold less power.
        assert!(window_power(0.0) > window_power(0.5));
        assert!((window_power(1.0) - 0.375).abs() < 1e-6);
    }

    #[test]
    fn the_cloud_gain_keeps_dense_clouds_level() {
        assert_eq!(cloud_gain(1.0, 0.05, 1.0), 1.0);
        let a = cloud_gain(20.0, 0.2, 1.0);
        let b = cloud_gain(80.0, 0.2, 1.0);
        assert!((a / b - 2.0).abs() < 1e-3);
    }

    #[test]
    fn a_note_plays_grains_at_its_pitch_and_ends_after_release() {
        let mut g = Granulator::default();
        assert!(g.set_sample(Some(sine(440.0, 2.0))).is_none());
        g.set(&GranulatorSettings {
            spray_ms: 0.0,
            spread: 0.0,
            size_ms: 100.0,
            density: 40.0,
            ..GranulatorSettings::default()
        });
        g.note_on(60, 1.0);
        let (l, r) = play(&mut g, 24_000);
        let body = &l[4_800..];
        assert!(rms(body) > 0.05, "{}", rms(body));
        assert!((crossings(body) / 2.0 - 440.0).abs() < 25.0);
        assert!(rms(&r[4_800..]) > 0.05);
        g.note_on(72, 1.0);
        g.note_off(60);
        let (l, _) = play(&mut g, 24_000);
        // An octave up for the C an octave above the root.
        assert!((crossings(&l[4_800..]) / 2.0 - 880.0).abs() < 40.0);
        g.note_off(72);
        play(&mut g, 48_000);
        assert!(!g.active());
        assert_eq!(g.grains_sounding(), 0);
    }

    #[test]
    fn density_changes_how_many_grains_not_the_level() {
        let level = |density: f32| {
            let mut g = Granulator::default();
            g.set_sample(Some(sine(220.0, 2.0)));
            g.set(&GranulatorSettings {
                density,
                size_ms: 200.0,
                spray_ms: 300.0,
                spread: 0.0,
                shape: 1.0,
                ..GranulatorSettings::default()
            });
            g.note_on(60, 1.0);
            let (l, _) = play(&mut g, 48_000);
            (rms(&l[9_600..]), g.grains_sounding())
        };
        let (a, ga) = level(20.0);
        let (b, gb) = level(120.0);
        assert!(gb > ga * 3, "{ga} {gb}");
        let db = 20.0 * (b / a).log10();
        assert!(db.abs() < 4.5, "{db} dB");
    }

    #[test]
    fn cloud_mode_scatters_grain_starts() {
        let mut g = Granulator::default();
        g.set_sample(Some(sine(220.0, 1.0)));
        g.set(&GranulatorSettings {
            mode: 1,
            density: 50.0,
            ..GranulatorSettings::default()
        });
        g.note_on(60, 1.0);
        let mut counts = vec![];
        for _ in 0..40 {
            play(&mut g, 1200);
            counts.push(g.grains_sounding());
        }
        let first = counts[10];
        assert!(counts[10..].iter().any(|&c| c != first));
        assert!(rms(&play(&mut g, 4800).0) > 0.01);
    }

    #[test]
    fn scan_moves_through_the_sample_and_freeze_holds_it() {
        // A sample whose first half is quiet and second half loud.
        let n = 48_000;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let a = if i < n / 2 { 0.02 } else { 0.5 };
                a * (std::f32::consts::TAU * 300.0 * i as f32 / FS).sin()
            })
            .collect();
        let sample = Arc::new(Sample::new(x.clone(), x));
        let run = |freeze: bool| {
            let mut g = Granulator::default();
            g.set_sample(Some(sample.clone()));
            g.set(&GranulatorSettings {
                position: 0.1,
                spray_ms: 0.0,
                scan: 1.0,
                freeze,
                ..GranulatorSettings::default()
            });
            g.note_on(60, 1.0);
            play(&mut g, 24_000);
            rms(&play(&mut g, 9_600).0)
        };
        let moving = run(false);
        let held = run(true);
        assert!(moving > 5.0 * held, "{moving} {held}");
    }

    #[test]
    fn per_note_expression_bends_and_presses_one_voice() {
        let mut g = Granulator::default();
        g.set_sample(Some(sine(440.0, 2.0)));
        g.set(&GranulatorSettings {
            spray_ms: 0.0,
            spread: 0.0,
            ..GranulatorSettings::default()
        });
        g.note_on(60, 1.0);
        play(&mut g, 9_600);
        let before = play(&mut g, 24_000).0;
        g.control(crate::EventKind::NoteBend, 60, 12.0);
        g.control(crate::EventKind::NotePressure, 60, 1.0);
        play(&mut g, 9_600);
        let after = play(&mut g, 24_000).0;
        assert!((crossings(&after) / 2.0 - 880.0).abs() < 40.0);
        assert!(rms(&after) > rms(&before) * 1.3);
        // Another note's expression leaves this voice alone.
        g.control(crate::EventKind::NoteBend, 61, -12.0);
        let still = play(&mut g, 24_000).0;
        assert!((crossings(&still) / 2.0 - 880.0).abs() < 40.0);
    }

    #[test]
    fn a_new_sample_hands_back_the_old_and_no_sample_is_silent() {
        let mut g = Granulator::default();
        g.note_on(60, 1.0);
        let (l, _) = play(&mut g, 4800);
        assert!(l.iter().all(|v| *v == 0.0));
        let a = sine(100.0, 0.5);
        g.set_sample(Some(a.clone()));
        let old = g.set_sample(Some(sine(200.0, 0.5))).unwrap();
        assert!(Arc::ptr_eq(&old, &a));
        // Reverse grains and a short sample still read inside it.
        g.set(&GranulatorSettings {
            reverse: 1.0,
            spray_ms: 2000.0,
            pitch: 48.0,
            ..GranulatorSettings::default()
        });
        let (l, _) = play(&mut g, 48_000);
        assert!(l.iter().all(|v| v.is_finite()));
        assert!(rms(&l) > 0.001);
    }

    #[test]
    fn eight_voices_of_dense_grains_run_fast_enough() {
        let mut g = Granulator::default();
        g.set_sample(Some(sine(220.0, 4.0)));
        g.set(&GranulatorSettings {
            density: 100.0,
            size_ms: 300.0,
            ..GranulatorSettings::default()
        });
        for k in 0..8 {
            g.note_on(48 + 3 * k, 0.8);
        }
        let mut l = vec![0.0; 128];
        let mut r = vec![0.0; 128];
        let t = std::time::Instant::now();
        let blocks = 375; // one second
        for _ in 0..blocks {
            g.process(&mut l, &mut r);
        }
        let secs = t.elapsed().as_secs_f64();
        // 256 grains a second's work, well inside real time even in a debug build on a
        // busy machine.
        assert!(secs < 2.0, "{secs} s");
    }
}
