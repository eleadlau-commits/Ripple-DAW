//! Meld: two macro oscillators, each one of five engines with two macro knobs, mixed into a
//! resonant low pass with its own envelope, after Live 12's Meld as Ableton's manual describes it
//! (two "macro oscillators" whose engines each have two macro controls). Nothing is taken from
//! Ableton beyond that public description; the macro-oscillator idea is Mutable Instruments
//! Plaits' (MIT; github.com/pichenettes/eurorack), whose code is not used here.
//!
//! The engines:
//! * **analog**: a band-limited saw morphing into a pulse (macro 1) of a width (macro 2), with
//!   polyBLEP corrections at every jump (V. Välimäki and A. Huovilainen, "Antialiasing
//!   oscillators in subtractive synthesis", IEEE Signal Processing Magazine 24(2), 2007;
//!   [`crate::drift::poly_blep`]);
//! * **fm**: a sine phase-modulated by a second at a ratio (macro 1) and depth (macro 2)
//!   (J. Chowning, "The synthesis of complex audio spectra by means of frequency modulation",
//!   JAES 21(7), 1973);
//! * **fold**: a sine driven (macro 1) and offset (macro 2) through a sine wavefolder;
//! * **harmonic**: eight partials whose tilt (macro 1) and even partials' level (macro 2) shape
//!   the spectrum;
//! * **noise**: white noise through a band pass at the note's pitch, its spread (macro 1) and
//!   resonance (macro 2).
//!
//! The filter is the zero-delay-feedback state-variable filter of [`crate::effects`] (Andrew
//! Simper's). Every voice is a fixed-size struct made with the instrument: nothing allocates
//! while it plays.

use crate::chain::KindInfo;
use crate::drift::{pick_voice, poly_blep};
use crate::effects::{svf_g, svf_k, FilterKind, Svf, SvfCoefs};
use crate::fx2::Noise;
use crate::instrument::{Instrument, InstrumentInfo};
use crate::synth::{Adsr, Controls, Env, Rates, Stage};
use crate::SAMPLE_RATE;

// ---- In the device registry ([`crate::kinds`]) ----

/// Its code (the page's `rl_instrument_kind` and `rl_synth3` kind; songs keep its name).
pub const CODE: u8 = 14;
/// Its parameters' holder's code ([`KindInfo::instrument_params`]): the page's `meld` kind code.
pub const PARAMS: u16 = 108;

pub const KINDS: &[KindInfo] = &[KindInfo::instrument_params(
    PARAMS,
    "meldParams",
    CODE,
    MELD_FLOATS,
)
.bench(
    "Meld (FM into harmonic, filter envelope, a hit every 1/16)",
    || {
        let mut s = MeldSettings::default();
        s.osc[0].engine = Engine::Fm;
        s.osc[1].engine = Engine::Harmonic;
        s.to_floats().to_vec()
    },
)];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    code: CODE,
    name: "meld",
    floats: MELD_FLOATS,
    make: |voices| Box::new(Meld::new(voices.min(VOICES))),
}];

impl Instrument for Meld {
    fn set(&mut self, v: &[f32]) {
        Meld::set(self, &MeldSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Meld::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Meld::note_off(self, pitch);
    }
    fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        Meld::control(self, kind, number, value);
    }
    fn reset_controls(&mut self) {
        Meld::reset_controls(self);
    }
    fn release_all(&mut self) {
        Meld::release_all(self);
    }
    fn active(&self) -> bool {
        Meld::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Meld::process(self, left, right)
    }
}

const FS: f32 = SAMPLE_RATE as f32;
/// How many numbers [`MeldSettings::from_floats`] reads.
pub const MELD_FLOATS: usize = 24;
/// Voices made by [`Meld::default`].
pub const VOICES: usize = 8;
/// Frames between filter retunes.
const STEP: usize = 16;
/// The harmonic engine's partials.
const PARTIALS: usize = 8;

