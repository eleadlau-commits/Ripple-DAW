//! Electric: an electric piano as a physical model. A felt hammer strikes a tine fixed at one
//! end, which rings with a tone bar beside it; a damper stops it when the key comes up; a
//! magnetic pickup in front of the tine turns its motion into sound, unevenly (the "bark").
//!
//! The model, from published descriptions (no code copied; see THIRD_PARTY.md):
//! * the hammer is a raised-cosine force pulse, shorter (brighter) for a harder hammer and a
//!   harder blow (A. Stulov, "Hysteretic model of the grand piano hammer felt", JASA 97(4),
//!   1995, on felt stiffening with force; the half-cosine contact is the usual simplification);
//! * the tine and tone bar are modal resonators (J. O. Smith, *Physical Audio Signal
//!   Processing*, CCRMA 2010, "Modal representation"): the tine's fundamental, its first
//!   overtone at the clamped-free beam's ratio (1.875 and 4.694 the first roots of its
//!   frequency equation, so (4.694/1.875)² = 6.27; Fletcher and Rossing, *The Physics of
//!   Musical Instruments*, ch. 2), which dies fast, and the tone bar, tuned to the fundamental
//!   and slightly off it so the two beat, ringing long;
//! * the pickup's flux falls off with the tine's distance and the tine sits off its centre, so
//!   the output is an asymmetric saturating function of the displacement, harder the closer
//!   the tine (M. Shear, "Electric piano modelling", MSc thesis, UC Santa Barbara 2011;
//!   F. Pfeifle and R. Bader, "Real-time finite-difference physical models of musical
//!   instruments on a FPGA", DAFx-12, describe the Rhodes pickup this way).

use crate::corpus::resonator_at;
use crate::drift::pick_voice;
use crate::fx2::{note_hz, Noise};
use crate::synth::Controls;
use crate::SAMPLE_RATE;
use ripple_device_sdk::{Field, Manifest};
use ripple_dsp::smooth::one_pole_at;

const FS: f32 = SAMPLE_RATE as f32;
/// How many numbers [`ElectricSettings::from_floats`] reads.
pub const ELECTRIC_FLOATS: usize = 12;
/// The tine's first overtone over its fundamental (a clamped-free beam).
pub const TINE_OVERTONE: f32 = 6.267;
/// The modes per voice: fundamental, overtone, tone bar.
const MODES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElectricSettings {
    /// The hammer's hardness, 0..1 (soft felt to hard).
    pub stiffness: f32,
    /// How much harder a harder blow hits (velocity's reach), 0..1.
    pub force: f32,
    /// The hammer's knock, 0..1.
    pub noise: f32,
    /// How long the tine rings, 0..1; its overtone's level, 0..1.
    pub decay: f32,
    pub color: f32,
    /// The tone bar's level and how long it rings, 0..1.
    pub bar: f32,
    pub bar_decay: f32,
    /// How fast the damper stops it, 0..1; its thump, 0..1.
    pub damper: f32,
    pub damper_noise: f32,
    /// Where the tine sits before the pickup, -1..1 (0: centred, even harmonics vanish).
    pub symmetry: f32,
    /// How close the pickup is, 0..1 (closer barks more).
    pub distance: f32,
    pub gain_db: f32,
}

impl Default for ElectricSettings {
    fn default() -> Self {
        Self {
            stiffness: 0.4,
            force: 0.6,
            noise: 0.2,
            decay: 0.5,
            color: 0.4,
            bar: 0.5,
            bar_decay: 0.6,
            damper: 0.5,
            damper_noise: 0.2,
            symmetry: 0.35,
            distance: 0.4,
            gain_db: -6.0,
        }
    }
}

