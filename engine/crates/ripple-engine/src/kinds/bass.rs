//! Bass: a monophonic bass synth, after Live 12 Suite's Bass as Ableton describes it in public
//! (one voice: a saw-to-square oscillator with a second detuned and a sub, a resonant ladder
//! low pass with its own decay, accent, glide and legato, drive). The arithmetic is Ripple's own:
//! * the oscillators are band-limited with polyBLEP (V. Välimäki and A. Huovilainen, IEEE SPM
//!   24(2), 2007);
//! * the low pass is a four-pole transistor ladder solved without a delay in its feedback
//!   (V. Zavalishin, "The Art of VA Filter Design", rev. 2.1.2, 2020, chapter 5: the ladder from
//!   four trapezoidal one-poles, its feedback found in closed form), with a soft clip on what
//!   enters it, as the ladder's input pair does (A. Huovilainen, "Non-linear digital
//!   implementation of the Moog ladder filter", DAFx-04, 2004);
//! * accent and slide follow the TB-303's well-documented behaviour: a hit above velocity 100
//!   opens the filter further and plays louder, and a note played before the last is let go
//!   slides to it without starting its envelopes again.
//!
//! Nothing allocates while it plays: the held notes are a fixed array.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::KindInfo;
use crate::drift::poly_blep;
use crate::fx2::Noise;
use crate::instrument::{Instrument, InstrumentInfo};
use crate::synth::{Adsr, Controls, Env, Rates, Stage};
use crate::EventKind;