/// An oscillator's engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Engine {
    #[default]
    Analog,
    Fm,
    Fold,
    Harmonic,
    Noise,
}

impl Engine {
    pub const ALL: [Engine; 5] = [
        Engine::Analog,
        Engine::Fm,
        Engine::Fold,
        Engine::Harmonic,
        Engine::Noise,
    ];
    pub fn from_index(i: usize) -> Engine {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

/// One macro oscillator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Osc {
    pub engine: Engine,
    /// The engine's two macro knobs, 0..1.
    pub macro1: f32,
    pub macro2: f32,
    /// Semitones (-24..24) and cents (-100..100) from the note.
    pub tune: f32,
    pub fine: f32,
    pub level: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeldSettings {
    pub osc: [Osc; 2],
    /// The low pass: cutoff Hz (20..20,000), resonance 0..1, its envelope's reach in octaves
    /// (-8..8), how far it follows the key 0..1.
    pub cutoff: f32,
    pub resonance: f32,
    pub filter_env: f32,
    pub key: f32,
    pub amp: Adsr,
    /// The filter envelope's attack and decay, ms.
    pub f_attack_ms: f32,
    pub f_decay_ms: f32,
    /// How much velocity sets the level, 0..1.
    pub velocity: f32,
    pub gain_db: f32,
}

impl Default for MeldSettings {
    fn default() -> Self {
        MeldSettings {
            osc: [
                Osc {
                    engine: Engine::Analog,
                    macro1: 0.3,
                    macro2: 0.5,
                    tune: 0.0,
                    fine: 0.0,
                    level: 0.8,
                },
                Osc {
                    engine: Engine::Harmonic,
                    macro1: 0.5,
                    macro2: 0.3,
                    tune: 12.0,
                    fine: 4.0,
                    level: 0.4,
                },
            ],
            cutoff: 2500.0,
            resonance: 0.2,
            filter_env: 2.0,
            key: 0.5,
            amp: Adsr {
                attack_ms: 5.0,
                decay_ms: 400.0,
                sustain: 0.7,
                release_ms: 400.0,
            },
            f_attack_ms: 2.0,
            f_decay_ms: 400.0,
            velocity: 0.5,
            gain_db: -12.0,
        }
    }
}

impl MeldSettings {
    /// Per oscillator: engine, macro 1, macro 2, tune (st), fine (ct), level; then cutoff,
    /// resonance, filter envelope (oct), key, attack, decay (ms), sustain, release (ms), filter
    /// attack, filter decay (ms), velocity, gain (dB).
    pub fn to_floats(&self) -> [f32; MELD_FLOATS] {
        let mut v = [0.0; MELD_FLOATS];
        for (k, o) in self.osc.iter().enumerate() {
            v[k * 6..k * 6 + 6].copy_from_slice(&[
                o.engine as u8 as f32,
                o.macro1,
                o.macro2,
                o.tune,
                o.fine,
                o.level,
            ]);
        }
        v[12..].copy_from_slice(&[
            self.cutoff,
            self.resonance,
            self.filter_env,
            self.key,
            self.amp.attack_ms,
            self.amp.decay_ms,
            self.amp.sustain,
            self.amp.release_ms,
            self.f_attack_ms,
            self.f_decay_ms,
            self.velocity,
            self.gain_db,
        ]);
        v
    }

    pub fn from_floats(v: &[f32]) -> MeldSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        let osc = |b: usize| Osc {
            engine: Engine::from_index(at(b).round().max(0.0) as usize),
            macro1: u(b + 1),
            macro2: u(b + 2),
            tune: at(b + 3).clamp(-24.0, 24.0),
            fine: at(b + 4).clamp(-100.0, 100.0),
            level: u(b + 5),
        };
        MeldSettings {
            osc: [osc(0), osc(6)],
            cutoff: at(12).clamp(20.0, 20_000.0),
            resonance: u(13),
            filter_env: at(14).clamp(-8.0, 8.0),
            key: u(15),
            amp: Adsr {
                attack_ms: at(16).clamp(0.1, 20_000.0),
                decay_ms: at(17).clamp(1.0, 20_000.0),
                sustain: u(18),
                release_ms: at(19).clamp(1.0, 20_000.0),
            },
            f_attack_ms: at(20).clamp(0.1, 20_000.0),
            f_decay_ms: at(21).clamp(1.0, 20_000.0),
            velocity: u(22),
            gain_db: at(23).clamp(-60.0, 12.0),
        }
    }
}

// ---- The engines' arithmetic (pure) ----

/// sin(2 pi x) for x in turns, to about 0.1% (a parabola, then its square-law correction).
#[inline]
pub fn sin_turns(x: f32) -> f32 {
    let t = x - (x + 0.5).floor(); // -0.5..0.5
    let z = 2.0 * t; // -1..1: sin(pi z)
    let y = 4.0 * z * (1.0 - z.abs());
    0.225 * (y * y.abs() - y) + y
}

/// A band-limited saw at phase `p` (0..1) stepping `dt` a frame, -1..1.
#[inline]
fn saw(p: f32, dt: f32) -> f32 {
    2.0 * p - 1.0 - poly_blep(p, dt)
}

/// The analog engine: a saw (macro 1 at 0) morphing into a pulse (at 1) whose width macro 2
/// sets (0: 50%, 1: 5%).
#[inline]
pub fn analog(p: f32, dt: f32, m1: f32, m2: f32) -> f32 {
    let w = 0.5 - 0.45 * m2;
    let mut q = p + w;
    if q >= 1.0 {
        q -= 1.0;
    }
    let s = saw(p, dt);
    let pulse = 0.5 * (s - saw(q, dt));
    s + m1 * (pulse - s)
}

/// The fm engine's modulator ratio for macro 1 (0.5 .. 8, in half steps) and its depth for
/// macro 2 (0 .. 5 radians).
pub fn fm_ratio(m1: f32) -> f32 {
    (0.5 + 15.0 * m1).round() * 0.5
}

/// The fold engine: a sine driven by macro 1 (1x..9x) with an offset of macro 2, folded back
/// by a sine.
#[inline]
pub fn fold(p: f32, m1: f32, m2: f32) -> f32 {
    let x = sin_turns(p) * (1.0 + 8.0 * m1) + 2.0 * m2;
    sin_turns(0.25 * x)
}

/// The harmonic engine's partial levels: falling 1/k^(2 - 2 macro1) (macro 1 brightens), the
/// even ones scaled by 1 - macro 2; summing to one.
pub fn harmonic_levels(m1: f32, m2: f32) -> [f32; PARTIALS] {
    let mut a = [0.0; PARTIALS];
    let tilt = 2.0 - 2.0 * m1;
    for (k, x) in a.iter_mut().enumerate() {
        let n = (k + 1) as f32;
        *x = n.powf(-tilt) * if k % 2 == 1 { 1.0 - m2 } else { 1.0 };
    }
    let sum: f32 = a.iter().sum();
    for x in a.iter_mut() {
        *x /= sum.max(1e-6);
    }
    a
}

/// The harmonic engine at phase `p`: the partials `a` (each below Nyquist), by the recurrence
/// sin((n + 1) x) = 2 cos x sin(n x) - sin((n - 1) x), so one sine and one cosine a frame.
#[inline]
pub fn harmonic(a: &[f32; PARTIALS], p: f32, dt: f32) -> f32 {
    let s1 = sin_turns(p);
    let c2 = 2.0 * sin_turns(p + 0.25);
    let (mut prev, mut cur) = (0.0, s1);
    let mut y = 0.0;
    for (h, &l) in a.iter().enumerate() {
        if (h + 1) as f32 * dt >= 0.45 {
            break;
        }
        y += l * cur;
        let next = c2 * cur - prev;
        prev = cur;
        cur = next;
    }
    y
}

// ---- The instrument ----

#[derive(Debug, Clone, Copy, Default)]
struct OscState {
    phase: f32,
    modp: f32,
    bp: Svf,
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    gate: bool,
    pedal: bool,
    age: u64,
    level: f32,
    amp: Env,
    /// The filter envelope: its level 0..1 and whether it is still rising.
    fenv: f32,
    rising: bool,
    osc: [OscState; 2],
    lp: Svf,
}

impl Voice {
    fn idle() -> Voice {
        Voice {
            note: 0,
            gate: false,
            pedal: false,
            age: 0,
            level: 0.0,
            amp: Env::IDLE,
            fenv: 0.0,
            rising: false,
            osc: [OscState::default(); 2],
            lp: Svf::default(),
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
}

/// What the settings come to, worked out when they change.
#[derive(Debug, Clone, Copy)]
struct Derived {
    amp: Rates,
    gain: f32,
    f_rise: f32,
    f_fall: f32,
    k: f32,
    harmonics: [[f32; PARTIALS]; 2],
}

#[derive(Debug, Clone)]
pub struct Meld {
    s: MeldSettings,
    d: Derived,
    voices: Box<[Voice]>,
    clock: u64,
    noise: Noise,
    controls: Controls,
}

impl Default for Meld {
    fn default() -> Self {
        Self::new(VOICES)
    }
}

impl Meld {
    pub fn new(voices: usize) -> Self {
        let mut m = Meld {
            s: MeldSettings::default(),
            d: Derived {
                amp: Rates::default(),
                gain: 0.0,
                f_rise: 0.0,
                f_fall: 0.0,
                k: 2.0,
                harmonics: [[0.0; PARTIALS]; 2],
            },
            voices: vec![Voice::idle(); voices.max(1)].into_boxed_slice(),
            clock: 0,
            noise: Noise(0x1357_9bdf),
            controls: Controls::default(),
        };
        m.set(&MeldSettings::default());
        m
    }

    pub fn set(&mut self, s: &MeldSettings) {
        self.s = *s;
        self.d = Derived {
            amp: Rates::of(&s.amp),
            gain: crate::fx::db_to_gain(s.gain_db),
            f_rise: 1.0 / (s.f_attack_ms.max(0.1) * 0.001 * FS),
            f_fall: (-6.9 / (s.f_decay_ms.max(1.0) * 0.001 * FS)).exp(),
            k: svf_k(s.resonance),
            harmonics: [
                harmonic_levels(s.osc[0].macro1, s.osc[0].macro2),
                harmonic_levels(s.osc[1].macro1, s.osc[1].macro2),
            ],
        };
    }

    pub fn settings(&self) -> &MeldSettings {
        &self.s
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
        if !(v.active() && v.note == note) {
            *v = Voice::idle();
        }
        v.note = note;
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.level = 1.0 - self.s.velocity * (1.0 - vel * vel);
        v.amp.stage = Stage::Attack;
        v.rising = true;
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.controls.sustain;
        for v in self.voices.iter_mut().filter(|v| v.gate && v.note == note) {
            if held {
                v.pedal = true;
            } else {
                v.release();
            }
        }
    }

    /// Pitch bend and the sustain pedal.
    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        if self.controls.set(kind, number, value) {
            for v in self.voices.iter_mut().filter(|v| v.gate && v.pedal) {
                v.release();
            }
        }
    }

    pub fn reset_controls(&mut self) {
        self.control(crate::EventKind::Bend, 0, 0.0);
        self.control(crate::EventKind::Cc, 64, 0.0);
    }

    pub fn release_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            v.release();
        }
    }