impl ElectricSettings {
    /// stiffness, force, noise, decay, color, bar, bar decay, damper, damper noise, symmetry,
    /// distance, gain (dB).
    pub fn to_floats(&self) -> [f32; ELECTRIC_FLOATS] {
        [
            self.stiffness,
            self.force,
            self.noise,
            self.decay,
            self.color,
            self.bar,
            self.bar_decay,
            self.damper,
            self.damper_noise,
            self.symmetry,
            self.distance,
            self.gain_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> ElectricSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        ElectricSettings {
            stiffness: u(0),
            force: u(1),
            noise: u(2),
            decay: u(3),
            color: u(4),
            bar: u(5),
            bar_decay: u(6),
            damper: u(7),
            damper_noise: u(8),
            symmetry: at(9).clamp(-1.0, 1.0),
            distance: u(10),
            gain_db: at(11).clamp(-60.0, 12.0),
        }
    }

    /// The tine's fundamental T60 for a note, seconds: longer low down, shorter up high.
    pub fn t60(&self, note: f32) -> f32 {
        (0.6 + 9.4 * self.decay) * (-(note - 48.0) / 24.0).exp2()
    }

    /// The hammer's contact, frames, for a velocity 0..1: 0.4 ms (hard, loud) to 5 ms.
    pub fn contact(&self, velocity: f32) -> f32 {
        self.contact_at(velocity, FS)
    }

    /// [`ElectricSettings::contact`] at the sample rate `fs`.
    pub fn contact_at(&self, velocity: f32, fs: f32) -> f32 {
        let hard = (self.stiffness + 0.6 * self.force * velocity).clamp(0.0, 1.0);
        (0.005 * (0.4f32 / 5.0).powf(hard)) * fs
    }
}

/// The pickup: the tine's displacement `x` as heard, an asymmetric saturation around its rest
/// point `off` with hardness `a`, scaled so a small motion passes at unity.
#[inline]
pub fn pickup(x: f32, off: f32, a: f32) -> f32 {
    let h = |u: f32| u / (1.0 + a * u.abs());
    let slope = 1.0 / ((1.0 + a * off.abs()) * (1.0 + a * off.abs()));
    (h(x + off) - h(off)) / slope
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    gate: bool,
    pedal: bool,
    age: u64,
    /// Per mode: recursion coefficients, input gain, state.
    c1: [f32; MODES],
    c2: [f32; MODES],
    b: [f32; MODES],
    y1: [f32; MODES],
    y2: [f32; MODES],
    /// The hammer's pulse: frames into it, its length, its force.
    hit: f32,
    contact: f32,
    force: f32,
    /// Knock and thump bursts: level left, decaying.
    knock: f32,
    thump: f32,
    tone: f32,
    /// Rings on this many more frames at least (a voice is let go once quiet).
    quiet: u32,
    level: f32,
}

impl Voice {
    const IDLE: Voice = Voice {
        note: 0,
        gate: false,
        pedal: false,
        age: 0,
        c1: [0.0; MODES],
        c2: [0.0; MODES],
        b: [0.0; MODES],
        y1: [0.0; MODES],
        y2: [0.0; MODES],
        hit: 0.0,
        contact: 0.0,
        force: 0.0,
        knock: 0.0,
        thump: 0.0,
        tone: 0.0,
        quiet: 0,
        level: 0.0,
    };

    fn active(&self) -> bool {
        self.level > 0.0
    }
}

#[derive(Debug, Clone)]
pub struct Electric {
    s: ElectricSettings,
    gain: f32,
    voices: Box<[Voice]>,
    clock: u64,
    controls: Controls,
    noise: Noise,
    fs: f32,
}

impl Default for Electric {
    fn default() -> Self {
        Self::new(16)
    }
}

impl Electric {
    pub fn new(voices: usize) -> Self {
        Self::at_rate(voices, FS)
    }

    /// [`Electric::new`] at the sample rate `fs`.
    pub fn at_rate(voices: usize, fs: f32) -> Self {
        let mut e = Self {
            s: ElectricSettings::default(),
            gain: 0.0,
            voices: vec![Voice::IDLE; voices.max(1)].into_boxed_slice(),
            clock: 0,
            controls: Controls::default(),
            noise: Noise(0x6c07_8965),
            fs,
        };
        e.set(&ElectricSettings::default());
        e
    }

