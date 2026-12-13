//! Collision: a mallet and a noise exciter striking two resonators, coupled in parallel (both
//! struck, mixed) or in series (the first struck, the second driven by what the first sounds),
//! after Ableton Collision's structure as its public manual describes it (two resonators,
//! "1 > 2" or "1 + 2", mallet and noise exciters). Nothing is taken from Ableton beyond that.
//!
//! Each resonator is the modal bank of [`super::modal`] (after Mutable Instruments Rings, MIT,
//! see that file): any of its six bodies, its own tuning, decay, material, brightness, strike
//! position and stereo spread. The exciters are the Mallet's: a raised-cosine force pulse whose
//! length follows the mallet's stiffness and the velocity, and a filtered noise burst with its
//! own attack and decay. In series the second bank hears the first continuously, so it is driven
//! as the Modal Resonator effect drives its bank ([`Drive::Continuous`]).
//!
//! Every voice's two banks are fixed-size `Copy` structs made with the instrument, so nothing
//! allocates while it plays.

use ripple_device_sdk::{Field, Manifest};
use super::drum_synth::semis;
use super::modal::{bank_from, BankSettings, Drive, ModalBank, ModalKind};
use crate::chain::KindInfo;
use crate::fx2::Noise;
use crate::instrument::{Instrument, InstrumentInfo};
use crate::SAMPLE_RATE;

// ---- In the device registry ([`crate::kinds`]) ----

/// Its code (the page's `rl_instrument_kind` and `rl_synth3` kind; songs keep its name).
pub const CODE: u8 = 11;
/// Its parameters' holder's code ([`KindInfo::instrument_params`]): the page's `collision`
/// kind code.
pub const PARAMS: u16 = 107;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/collision.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 107,
    key: "collision",
    name: "Collision",
    role: crate::chain::Role::Params,
    about: "A mallet and a noise source strike two modelled resonators: a string, beam, marimba bar, membrane, plate or pipe. The two can sound side by side, or the first can drive the second. Good for mallets, bells and metallic percussion.",
    tags: &["instrument", "collision", "modal", "physical", "model", "mallet", "resonator", "marimba", "bell", "drum", "percussion"],
    fields: &[
        Field::choice("a.body", "Body", &["string", "beam", "marimba", "membrane", "plate", "pipe"], 1),
        Field::linear("a.inharmonicity", "1 inharmonicity", -1.0, 1.0, 0.0, "")
            .param("Collision 1 inharmonicity"),
        Field::linear("a.material", "1 material", 0.0, 1.0, 0.3, "%")
            .param("Collision 1 material"),
        Field::linear("a.brightness", "1 brightness", 0.0, 1.0, 0.6, "%")
            .param("Collision 1 brightness"),
        Field::linear("a.decay", "1 decay", 0.0, 1.0, 0.5, "%")
            .param("Collision 1 decay"),
        Field::linear("a.position", "1 position", 0.0, 1.0, 0.3, "%")
            .param("Collision 1 position"),
        Field::linear("a.spread", "1 spread", 0.0, 1.0, 0.4, "%")
            .param("Collision 1 spread"),
        Field::int("a.modes", "Modes", 4.0, 64.0, 32.0),
        Field::choice("b.body", "Body", &["string", "beam", "marimba", "membrane", "plate", "pipe"], 3),
        Field::linear("b.inharmonicity", "2 inharmonicity", -1.0, 1.0, 0.0, "")
            .param("Collision 2 inharmonicity"),
        Field::linear("b.material", "2 material", 0.0, 1.0, 0.5, "%")
            .param("Collision 2 material"),
        Field::linear("b.brightness", "2 brightness", 0.0, 1.0, 0.6, "%")
            .param("Collision 2 brightness"),
        Field::linear("b.decay", "2 decay", 0.0, 1.0, 0.35, "%")
            .param("Collision 2 decay"),
        Field::linear("b.position", "2 position", 0.0, 1.0, 0.2, "%")
            .param("Collision 2 position"),
        Field::linear("b.spread", "2 spread", 0.0, 1.0, 0.4, "%")
            .param("Collision 2 spread"),
        Field::int("b.modes", "Modes", 4.0, 64.0, 32.0),
        Field::linear("tuneA", "1 tune", -48.0, 48.0, 0.0, "st")
            .param("Collision 1 tune"),
        Field::linear("tuneB", "2 tune", -48.0, 48.0, 0.0, "st")
            .param("Collision 2 tune"),
        Field::choice("structure", "Structure", &["parallel", "series"], 0),
        Field::linear("mix", "Mix", 0.0, 1.0, 0.5, "%")
            .param("Collision mix"),
        Field::linear("mallet", "Mallet level", 0.0, 1.0, 1.0, "%")
            .param("Collision mallet level"),
        Field::linear("stiffness", "Stiffness", 0.0, 1.0, 0.5, "%")
            .param("Collision stiffness"),
        Field::linear("malletNoise", "Mallet noise", 0.0, 1.0, 0.1, "%")
            .param("Collision mallet noise"),
        Field::linear("noise", "Noise level", 0.0, 1.0, 0.0, "%")
            .param("Collision noise level"),
        Field::linear("noiseColor", "Noise color", 0.0, 1.0, 0.5, "%")
            .param("Collision noise color"),
        Field::linear("noiseAttack", "Noise attack", 0.0, 1.0, 0.1, "%")
            .param("Collision noise attack"),
        Field::linear("noiseDecay", "Noise decay", 0.0, 1.0, 0.3, "%")
            .param("Collision noise decay"),
        Field::linear("release", "Release", 0.0, 1.0, 0.6, "%")
            .param("Collision release"),
        Field::linear("tune", "Tune", -48.0, 48.0, 0.0, "st")
            .param("Collision tune"),
        Field::linear("gain", "Volume", -60.0, 12.0, -6.0, "dB")
            .param("Collision volume"),
    ],
    round_trip: Some(|v| CollisionSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::instrument_params(
    PARAMS,
    "collisionParams",
    CODE,
    COLLISION_FLOATS,
)
.manifest(&MANIFEST)
.bench(
    "Collision (marimba into a plate in series, 32 modes each, a hit every 1/16)",
    || {
        CollisionSettings {
            series: true,
            b: BankSettings {
                kind: ModalKind::Plate,
                ..BankSettings::default()
            },
            ..CollisionSettings::default()
        }
        .to_floats()
        .to_vec()
    },
)];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "collision",
    floats: COLLISION_FLOATS,
    make: |m| Box::new(Collision::at_rate(m.voices.min(VOICES), m.sample_rate)),
}];