/// Its code (the page's `rl_instrument_kind` and `rl_synth3` kind; songs keep its name).
pub const CODE: u8 = 17;
/// Its parameters' holder's code ([`KindInfo::instrument_params`]).
pub const PARAMS: u16 = 111;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/bass.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 111,
    key: "bass",
    name: "Bass",
    role: crate::chain::Role::Params,
    about: "A mono bass synth: a saw-to-square oscillator, a detuned second saw, a sub and noise into a resonant ladder filter with its own decay. Notes played harder than 100 accent, and overlapping notes slide with glide. Drive adds grit.",
    tags: &["instrument", "bass", "synth", "mono", "monophonic", "acid", "303", "sub", "reese", "ladder", "glide", "slide", "accent"],
    fields: &[
        Field::linear("wave", "Wave", 0.0, 1.0, 0.0, "%")
            .param("Bass wave"),
        Field::linear("width", "Width", 0.0, 1.0, 0.0, "%")
            .param("Bass width"),
        Field::linear("sub", "Sub", 0.0, 1.0, 0.5, "%")
            .param("Bass sub"),
        Field::linear("osc2", "Osc 2", 0.0, 1.0, 0.0, "%")
            .param("Bass osc 2"),
        Field::linear("detune", "Detune", 0.0, 50.0, 7.0, "ct")
            .param("Bass detune"),
        Field::linear("noise", "Noise", 0.0, 1.0, 0.0, "%")
            .param("Bass noise"),
        Field::int("octave", "Octave", -2.0, 1.0, -1.0),
        Field::log("cutoff", "Cutoff", 20.0, 20000.0, 400.0, "Hz")
            .param("Bass cutoff"),
        Field::linear("resonance", "Resonance", 0.0, 1.0, 0.4, "%")
            .param("Bass resonance"),
        Field::linear("env", "Filter envelope", 0.0, 1.0, 0.5, "%")
            .param("Bass filter envelope"),
        Field::log("fDecay", "Filter decay", 10.0, 5000.0, 300.0, "ms")
            .param("Bass filter decay"),
        Field::linear("accent", "Accent", 0.0, 1.0, 0.5, "%")
            .param("Bass accent"),
        Field::linear("drive", "Drive", 0.0, 1.0, 0.2, "%")
            .param("Bass drive"),
        Field::linear("glide", "Glide", 0.0, 2000.0, 60.0, "ms")
            .param("Bass glide"),
        Field::flag("legato", "Legato", true),
        Field::log("attack", "Attack", 0.5, 20000.0, 2.0, "ms")
            .param("Bass attack"),
        Field::log("decay", "Decay", 1.0, 20000.0, 800.0, "ms")
            .param("Bass decay"),
        Field::linear("sustain", "Sustain", 0.0, 1.0, 0.8, "%")
            .param("Bass sustain"),
        Field::log("release", "Release", 1.0, 20000.0, 80.0, "ms")
            .param("Bass release"),
        Field::linear("key", "Key tracking", 0.0, 1.0, 0.3, "%")
            .param("Bass key tracking"),
        Field::linear("velocity", "Velocity", 0.0, 1.0, 0.4, "%")
            .param("Bass velocity"),
        Field::linear("gain", "Volume", -60.0, 12.0, -10.0, "dB")
            .param("Bass volume"),
    ],
    presets: &[
        ("Rubber Bass", &[]),
        ("Acid Line", &[("wave", Value::Num(0.0)), ("sub", Value::Num(0.0)), ("cutoff", Value::Num(300.0)), ("resonance", Value::Num(0.85)), ("env", Value::Num(0.6)), ("fDecay", Value::Num(220.0)), ("accent", Value::Num(0.9)), ("drive", Value::Num(0.4)), ("glide", Value::Num(70.0)), ("sustain", Value::Num(0.9)), ("octave", Value::Num(-1.0))]),
        ("Square Acid", &[("wave", Value::Num(1.0)), ("sub", Value::Num(0.0)), ("cutoff", Value::Num(250.0)), ("resonance", Value::Num(0.8)), ("env", Value::Num(0.65)), ("fDecay", Value::Num(180.0)), ("accent", Value::Num(0.9)), ("drive", Value::Num(0.5)), ("glide", Value::Num(70.0))]),
        ("Sub Bass", &[("wave", Value::Num(1.0)), ("width", Value::Num(0.0)), ("sub", Value::Num(1.0)), ("cutoff", Value::Num(180.0)), ("resonance", Value::Num(0.1)), ("env", Value::Num(0.1)), ("drive", Value::Num(0.0)), ("glide", Value::Num(0.0)), ("release", Value::Num(120.0))]),
        ("Reese", &[("wave", Value::Num(0.0)), ("osc2", Value::Num(1.0)), ("detune", Value::Num(22.0)), ("sub", Value::Num(0.3)), ("cutoff", Value::Num(900.0)), ("resonance", Value::Num(0.2)), ("env", Value::Num(0.15)), ("fDecay", Value::Num(900.0)), ("drive", Value::Num(0.35)), ("glide", Value::Num(40.0))]),
        ("Pluck Bass", &[("wave", Value::Num(0.3)), ("sub", Value::Num(0.4)), ("cutoff", Value::Num(250.0)), ("resonance", Value::Num(0.3)), ("env", Value::Num(0.7)), ("fDecay", Value::Num(120.0)), ("decay", Value::Num(350.0)), ("sustain", Value::Num(0.2)), ("glide", Value::Num(0.0)), ("legato", Value::Flag(false))]),
        ("Growl", &[("wave", Value::Num(0.6)), ("width", Value::Num(0.6)), ("osc2", Value::Num(0.5)), ("detune", Value::Num(9.0)), ("noise", Value::Num(0.05)), ("cutoff", Value::Num(600.0)), ("resonance", Value::Num(0.6)), ("env", Value::Num(0.4)), ("fDecay", Value::Num(400.0)), ("drive", Value::Num(0.9))]),
    ],
    // The order the page writes its settings in.
    saved_order: &["wave", "width", "sub", "osc2", "detune", "noise", "octave", "cutoff", "resonance", "env", "fDecay", "accent", "drive", "glide", "attack", "decay", "sustain", "release", "key", "velocity", "gain", "legato"],
    round_trip: Some(|v| BassSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::instrument_params(
    PARAMS,
    "bassParams",
    CODE,
    BASS_FLOATS,
)
.manifest(&MANIFEST)
.bench(
    "Bass (saw and sub, resonant ladder, accent, a hit every 1/16)",
    || {
        BassSettings {
            resonance: 0.7,
            drive: 0.5,
            ..BassSettings::default()
        }
        .to_floats()
        .to_vec()
    },
)];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "bass",
    floats: BASS_FLOATS,
    make: |m| Box::new(Bass::at_rate(m.sample_rate)),
}];