    /// Adds the voices into `left` and `right`; whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if !self.active() {
            return false;
        }
        let n = left.len().min(right.len());
        let s = self.s;
        let d = self.d;
        let bend = crate::dsp::bend_semitones(self.controls.bend, 0.0, 0.0);
        let noise = &mut self.noise;
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            let note = v.note as f32 + bend;
            let mut dt = [0.0f32; 2];
            let mut bp = [SvfCoefs::new(svf_g(1000.0), 1.0); 2];
            for k in 0..2 {
                let o = &s.osc[k];
                let f = crate::fx2::note_hz(note + o.tune + 0.01 * o.fine);
                dt[k] = (f / FS).min(0.45);
                if o.engine == Engine::Noise {
                    let spread = 0.25 * 16f32.powf(o.macro1);
                    bp[k] = SvfCoefs::new(svf_g(f * spread), svf_k(0.3 + 0.69 * o.macro2));
                }
            }
            let key_oct = s.key * (v.note as f32 - 60.0) / 12.0;
            let mut i = 0;
            while i < n {
                let end = (i + STEP).min(n);
                let oct = key_oct + s.filter_env * v.fenv;
                let fc = (s.cutoff * oct.exp2()).clamp(20.0, 20_000.0);
                let lp = SvfCoefs::new(svf_g(fc), d.k);
                for j in i..end {
                    // The filter envelope: up over its attack, then down over its decay.
                    if v.rising {
                        v.fenv += d.f_rise;
                        if v.fenv >= 1.0 {
                            v.fenv = 1.0;
                            v.rising = false;
                        }
                    } else {
                        v.fenv *= d.f_fall;
                    }
                    let mut x = 0.0;
                    for k in 0..2 {
                        let o = &s.osc[k];
                        if o.level <= 0.0 {
                            continue;
                        }
                        let st = &mut v.osc[k];
                        let p = st.phase;
                        let y = match o.engine {
                            Engine::Analog => analog(p, dt[k], o.macro1, o.macro2),
                            Engine::Fm => {
                                let m = sin_turns(st.modp);
                                st.modp += dt[k] * fm_ratio(o.macro1);
                                st.modp -= st.modp.floor();
                                sin_turns(p + o.macro2 * 0.8 * m)
                            }
                            Engine::Fold => fold(p, o.macro1, o.macro2),
                            Engine::Harmonic => {
                                2.0 * harmonic(&d.harmonics[k], p, dt[k])
                            }
                            Engine::Noise => {
                                let w = noise.sample();
                                3.0 * st.bp.tick(&bp[k], FilterKind::BandPass, w)
                            }
                        };
                        st.phase = p + dt[k];
                        if st.phase >= 1.0 {
                            st.phase -= 1.0;
                        }
                        x += o.level * y;
                    }
                    let y = v.lp.tick(&lp, FilterKind::LowPass, x);
                    let e = v.amp.next(&d.amp) * v.level * d.gain;
                    left[j] += y * e;
                    right[j] += y * e;
                }
                i = end;
            }
            v.lp.flush();
            for st in v.osc.iter_mut() {
                st.bp.flush();
            }
            if !v.active() {
                *v = Voice::idle();
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(m: &mut Meld, notes: &[u8], frames: usize) -> (Vec<f32>, Vec<f32>) {
        for &p in notes {
            m.note_on(p, 100.0 / 127.0);
        }
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            m.process(a, b);
        }
        (l, r)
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
        let mut s = MeldSettings::default();
        s.osc[1].engine = Engine::Noise;
        assert_eq!(MeldSettings::from_floats(&s.to_floats()), s);
        let wild = MeldSettings::from_floats(&[f32::NAN; MELD_FLOATS]);
        assert_eq!(wild.osc[0].engine, Engine::Analog);
        assert_eq!(wild.cutoff, 20.0);
        let big = MeldSettings::from_floats(&[1e9; MELD_FLOATS]);
        assert_eq!((big.osc[0].engine, big.gain_db), (Engine::Analog, 12.0));
    }

    #[test]
    fn the_engines_arithmetic() {
        for k in 0..64 {
            let x = k as f32 / 64.0 - 0.3;
            assert!((sin_turns(x) - (std::f32::consts::TAU * x).sin()).abs() < 2e-3, "{x}");
        }
        let a = harmonic_levels(0.5, 0.0);
        assert!((a.iter().sum::<f32>() - 1.0).abs() < 1e-5 && a[0] > a[1] && a[1] > a[2]);
        // The recurrence matches the partials summed one by one.
        for k in 0..50 {
            let p = k as f32 / 50.0;
            let direct: f32 = a
                .iter()
                .enumerate()
                .map(|(h, l)| l * (std::f32::consts::TAU * p * (h + 1) as f32).sin())
                .sum();
            assert!((harmonic(&a, p, 0.001) - direct).abs() < 1e-2, "{p}");
        }
        let odd = harmonic_levels(0.5, 1.0);
        assert_eq!(odd[1], 0.0);
        assert_eq!(fm_ratio(0.0), 0.5);
        assert_eq!(fm_ratio(1.0), 8.0);
        // The analog engine at macro 1 = 0 is a saw, at 1 a pulse of the width asked.
        let dt = 0.001;
        assert!((analog(0.25, dt, 0.0, 0.0) + 0.5).abs() < 1e-6);
        let high = (0..1000)
            .filter(|&i| analog(i as f32 / 1000.0, dt, 1.0, 1.0) > 0.0)
            .count();
        assert!((40..70).contains(&high), "{high}");
        for k in 0..100 {
            assert!(fold(k as f32 / 100.0, 1.0, 1.0).abs() <= 1.001);
        }
    }

    #[test]
    fn every_engine_sounds_at_the_note() {
        let f0 = crate::fx2::note_hz(57.0); // 220 Hz
        for e in Engine::ALL {
            let mut s = MeldSettings::default();
            s.osc[0] = Osc {
                engine: e,
                macro1: 0.2,
                macro2: if e == Engine::Noise { 1.0 } else { 0.2 },
                tune: 0.0,
                fine: 0.0,
                level: 1.0,
            };
            s.osc[1].level = 0.0;
            s.cutoff = 20_000.0;
            s.filter_env = 0.0;
            let mut m = Meld::new(2);
            m.set(&s);
            let (l, _) = play(&mut m, &[57], 24_000);
            let tail = &l[4800..];
            assert!(tail.iter().all(|x| x.is_finite()));
            let at = level_at(tail, f0);
            let off = level_at(tail, f0 * 1.37);
            assert!(at > 3.0 * off, "{e:?}: {at} vs {off}");
        }
    }

    #[test]
    fn the_filter_and_its_envelope_darken_and_open() {
        let mut s = MeldSettings::default();
        s.osc[1].level = 0.0;
        s.filter_env = 0.0;
        let bright = |cutoff: f32| {
            let mut m = Meld::new(2);
            m.set(&MeldSettings { cutoff, ..s });
            let (l, _) = play(&mut m, &[48], 24_000);
            let f0 = crate::fx2::note_hz(48.0);
            level_at(&l[4800..], 8.0 * f0) / level_at(&l[4800..], f0)
        };
        assert!(bright(8000.0) > 4.0 * bright(300.0));
    }

    #[test]
    fn a_note_at_the_defaults_is_near_the_synths_and_chords_stay_under_full_scale() {
        let mut m = Meld::new(8);
        let (l, r) = play(&mut m, &[60], 24_000);
        let one = peak(&l).max(peak(&r));
        assert!((0.08..0.35).contains(&one), "{one}");
        for chord in [[48u8, 55, 60, 64], [36, 43, 48, 52]] {
            let mut m = Meld::new(8);
            let (l, _) = play(&mut m, &chord, 24_000);
            assert!(peak(&l) < 1.0, "{chord:?}: {}", peak(&l));
        }
        // Released, it ends.
        m.release_all();
        play(&mut m, &[], 48_000);
        assert!(!m.active());
    }
}