    pub fn set(&mut self, s: &ElectricSettings) {
        self.s = *s;
        self.gain = crate::fx::db_to_gain(s.gain_db);
    }

    pub fn settings(&self) -> &ElectricSettings {
        &self.s
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    /// The modes' coefficients for a note, ringing (`damped` false) or being stopped.
    fn tune(s: &ElectricSettings, v: &mut Voice, damped: bool, fs: f32) {
        let note = v.note as f32;
        let f0 = note_hz(note);
        let t = s.t60(note);
        let stop = 0.02 + 0.5 * (1.0 - s.damper);
        let freqs = [f0, f0 * TINE_OVERTONE, f0 * 1.0015];
        let t60s = [t, (t * 0.08).min(0.4), t * (0.5 + 1.5 * s.bar_decay)];
        let levels = [1.0, s.color * 0.5, s.bar * 0.6];
        for k in 0..MODES {
            if freqs[k] > 0.45 * fs {
                v.b[k] = 0.0;
                v.c1[k] = 0.0;
                v.c2[k] = 0.0;
                continue;
            }
            let t60 = if damped { t60s[k].min(stop) } else { t60s[k] };
            let (c1, c2, g) = resonator_at(freqs[k], t60, fs);
            v.c1[k] = c1;
            v.c2[k] = c2;
            if !damped {
                // Excited by force, not noise: gain for a pulse, not the noise normalisation.
                v.b[k] =
                    levels[k] * g / (std::f32::consts::TAU * freqs[k] / fs).sin().max(1e-4) * 0.02;
            }
        }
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
            |i| vs[i].level,
            |i| vs[i].age,
        );
        self.clock += 1;
        let s = self.s;
        let vel = velocity.clamp(0.0, 1.0);
        let v = &mut self.voices[i];
        let keep = v.active() && v.note == note;
        if !keep {
            *v = Voice::IDLE;
        }
        v.note = note;
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        Self::tune(&s, v, false, self.fs);
        v.hit = 0.0;
        v.contact = s.contact_at(vel, self.fs).max(2.0);
        v.force = vel.powf(1.0 + s.force);
        v.knock = s.noise * v.force;
        v.level = 1.0;
        v.quiet = (0.05 * self.fs) as u32;
    }

    fn release(s: &ElectricSettings, v: &mut Voice, fs: f32) {
        v.gate = false;
        v.pedal = false;
        Self::tune(s, v, true, fs);
        v.thump = s.damper_noise * 0.3;
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.controls.sustain;
        let s = self.s;
        for v in self.voices.iter_mut() {
            if v.gate && v.note == note {
                if held {
                    v.pedal = true;
                } else {
                    Self::release(&s, v, self.fs);
                }
            }
        }
    }

    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        if self.controls.set(kind, number, value) {
            let s = self.s;
            for v in self.voices.iter_mut().filter(|v| v.gate && v.pedal) {
                Self::release(&s, v, self.fs);
            }
        }
    }

    pub fn reset_controls(&mut self) {
        self.control(crate::EventKind::Cc, 121, 0.0);
    }