impl Instrument for Collision {
    fn set(&mut self, v: &[f32]) {
        Collision::set(self, &CollisionSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Collision::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Collision::note_off(self, pitch);
    }
    fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        Collision::control(self, kind, number, value);
    }
    fn reset_controls(&mut self) {
        Collision::reset_controls(self);
    }
    fn release_all(&mut self) {
        Collision::release_all(self);
    }
    fn active(&self) -> bool {
        Collision::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Collision::process(self, left, right)
    }
}

const FS: f32 = SAMPLE_RATE as f32;
/// How many numbers [`CollisionSettings::from_floats`] reads.
pub const COLLISION_FLOATS: usize = 30;
/// Voices made by [`Collision::default`] (two banks of up to 64 modes each).
pub const VOICES: usize = 8;
/// Frames rendered at a time (the banks take up to 128).
const CHUNK: usize = 128;
/// The second bank's input in series: the first's sound brought to about a strike's level, so
/// series and parallel sound alike loud (`tests::series_and_parallel_are_alike_loud`).
pub const SERIES_DRIVE: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionSettings {
    /// The two resonators.
    pub a: BankSettings,
    pub b: BankSettings,
    /// Each one's tuning from the note, semitones (-48..48).
    pub tune_a: f32,
    pub tune_b: f32,
    /// Series (the first drives the second) or parallel (both struck).
    pub series: bool,
    /// How much of the second is heard, 0 (the first only) .. 1 (the second only).
    pub mix: f32,
    /// The mallet's level, its hardness and its noise, 0..1.
    pub mallet: f32,
    pub stiffness: f32,
    pub mallet_noise: f32,
    /// The noise exciter: level, colour (dark..bright), attack and decay, 0..1.
    pub noise: f32,
    pub noise_color: f32,
    pub noise_attack: f32,
    pub noise_decay: f32,
    /// How long it rings after the key is let go, 0..1 (1: as long as it would anyway).
    pub release: f32,
    /// Semitones, -48..48.
    pub tune: f32,
    pub gain_db: f32,
}