impl Instrument for Bass {
    fn set(&mut self, v: &[f32]) {
        Bass::set(self, &BassSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Bass::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Bass::note_off(self, pitch);
    }
    fn control(&mut self, kind: EventKind, number: u8, value: f32) {
        if self.controls.set(kind, number, value) && self.held == 0 {
            self.release();
        }
    }
    fn reset_controls(&mut self) {
        self.control(EventKind::Cc, 121, 0.0);
    }
    fn release_all(&mut self) {
        self.held = 0;
        self.release();
    }
    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Bass::process(self, left, right)
    }
}

#[cfg(test)]
const FS: f32 = crate::SAMPLE_RATE as f32;
/// How many numbers [`BassSettings::from_floats`] reads.
pub const BASS_FLOATS: usize = 22;
/// Notes it remembers held (the one played last sounds).
const HELD: usize = 16;
/// Frames between filter retunes.
const STEP: usize = 16;
/// The velocity above which a note is accented (100 of 127).
pub const ACCENT_AT: f32 = 100.0 / 127.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BassSettings {
    /// The oscillator: saw (0) to square (1), and the square's width (0: 50%, 1: 10%).
    pub wave: f32,
    pub width: f32,
    /// A square an octave down, a second saw detuned by `detune` cents (0..50), noise: 0..1.
    pub sub: f32,
    pub osc2: f32,
    pub detune: f32,
    pub noise: f32,
    /// Octaves, -2..1.
    pub octave: f32,
    /// The ladder: cutoff Hz (20..20,000), resonance 0..1, the envelope's reach 0..1 (six
    /// octaves), its decay ms (10..5000).
    pub cutoff: f32,
    pub resonance: f32,
    pub env: f32,
    pub f_decay_ms: f32,
    /// How much an accented note (velocity over 100) opens and lifts, 0..1.
    pub accent: f32,
    pub drive: f32,
    /// Glide, ms (0..2000); legato: glide only between notes that overlap.
    pub glide_ms: f32,
    pub legato: bool,
    pub amp: Adsr,
    pub key: f32,
    pub velocity: f32,
    pub gain_db: f32,
}

impl Default for BassSettings {
    fn default() -> Self {
        BassSettings {
            wave: 0.0,
            width: 0.0,
            sub: 0.5,
            osc2: 0.0,
            detune: 7.0,
            noise: 0.0,
            octave: -1.0,
            cutoff: 400.0,
            resonance: 0.4,
            env: 0.5,
            f_decay_ms: 300.0,
            accent: 0.5,
            drive: 0.2,
            glide_ms: 60.0,
            legato: true,
            amp: Adsr {
                attack_ms: 2.0,
                decay_ms: 800.0,
                sustain: 0.8,
                release_ms: 80.0,
            },
            key: 0.3,
            velocity: 0.4,
            gain_db: -10.0,
        }
    }
}

impl BassSettings {
    /// wave, width, sub, osc 2, detune, noise, octave, cutoff, resonance, env, filter decay,
    /// accent, drive, glide, legato, attack, decay, sustain, release, key, velocity, gain.
    pub fn to_floats(&self) -> [f32; BASS_FLOATS] {
        [
            self.wave,
            self.width,
            self.sub,
            self.osc2,
            self.detune,
            self.noise,
            self.octave,
            self.cutoff,
            self.resonance,
            self.env,
            self.f_decay_ms,
            self.accent,
            self.drive,
            self.glide_ms,
            self.legato as u8 as f32,
            self.amp.attack_ms,
            self.amp.decay_ms,
            self.amp.sustain,
            self.amp.release_ms,
            self.key,
            self.velocity,
            self.gain_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> BassSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        BassSettings {
            wave: u(0),
            width: u(1),
            sub: u(2),
            osc2: u(3),
            detune: at(4).clamp(0.0, 50.0),
            noise: u(5),
            octave: at(6).round().clamp(-2.0, 1.0),
            cutoff: at(7).clamp(20.0, 20_000.0),
            resonance: u(8),
            env: u(9),
            f_decay_ms: at(10).clamp(10.0, 5000.0),
            accent: u(11),
            drive: u(12),
            glide_ms: at(13).clamp(0.0, 2000.0),
            legato: at(14) >= 0.5,
            amp: Adsr {
                attack_ms: at(15).clamp(0.5, 20_000.0),
                decay_ms: at(16).clamp(1.0, 20_000.0),
                sustain: u(17),
                release_ms: at(18).clamp(1.0, 20_000.0),
            },
            key: u(19),
            velocity: u(20),
            gain_db: at(21).clamp(-60.0, 12.0),
        }
    }
}

/// The ladder's state: four trapezoidal one-poles.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ladder {
    s: [f32; 4],
}