    pub fn release_all(&mut self) {
        let s = self.s;
        for v in self.voices.iter_mut().filter(|v| v.active() && v.gate) {
            Self::release(&s, v, self.fs);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let fs = self.fs;
        if !self.active() {
            return false;
        }
        let s = self.s;
        let a = 0.3 + 4.0 * s.distance;
        let off = 0.6 * s.symmetry;
        let knock_pole = (-1.0 / (0.004 * fs)).exp();
        let thump_pole = (-1.0 / (0.02 * fs)).exp();
        let tone_a = one_pole_at(1200.0, fs);
        let n = left.len().min(right.len());
        let pi = std::f32::consts::PI;
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            let mut loud = 0.0f32;
            for i in 0..n {
                // The hammer's force while it touches the tine.
                let x = if v.hit < v.contact {
                    let f = 0.5 - 0.5 * (2.0 * pi * v.hit / v.contact).cos();
                    v.hit += 1.0;
                    f * v.force
                } else {
                    0.0
                };
                let mut d = 0.0;
                for k in 0..MODES {
                    let y = v.c1[k] * v.y1[k] - v.c2[k] * v.y2[k] + v.b[k] * x;
                    v.y2[k] = v.y1[k];
                    v.y1[k] = y;
                    d += y;
                }
                let mut out = pickup(d, off, a);
                if v.knock > 1e-5 || v.thump > 1e-5 {
                    let w = self.noise.sample();
                    v.tone += tone_a * (w - v.tone);
                    // The knock is bright (what the low-pass leaves out), the thump dull.
                    out += (w - v.tone) * v.knock + v.tone * v.thump;
                    v.knock *= knock_pole;
                    v.thump *= thump_pole;
                }
                let o = out * self.gain;
                left[i] += o;
                right[i] += o;
                loud = loud.max(o.abs());
            }
            for y in v.y1.iter_mut().chain(v.y2.iter_mut()) {
                if !y.is_finite() || y.abs() < 1e-20 {
                    *y = 0.0;
                }
            }
            if !v.tone.is_finite() {
                v.tone = 0.0;
            }
            v.quiet = v.quiet.saturating_sub(n as u32);
            if v.quiet == 0 && loud < 1e-5 && v.knock < 1e-5 {
                *v = Voice::IDLE;
            }
        }
        true
    }
}

// ---- In the device registry ----