impl Default for CollisionSettings {
    fn default() -> Self {
        // A beam and a membrane, struck together: a mallet on a tuned drum.
        CollisionSettings {
            a: BankSettings {
                kind: ModalKind::Beam,
                ..BankSettings::default()
            },
            b: BankSettings {
                kind: ModalKind::Membrane,
                decay: 0.35,
                material: 0.5,
                position: 0.2,
                ..BankSettings::default()
            },
            tune_a: 0.0,
            tune_b: 0.0,
            series: false,
            mix: 0.5,
            mallet: 1.0,
            stiffness: 0.5,
            mallet_noise: 0.1,
            noise: 0.0,
            noise_color: 0.5,
            noise_attack: 0.1,
            noise_decay: 0.3,
            release: 0.6,
            tune: 0.0,
            gain_db: -6.0,
        }
    }
}

fn bank_floats(b: &BankSettings) -> [f32; 8] {
    [
        b.kind as u8 as f32,
        b.inharmonicity,
        b.material,
        b.brightness,
        b.decay,
        b.position,
        b.spread,
        b.modes as f32,
    ]
}

impl CollisionSettings {
    /// The first bank's eight numbers (kind, inharmonicity, material, brightness, decay,
    /// position, spread, modes), the second's, then tune A, tune B, structure (1 series), mix,
    /// mallet, stiffness, mallet noise, noise, noise colour, noise attack, noise decay,
    /// release, tune, gain (dB).
    pub fn to_floats(&self) -> [f32; COLLISION_FLOATS] {
        let mut v = [0.0; COLLISION_FLOATS];
        v[..8].copy_from_slice(&bank_floats(&self.a));
        v[8..16].copy_from_slice(&bank_floats(&self.b));
        v[16..].copy_from_slice(&[
            self.tune_a,
            self.tune_b,
            self.series as u8 as f32,
            self.mix,
            self.mallet,
            self.stiffness,
            self.mallet_noise,
            self.noise,
            self.noise_color,
            self.noise_attack,
            self.noise_decay,
            self.release,
            self.tune,
            self.gain_db,
        ]);
        v
    }

    pub fn from_floats(v: &[f32]) -> CollisionSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        CollisionSettings {
            a: bank_from(v, 0),
            b: bank_from(v, 8),
            tune_a: at(16).clamp(-48.0, 48.0),
            tune_b: at(17).clamp(-48.0, 48.0),
            series: at(18) >= 0.5,
            mix: u(19),
            mallet: u(20),
            stiffness: u(21),
            mallet_noise: u(22),
            noise: u(23),
            noise_color: u(24),
            noise_attack: u(25),
            noise_decay: u(26),
            release: u(27),
            tune: at(28).clamp(-48.0, 48.0),
            gain_db: at(29).clamp(-60.0, 12.0),
        }
    }

    /// The mallet's contact, frames, for a velocity 0..1: 0.1 ms (hard) to 8 ms (soft).
    pub fn contact(&self, velocity: f32) -> f32 {
        self.contact_at(velocity, FS)
    }

    /// [`CollisionSettings::contact`] at the sample rate `fs`.
    pub fn contact_at(&self, velocity: f32, fs: f32) -> f32 {
        let hard = (self.stiffness + 0.3 * velocity).clamp(0.0, 1.0);
        0.008 * (0.1f32 / 8.0).powf(hard) * fs
    }

    /// The share of a bank's full ring left after a key is let go.
    pub fn damped(&self, bank: &BankSettings) -> f32 {
        let left = 0.04 + 6.0 * self.release * self.release;
        (left / bank.t60()).min(1.0)
    }
}

/// The two banks' levels for a mix 0..1 (equal power: each -3 dB in the middle).
pub fn mix_gains(mix: f32) -> (f32, f32) {
    let m = mix.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
    (m.cos(), m.sin())
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    gate: bool,
    pedal: bool,
    age: u64,
    a: ModalBank,
    b: ModalBank,
    hit: f32,
    contact: f32,
    force: f32,
    env: f32,
    attack: bool,
    peak: f32,
    noise_lp: f32,
    lp: f32,
    played: u32,
    loud: f32,
}

impl Voice {
    fn idle() -> Voice {
        Voice {
            note: 0,
            gate: false,
            pedal: false,
            age: 0,
            a: ModalBank::default(),
            b: ModalBank::default(),
            hit: 0.0,
            contact: 0.0,
            force: 0.0,
            env: 0.0,
            attack: false,
            peak: 0.0,
            noise_lp: 0.0,
            lp: 0.0,
            played: 0,
            loud: 0.0,
        }
    }
}