impl Ladder {
    /// One frame through the ladder of `g` (tan(pi fc / fs)) and feedback `k` (0..4: it rings
    /// on its own near 4), the input soft clipped.
    #[inline]
    pub fn tick(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let big_g = g / (1.0 + g);
        let inv = 1.0 / (1.0 + g);
        let s = [self.s[0] * inv, self.s[1] * inv, self.s[2] * inv, self.s[3] * inv];
        let g2 = big_g * big_g;
        let sigma = g2 * big_g * s[0] + g2 * s[1] + big_g * s[2] + s[3];
        let u = (x - k * sigma) / (1.0 + k * g2 * g2);
        let mut y = clip(u);
        for st in self.s.iter_mut() {
            let v = (y - *st) * big_g;
            let out = v + *st;
            *st = out + v;
            y = out;
        }
        y
    }

    pub fn tidy(&mut self) {
        for s in self.s.iter_mut() {
            if !s.is_finite() || s.abs() < 1e-20 {
                *s = 0.0;
            }
        }
    }
}

/// A rational soft clip (tanh-like, exact enough for |x| < 3).
#[inline]
pub fn clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

#[inline]
fn saw(p: f32, dt: f32) -> f32 {
    2.0 * p - 1.0 - poly_blep(p, dt)
}

/// The oscillator: a saw morphing (`wave`) into a pulse of width 0.5 - 0.4 `width`.
#[inline]
pub fn bass_wave(p: f32, dt: f32, wave: f32, width: f32) -> f32 {
    let w = 0.5 - 0.4 * width;
    let mut q = p + w;
    if q >= 1.0 {
        q -= 1.0;
    }
    let s = saw(p, dt);
    let pulse = s - saw(q, dt) + 2.0 * w - 1.0;
    s + wave * (pulse - s)
}

#[derive(Debug, Clone)]
pub struct Bass {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: BassSettings,
    rates: Rates,
    f_fall: f32,
    gain: f32,
    controls: Controls,
    noise: Noise,
    /// The held notes, oldest first.
    notes: [u8; HELD],
    held: usize,
    note: u8,
    pitch: f32,
    sliding: bool,
    level: f32,
    accent: f32,
    amp: Env,
    fenv: f32,
    phase: [f32; 3],
    ladder: Ladder,
}

impl Default for Bass {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Bass {
    /// One playing at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut b = Bass {
            fs,
            s: BassSettings::default(),
            rates: Rates::default(),
            f_fall: 0.0,
            gain: 0.0,
            controls: Controls::default(),
            noise: Noise(0xba55_0001),
            notes: [0; HELD],
            held: 0,
            note: 0,
            pitch: 0.0,
            sliding: false,
            level: 0.0,
            accent: 0.0,
            amp: Env::IDLE,
            fenv: 0.0,
            phase: [0.0; 3],
            ladder: Ladder::default(),
        };
        b.set(&BassSettings::default());
        b
    }
}

impl Bass {
    pub fn set(&mut self, s: &BassSettings) {
        self.s = *s;
        self.rates = Rates::at(&s.amp, self.fs);
        self.gain = crate::fx::db_to_gain(s.gain_db);
        self.f_fall = (-6.9 / (s.f_decay_ms * 0.001 * self.fs)).exp();
    }

    pub fn settings(&self) -> &BassSettings {
        &self.s
    }

    fn release(&mut self) {
        if self.amp.stage != Stage::Idle {
            self.amp.stage = Stage::Release;
        }
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        let overlapping = self.held > 0;
        // Into the held list (once), the newest last.
        self.remove(note);
        if self.held == HELD {
            self.notes.copy_within(1.., 0);
            self.held -= 1;
        }
        self.notes[self.held] = note;
        self.held += 1;
        let vel = velocity.clamp(0.0, 1.0);
        let sounding = self.amp.stage != Stage::Idle;
        let glide = self.s.glide_ms > 0.0 && sounding && (overlapping || !self.s.legato);
        self.sliding = glide;
        if !glide {
            self.pitch = note as f32;
        }
        self.note = note;
        // A slide (legato) keeps the envelopes going; a new note starts them.
        if !(overlapping && self.s.legato && sounding) {
            self.amp.stage = Stage::Attack;
            self.fenv = 1.0;
            self.accent = if vel >= ACCENT_AT { self.s.accent } else { 0.0 };
            self.level = (1.0 - self.s.velocity * (1.0 - vel * vel)) * (1.0 + 0.5 * self.accent);
        }
    }