/// Its parameters' holder's code ([`crate::chain::KindInfo::instrument_params`]): the page's
/// `electric` kind code.
pub const PARAMS: u16 = 103;
/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/electric.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 103,
    key: "electric",
    name: "Electric",
    role: crate::chain::Role::Params,
    about: "A modelled electric piano. A hammer strikes a tine beside a tone bar, and a pickup hears them, as in the real instrument. Stiffness and Force shape the hammer, the pickup’s symmetry and distance shape its tone, and the damper sets how notes stop.",
    tags: &["instrument", "electric", "piano", "tines", "physical", "model"],
    fields: &[
        Field::linear("stiffness", "Hammer stiffness", 0.0, 1.0, 0.4, "%")
            .param("Electric hammer stiffness"),
        Field::linear("force", "Hammer force", 0.0, 1.0, 0.6, "%")
            .param("Electric hammer force"),
        Field::linear("noise", "Hammer noise", 0.0, 1.0, 0.2, "%")
            .param("Electric hammer noise"),
        Field::linear("decay", "Tine decay", 0.0, 1.0, 0.5, "%")
            .param("Electric tine decay"),
        Field::linear("color", "Tine color", 0.0, 1.0, 0.4, "%")
            .param("Electric tine color"),
        Field::linear("bar", "Tone bar", 0.0, 1.0, 0.5, "%")
            .param("Electric tone bar"),
        Field::linear("barDecay", "Tone bar decay", 0.0, 1.0, 0.6, "%")
            .param("Electric tone bar decay"),
        Field::linear("damper", "Damper", 0.0, 1.0, 0.5, "%")
            .param("Electric damper"),
        Field::linear("damperNoise", "Damper noise", 0.0, 1.0, 0.2, "%")
            .param("Electric damper noise"),
        Field::linear("symmetry", "Pickup symmetry", -1.0, 1.0, 0.35, "")
            .param("Electric pickup symmetry"),
        Field::linear("distance", "Pickup distance", 0.0, 1.0, 0.4, "%")
            .param("Electric pickup distance"),
        Field::linear("gain", "Volume", -60.0, 12.0, -6.0, "dB")
            .param("Electric volume"),
    ],
    round_trip: Some(|v| ElectricSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[crate::chain::KindInfo] =
    &[
        crate::chain::KindInfo::instrument_params(PARAMS, "electricParams", 7, ELECTRIC_FLOATS)
            .manifest(&MANIFEST),
    ];

/// The Electric as a registered instrument ([`crate::kinds`]): code 7 (the page's
/// `rl_instrument_kind` and `rl_synth3` kind), named "electric".
pub const INSTRUMENTS: &[crate::instrument::InstrumentInfo] =
    &[crate::instrument::InstrumentInfo {
        manifest: Some(&MANIFEST),
        code: 7,
        name: "electric",
        floats: ELECTRIC_FLOATS,
        make: |m| Box::new(Electric::at_rate(m.voices, m.sample_rate)),
    }];

impl crate::instrument::Instrument for Electric {
    fn set(&mut self, v: &[f32]) {
        Electric::set(self, &ElectricSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Electric::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Electric::note_off(self, pitch);
    }
    fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        Electric::control(self, kind, number, value);
    }
    fn reset_controls(&mut self) {
        Electric::reset_controls(self);
    }
    fn release_all(&mut self) {
        Electric::release_all(self);
    }
    fn active(&self) -> bool {
        Electric::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Electric::process(self, left, right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(e: &mut Electric, frames: usize) -> Vec<f32> {
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            e.process(bl, br);
        }
        l
    }

    fn level_at(x: &[f32], freq: f32) -> f32 {
        let n = x.len() as f32;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
            let p = std::f64::consts::TAU * freq as f64 * i as f64 / FS as f64;
            re += (v * w) as f64 * p.cos();
            im += (v * w) as f64 * p.sin();
        }
        ((re * re + im * im).sqrt() / n as f64) as f32
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let s = ElectricSettings {
            symmetry: -0.5,
            ..Default::default()
        };
        assert_eq!(ElectricSettings::from_floats(&s.to_floats()), s);
    }

    #[test]
    fn the_pickup_passes_small_motion_and_barks_on_large() {
        assert!((pickup(0.001, 0.3, 2.0) / 0.001 - 1.0).abs() < 0.01);
        // Asymmetric: pushed and pulled come out different.
        assert!((pickup(0.5, 0.3, 2.0) + pickup(-0.5, 0.3, 2.0)).abs() > 0.05);
        assert!((pickup(0.5, 0.0, 2.0) + pickup(-0.5, 0.0, 2.0)).abs() < 1e-6);
    }

    #[test]
    fn a_key_rings_at_its_pitch_and_the_damper_stops_it() {
        let mut e = Electric::new(4);
        e.note_on(57, 0.8); // A3
        let x = play(&mut e, 24_000);
        let p = peak(&x);
        assert!(p > 0.05 && p < 2.0, "{p}");
        let f = &x[2400..];
        assert!(level_at(f, 220.0) > 10.0 * level_at(f, 300.0));
        // Held, it rings on; let go, it stops within a second.
        let held = peak(&play(&mut e, 4800));
        e.note_off(57);
        play(&mut e, 48_000);
        assert!(!e.active(), "the damper stopped it (held peak {held})");
    }

    #[test]
    fn harder_blows_are_brighter() {
        let bright = |vel: f32| {
            let mut e = Electric::new(2);
            e.set(&ElectricSettings {
                noise: 0.0,
                ..Default::default()
            });
            e.note_on(48, vel);
            let x = play(&mut e, 12_000);
            let f0 = note_hz(48.0);
            // The second harmonic (the pickup's bark) against the fundamental.
            level_at(&x[1200..], 2.0 * f0) / level_at(&x[1200..], f0)
        };
        assert!(
            bright(1.0) > 1.5 * bright(0.2),
            "{} {}",
            bright(1.0),
            bright(0.2)
        );
    }

    #[test]
    fn every_key_stays_finite() {
        let mut e = Electric::new(16);
        e.set(&ElectricSettings {
            stiffness: 1.0,
            force: 1.0,
            distance: 1.0,
            symmetry: 1.0,
            ..Default::default()
        });
        for note in (0..128).step_by(9) {
            e.note_on(note, 1.0);
        }
        let x = play(&mut e, 9600);
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 16.0));
    }
}