/// The Collision instrument.
#[derive(Debug, Clone)]
pub struct Collision {
    s: CollisionSettings,
    gain: f32,
    voices: Box<[Voice]>,
    clock: u64,
    noise: Noise,
    controls: crate::synth::Controls,
    fs: f32,
}

impl Default for Collision {
    fn default() -> Self {
        Self::new(VOICES)
    }
}

impl Collision {
    pub fn new(voices: usize) -> Self {
        Self::at_rate(voices, FS)
    }

    /// A Collision with `voices` voices at the sample rate `fs`.
    pub fn at_rate(voices: usize, fs: f32) -> Self {
        let mut c = Collision {
            s: CollisionSettings::default(),
            gain: 0.0,
            voices: vec![Voice::idle(); voices.clamp(1, 16)].into_boxed_slice(),
            clock: 0,
            noise: Noise(0x2468_ace1),
            controls: crate::synth::Controls::default(),
            fs,
        };
        c.set(&CollisionSettings::default());
        c
    }

    pub fn settings(&self) -> &CollisionSettings {
        &self.s
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(|v| v.loud > 0.0)
    }

    /// New settings; ringing voices are retuned to them.
    pub fn set(&mut self, s: &CollisionSettings) {
        let was = self.s.series;
        self.s = *s;
        self.gain = crate::fx::db_to_gain(s.gain_db);
        for i in 0..self.voices.len() {
            if self.voices[i].loud > 0.0 {
                if was != s.series {
                    self.voices[i].b.clear();
                }
                self.retune(i);
            }
        }
    }

    /// A note's fundamental for a bank tuned `tune` semitones from it, with the pitch bend
    /// (two semitones), cycles per sample.
    fn f0(&self, note: u8, tune: f32) -> f32 {
        crate::fx2::note_hz(note as f32 + self.s.tune + tune + 2.0 * self.controls.bend) / self.fs
    }

    fn retune(&mut self, i: usize) {
        let s = self.s;
        let fs = self.fs;
        let note = self.voices[i].note;
        let (fa, fb) = (self.f0(note, s.tune_a), self.f0(note, s.tune_b));
        let v = &mut self.voices[i];
        let (da, db) = if v.gate {
            (1.0, 1.0)
        } else {
            (s.damped(&s.a), s.damped(&s.b))
        };
        v.a.tune_at(fa, &s.a, da, Drive::Strike, fs);
        let drive_b = if s.series {
            Drive::Continuous
        } else {
            Drive::Strike
        };
        v.b.tune_at(fb, &s.b, db, drive_b, fs);
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        // The same note again strikes the same bodies; else a free voice, else the oldest.
        let vs = &self.voices;
        let i = vs
            .iter()
            .position(|v| v.loud > 0.0 && v.note == note)
            .or_else(|| vs.iter().position(|v| v.loud <= 0.0))
            .unwrap_or_else(|| {
                (0..vs.len())
                    .min_by_key(|&i| (vs[i].gate, vs[i].age))
                    .unwrap_or(0)
            });
        self.clock += 1;
        let s = self.s;
        let vel = velocity.clamp(0.0, 1.0);
        if !(self.voices[i].loud > 0.0 && self.voices[i].note == note) {
            let (a, b) = (self.voices[i].a, self.voices[i].b);
            self.voices[i] = Voice::idle();
            self.voices[i].a = a;
            self.voices[i].b = b;
            self.voices[i].a.clear();
            self.voices[i].b.clear();
        }
        let v = &mut self.voices[i];
        v.note = note;
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.hit = 0.0;
        v.contact = s.contact_at(vel, self.fs).max(2.0);
        v.force = vel * vel * s.mallet;
        v.env = if s.noise_attack <= 0.0 { vel } else { 0.0 };
        v.attack = true;
        v.peak = vel;
        v.played = 0;
        v.loud = 1.0;
        self.retune(i);
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.controls.sustain;
        for i in 0..self.voices.len() {
            if self.voices[i].gate && self.voices[i].note == note {
                if held {
                    self.voices[i].pedal = true;
                } else {
                    self.voices[i].gate = false;
                    self.retune(i);
                }
            }
        }
    }