    fn remove(&mut self, note: u8) {
        if let Some(i) = self.notes[..self.held].iter().position(|&n| n == note) {
            self.notes.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }

    pub fn note_off(&mut self, note: u8) {
        self.remove(note);
        if self.held > 0 {
            // Back to the note still held: slide to it.
            let top = self.notes[self.held - 1];
            if top != self.note {
                self.note = top;
                self.sliding = self.s.glide_ms > 0.0;
                if !self.sliding {
                    self.pitch = top as f32;
                }
            }
        } else if !self.controls.sustain {
            self.release();
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if self.amp.stage == Stage::Idle {
            return false;
        }
        let n = left.len().min(right.len());
        let s = self.s;
        let fs = self.fs;
        let bend = crate::dsp::bend_semitones(self.controls.bend, 0.0, 0.0);
        let glide = if self.sliding && s.glide_ms > 0.0 {
            1.0 - (-1.0 / (s.glide_ms * 0.001 * fs / 4.0)).exp()
        } else {
            1.0
        };
        let k = 4.0 * s.resonance * 0.98;
        let drive = 1.0 + 4.0 * s.drive;
        // The ladder loses level as it rings: made up a little.
        let makeup = (1.0 + 0.6 * k) / drive.sqrt();
        let mut i = 0;
        while i < n {
            let end = (i + STEP).min(n);
            let target = self.note as f32;
            let pitch = self.pitch + 12.0 * s.octave + bend;
            let f = crate::fx2::note_hz(pitch);
            let dt = (f / fs).min(0.45);
            let dt2 = (dt * (s.detune / 1200.0).exp2()).min(0.45);
            let key_oct = s.key * (self.note as f32 - 48.0) / 12.0;
            let reach = 6.0 * s.env * (1.0 + 1.5 * self.accent);
            let fc = (s.cutoff * (key_oct + reach * self.fenv).exp2()).clamp(20.0, 18_000.0);
            let g = (std::f32::consts::PI * fc / fs).tan();
            for j in i..end {
                self.pitch += glide * (target - self.pitch);
                let p = self.phase[0];
                let mut x = bass_wave(p, dt, s.wave, s.width);
                if s.osc2 > 0.0 {
                    x += s.osc2 * saw(self.phase[1], dt2);
                    self.phase[1] = (self.phase[1] + dt2).fract();
                }
                let q = self.phase[2];
                let hd = 0.5 * dt;
                let sq = if q < 0.5 { 1.0 } else { -1.0 };
                let q2 = if q >= 0.5 { q - 0.5 } else { q + 0.5 };
                x += s.sub * (sq + poly_blep(q, hd) - poly_blep(q2, hd));
                self.phase[2] = (q + hd).fract();
                if s.noise > 0.0 {
                    x += s.noise * self.noise.sample();
                }
                self.phase[0] = (p + dt).fract();
                let y = self.ladder.tick(0.5 * x * drive, g, k) * makeup;
                self.fenv *= self.f_fall;
                let e = self.amp.next(&self.rates) * self.level * self.gain;
                left[j] += y * e;
                right[j] += y * e;
            }
            i = end;
        }
        self.ladder.tidy();
        if self.fenv < 1e-6 {
            self.fenv = 0.0;
        }
        if self.amp.stage == Stage::Idle {
            self.ladder = Ladder::default();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(b: &mut Bass, frames: usize) -> Vec<f32> {
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (a, c) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            b.process(a, c);
        }
        l
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn level_at(x: &[f32], f: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let p = std::f64::consts::TAU * f as f64 * i as f64 / FS as f64;
            re += v as f64 * p.cos();
            im += v as f64 * p.sin();
        }
        ((re * re + im * im).sqrt() / x.len() as f64) as f32
    }

    #[test]
    fn settings_round_trip() {
        let s = BassSettings {
            legato: false,
            octave: -2.0,
            ..BassSettings::default()
        };
        assert_eq!(BassSettings::from_floats(&s.to_floats()), s);
        let wild = BassSettings::from_floats(&[f32::NAN; BASS_FLOATS]);
        assert_eq!((wild.cutoff, wild.f_decay_ms), (20.0, 10.0));
        let big = BassSettings::from_floats(&[1e9; BASS_FLOATS]);
        assert_eq!((big.octave, big.gain_db), (1.0, 12.0));
    }

    #[test]
    fn the_ladder_passes_lows_and_rings_at_its_cutoff() {
        let g = (std::f32::consts::PI * 1000.0 / FS).tan();
        let gain = |hz: f32, k: f32| {
            let mut l = Ladder::default();
            let mut m = 0.0f32;
            for i in 0..48_000 {
                let y = l.tick(0.1 * (std::f32::consts::TAU * hz * i as f32 / FS).sin(), g, k);
                if i > 24_000 {
                    m = m.max(y.abs());
                }
            }
            m / 0.1
        };
        assert!((gain(50.0, 0.0) - 1.0).abs() < 0.05);
        // 24 dB an octave: two octaves above, about -48 dB (the corner's own -12 dB besides).
        assert!(gain(4000.0, 0.0) < 0.01, "{}", gain(4000.0, 0.0));
        assert!(gain(1000.0, 3.6) > 2.0 * gain(1000.0, 0.0));
        assert!((0..100).all(|k| clip(k as f32 * 0.1).abs() <= 1.0));
        // The wave: saw at 0, a square at 1.
        assert!((bass_wave(0.25, 0.001, 0.0, 0.0) + 0.5).abs() < 1e-6);
        assert!((bass_wave(0.25, 0.001, 1.0, 0.0) + 1.0).abs() < 1e-5);
        assert!((bass_wave(0.75, 0.001, 1.0, 0.0) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn it_plays_one_note_at_a_time_and_slides() {
        let mut b = Bass::default();
        b.note_on(36, 0.7);
        let x = run(&mut b, 24_000);
        let f0 = crate::fx2::note_hz(24.0); // an octave down by default
        assert!(level_at(&x[4800..], f0) > 3.0 * level_at(&x[4800..], f0 * 1.37));
        // Overlapping: the second slides without starting again; let go, back to the first.
        b.note_on(43, 0.7);
        assert_eq!(b.note, 43);
        assert!(b.sliding && (b.pitch - 36.0).abs() < 1e-3);
        run(&mut b, 24_000);
        assert!((b.pitch - 43.0).abs() < 0.05);
        b.note_off(43);
        assert_eq!(b.note, 36);
        run(&mut b, 24_000);
        assert!((b.pitch - 36.0).abs() < 0.05);
        b.note_off(36);
        run(&mut b, 24_000);
        assert!(b.amp.stage == Stage::Idle);
    }

    #[test]
    fn accent_opens_and_lifts() {
        let hit = |vel: f32| {
            let mut b = Bass::default();
            b.set(&BassSettings {
                accent: 1.0,
                velocity: 0.0,
                env: 0.25,
                ..BassSettings::default()
            });
            b.note_on(36, vel);
            run(&mut b, 9600)
        };
        let plain = hit(90.0 / 127.0);
        let accented = hit(120.0 / 127.0);
        assert!(peak(&accented) > 1.2 * peak(&plain));
        let f0 = crate::fx2::note_hz(24.0);
        let bright = |x: &[f32]| level_at(&x[..2400], 30.0 * f0) / level_at(&x[..2400], f0);
        assert!(bright(&accented) > 1.5 * bright(&plain));
    }

    #[test]
    fn its_level_is_near_the_synths_and_stays_under_full_scale() {
        for chord in [[48u8, 55, 60, 64], [36, 43, 48, 52]] {
            let mut b = Bass::default();
            for p in chord {
                b.note_on(p, 100.0 / 127.0);
            }
            let x = run(&mut b, 24_000);
            assert!(peak(&x) < 1.0 && peak(&x) > 0.05, "{chord:?}: {}", peak(&x));
        }
        let mut b = Bass::default();
        b.set(&BassSettings {
            resonance: 1.0,
            drive: 1.0,
            env: 1.0,
            accent: 1.0,
            ..BassSettings::default()
        });
        b.note_on(24, 1.0);
        let x = run(&mut b, 48_000);
        assert!(x.iter().all(|v| v.is_finite()) && peak(&x) < 1.5, "{}", peak(&x));
    }
}