    /// Pitch bend (retunes what rings) and the sustain pedal (holds let-go notes).
    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        let bend = self.controls.bend;
        let lifted = self.controls.set(kind, number, value);
        for i in 0..self.voices.len() {
            let v = &mut self.voices[i];
            if lifted && v.gate && v.pedal {
                v.gate = false;
                v.pedal = false;
                self.retune(i);
            } else if self.controls.bend != bend && self.voices[i].loud > 0.0 {
                self.retune(i);
            }
        }
    }

    pub fn reset_controls(&mut self) {
        self.control(crate::EventKind::Bend, 0, 0.0);
        self.control(crate::EventKind::Cc, 64, 0.0);
    }

    pub fn release_all(&mut self) {
        for i in 0..self.voices.len() {
            if self.voices[i].gate {
                self.voices[i].gate = false;
                self.retune(i);
            }
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if !self.active() {
            return false;
        }
        let n = left.len().min(right.len());
        let s = self.s;
        let gain = self.gain;
        let (ga, gb) = mix_gains(s.mix);
        let pi = std::f32::consts::PI;
        let fs = self.fs;
        let color_a = ripple_dsp::smooth::one_pole_at(200.0 * semis(s.noise_color * 84.0), fs);
        let bright_a = ripple_dsp::smooth::one_pole_at(400.0 * semis(s.a.brightness * 72.0), fs);
        let rise = 1.0 / ((0.001 + 0.5 * s.noise_attack * s.noise_attack) * fs);
        let fall = (-1.0 / ((0.005 + 2.0 * s.noise_decay * s.noise_decay) * fs)).exp();
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CHUNK);
            for v in self.voices.iter_mut().filter(|v| v.loud > 0.0) {
                // The exciters.
                let mut ex = [0.0f32; CHUNK];
                for e in ex.iter_mut().take(len) {
                    let mut x = 0.0;
                    if v.hit < v.contact {
                        let f = 0.5 - 0.5 * (2.0 * pi * v.hit / v.contact).cos();
                        v.hit += 1.0;
                        x += f * v.force * (1.0 + s.mallet_noise * self.noise.sample());
                    }
                    if s.noise > 0.0 && (v.env > 1e-6 || v.attack) {
                        if v.attack && v.gate {
                            v.env += rise * v.peak;
                            if v.env >= v.peak {
                                v.env = v.peak;
                                v.attack = false;
                            }
                        } else {
                            v.attack = false;
                            v.env *= fall;
                        }
                        let w = self.noise.sample();
                        v.noise_lp += color_a * (w - v.noise_lp);
                        x += v.noise_lp * v.env * s.noise * 0.05;
                    }
                    v.lp += bright_a * (x - v.lp);
                    *e = v.lp;
                }
                for x in [&mut v.lp, &mut v.env, &mut v.noise_lp] {
                    if !x.is_finite() || x.abs() < 1e-15 {
                        *x = 0.0;
                    }
                }
                // The first resonator, then the second (struck too, or fed by the first).
                let (mut al, mut ar) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
                v.a.process(&ex[..len], &mut al[..len], &mut ar[..len]);
                let (mut bl, mut br) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
                if s.series {
                    let mut feed = [0.0f32; CHUNK];
                    for i in 0..len {
                        feed[i] = SERIES_DRIVE * (al[i] + ar[i]);
                    }
                    v.b.process(&feed[..len], &mut bl[..len], &mut br[..len]);
                } else {
                    v.b.process(&ex[..len], &mut bl[..len], &mut br[..len]);
                }
                let mut loud = 0.0f32;
                for i in 0..len {
                    let l = gain * (ga * al[i] + gb * bl[i]);
                    let r = gain * (ga * ar[i] + gb * br[i]);
                    left[start + i] += l;
                    right[start + i] += r;
                    loud = loud.max(l.abs()).max(r.abs());
                }
                v.played = v.played.saturating_add(len as u32);
                let exciting = v.hit < v.contact || v.env > 1e-5;
                if !loud.is_finite() || (!exciting && v.played > 2400 && loud < 1e-5) {
                    v.loud = 0.0;
                    v.gate = false;
                    v.a.clear();
                    v.b.clear();
                } else {
                    v.loud = loud.max(1e-9);
                }
            }
            start += len;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strike(c: &mut Collision, note: u8, frames: usize) -> (Vec<f32>, Vec<f32>) {
        c.note_on(note, 0.8);
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (a, b) in l.chunks_mut(100).zip(r.chunks_mut(100)) {
            c.process(a, b);
        }
        (l, r)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// The energy at `f` Hz.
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
        let s = CollisionSettings {
            series: true,
            tune_b: 7.0,
            mix: 0.3,
            noise: 0.4,
            ..CollisionSettings::default()
        };
        assert_eq!(CollisionSettings::from_floats(&s.to_floats()), s);
        let wild = CollisionSettings::from_floats(&[f32::NAN; COLLISION_FLOATS]);
        assert_eq!(wild.a.modes, 4);
        assert!(!wild.series);
        let big = CollisionSettings::from_floats(&[1e9; COLLISION_FLOATS]);
        assert_eq!((big.tune_a, big.gain_db, big.mix), (48.0, 12.0, 1.0));
    }

    #[test]
    fn the_mix_is_equal_power() {
        let (a, b) = mix_gains(0.5);
        assert!((a * a + b * b - 1.0).abs() < 1e-6 && (a - b).abs() < 1e-6);
        assert_eq!(mix_gains(0.0), (1.0, 0.0));
        let (a, b) = mix_gains(1.0);
        assert!(a.abs() < 1e-6 && (b - 1.0).abs() < 1e-6);
    }

    #[test]
    fn each_resonator_is_heard_at_its_own_tuning() {
        // A string resonator alone at the note's pitch; the second, a fifth up, alone.
        let string = BankSettings {
            kind: ModalKind::String,
            decay: 0.7,
            ..BankSettings::default()
        };
        let mut c = Collision::new(2);
        let base = CollisionSettings {
            a: string,
            b: string,
            tune_b: 7.0,
            ..CollisionSettings::default()
        };
        let f = crate::fx2::note_hz(60.0);
        let g = crate::fx2::note_hz(67.0);
        for (mix, want, other) in [(0.0, f, g), (1.0, g, f)] {
            c.set(&CollisionSettings { mix, ..base });
            let (l, _) = strike(&mut c, 60, 24_000);
            let tail = &l[4800..];
            assert!(
                level_at(tail, want) > 10.0 * level_at(tail, other),
                "mix {mix}: {} vs {}",
                level_at(tail, want),
                level_at(tail, other)
            );
            c.release_all();
            c = Collision::new(2);
        }
    }

    #[test]
    fn series_and_parallel_are_alike_loud() {
        let mut out = vec![];
        for series in [false, true] {
            let mut c = Collision::new(2);
            c.set(&CollisionSettings {
                series,
                ..CollisionSettings::default()
            });
            let (l, r) = strike(&mut c, 60, 48_000);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()));
            out.push(rms(&l).max(rms(&r)));
        }
        let ratio = out[1] / out[0];
        assert!((0.5..2.0).contains(&ratio), "series / parallel = {ratio}");
    }

    #[test]
    fn a_note_at_the_defaults_is_near_the_synths_level_and_chords_stay_under_full_scale() {
        let mut c = Collision::new(8);
        let (l, r) = strike(&mut c, 60, 48_000);
        let one = peak(&l).max(peak(&r));
        assert!((0.05..0.4).contains(&one), "{one}");
        for (chord, series) in [([48u8, 55, 60, 64], false), ([36, 43, 48, 52], false), ([36, 43, 48, 52], true)] {
            let mut c = Collision::new(8);
            c.set(&CollisionSettings {
                series,
                ..CollisionSettings::default()
            });
            for &p in &chord[1..] {
                c.note_on(p, 0.8);
            }
            let (l, r) = strike(&mut c, chord[0], 48_000);
            let all = peak(&l).max(peak(&r));
            assert!(all < 1.0, "{chord:?}: {all}");
        }
    }

    #[test]
    fn release_damps_and_voices_end() {
        let mut c = Collision::new(2);
        c.set(&CollisionSettings {
            release: 0.0,
            ..CollisionSettings::default()
        });
        strike(&mut c, 60, 2400);
        c.note_off(60);
        let mut l = vec![0.0; 48_000];
        let mut r = vec![0.0; 48_000];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            c.process(a, b);
        }
        assert!(!c.active(), "it rang out");
        // The noise exciter alone sustains while held.
        let mut c = Collision::new(2);
        c.set(&CollisionSettings {
            mallet: 0.0,
            noise: 1.0,
            noise_attack: 0.0,
            noise_decay: 1.0,
            ..CollisionSettings::default()
        });
        let (l, _) = strike(&mut c, 60, 48_000);
        assert!(rms(&l[36_000..]) > 1e-4, "{}", rms(&l[36_000..]));
    }
}
