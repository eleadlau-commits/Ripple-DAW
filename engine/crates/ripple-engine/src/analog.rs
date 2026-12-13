//! Analog: a two-oscillator subtractive synth in the classic voice layout. Two oscillators
//! (sine, saw, pulse with width, or noise) and a noise source feed two multimode filters, in
//! series, in parallel, or split (oscillator 1 into filter 1, oscillator 2 and the noise into
//! filter 2); a filter envelope and an amp envelope; two LFOs that move the pitch, either
//! filter, the pulse width or the level. Polyphonic, or mono with glide.
//!
//! Sources (no code copied; see THIRD_PARTY.md): polyBLEP oscillators (V. Välimäki and
//! A. Huovilainen, "Antialiasing oscillators in subtractive synthesis", IEEE Signal Processing
//! Magazine 24(2), 2007; `drift::saw`, `drift::pulse`); the filters are the zero-delay-feedback
//! state-variable filter (Zavalishin, *The Art of VA Filter Design*, ch. 4; A. Simper, Cytomic,
//! 2013; `effects::Svf`), two in a row for 24 dB/oct, with a tanh drive before them.
//! Everything is sized when it is made; nothing here allocates once it plays.

use crate::drift::{pick_voice, pulse, saw};
use crate::effects::{svf_k, FilterKind, Svf, SvfCoefs};
use crate::fx2::{note_hz, Noise};
use crate::synth::{Adsr, Controls, Env, Rates, Stage};
use crate::SAMPLE_RATE;
use ripple_device_sdk::{Field, Manifest};
use ripple_dsp::smooth::one_pole_at;
use ripple_dsp::svf::svf_g_at;

const FS: f32 = SAMPLE_RATE as f32;
/// How many numbers [`AnalogSettings::from_floats`] reads.
pub const ANALOG_FLOATS: usize = 49;
/// Envelopes and filters are worked out once per this many frames.
const CONTROL: usize = 16;

/// One oscillator's settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalogOsc {
    /// 0 sine, 1 saw, 2 pulse, 3 noise.
    pub wave: u32,
    pub octave: f32,
    pub semi: f32,
    /// Cents.
    pub detune: f32,
    /// The pulse's width, 0.05..0.95.
    pub width: f32,
    pub level: f32,
}

/// One filter's settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalogFilter {
    /// 0 low-pass 12, 1 low-pass 24, 2 band-pass, 3 high-pass 12, 4 high-pass 24, 5 notch.
    pub kind: u32,
    pub cutoff: f32,
    pub res: f32,
    /// Drive into the filter, 0..1.
    pub drive: f32,
    /// How much the cutoff follows the key, 0..1.
    pub key: f32,
    /// How far the filter envelope moves it, octaves (-8..8).
    pub env: f32,
}

/// An LFO's settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalogLfo {
    /// 0 sine, 1 triangle, 2 saw, 3 square, 4 random (sample and hold).
    pub wave: u32,
    pub hz: f32,
    /// 0 pitch, 1 filter 1, 2 filter 2, 3 both filters, 4 pulse width, 5 level.
    pub dest: u32,
    /// 0..1 (a semitone ×12 for pitch, 4 octaves for the filters).
    pub amount: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalogSettings {
    pub osc: [AnalogOsc; 2],
    pub noise: f32,
    /// The noise's colour: 0 dark .. 1 white.
    pub noise_color: f32,
    pub filter: [AnalogFilter; 2],
    /// 0 series (1 into 2), 1 parallel, 2 split (osc 1 into filter 1, osc 2 and noise into 2).
    pub routing: u32,
    pub filter2_on: bool,
    pub filter_env: Adsr,
    pub amp: Adsr,
    pub lfo: [AnalogLfo; 2],
    /// 0 poly, 1 mono (legato, gliding).
    pub mono: bool,
    pub glide_ms: f32,
    /// How much velocity sets the level, and opens the filters (octaves ×4), 0..1.
    pub vel_amp: f32,
    pub vel_filter: f32,
    pub gain_db: f32,
}

impl Default for AnalogSettings {
    fn default() -> Self {
        let osc = AnalogOsc {
            wave: 1,
            octave: 0.0,
            semi: 0.0,
            detune: 0.0,
            width: 0.5,
            level: 0.7,
        };
        let filter = AnalogFilter {
            kind: 1,
            cutoff: 1800.0,
            res: 0.25,
            drive: 0.0,
            key: 0.5,
            env: 2.0,
        };
        Self {
            osc: [
                osc,
                AnalogOsc {
                    wave: 2,
                    detune: 7.0,
                    level: 0.5,
                    ..osc
                },
            ],
            noise: 0.0,
            noise_color: 0.5,
            filter: [
                filter,
                AnalogFilter {
                    kind: 3,
                    cutoff: 120.0,
                    env: 0.0,
                    key: 0.0,
                    ..filter
                },
            ],
            routing: 0,
            filter2_on: false,
            filter_env: Adsr {
                attack_ms: 2.0,
                decay_ms: 600.0,
                sustain: 0.3,
                release_ms: 400.0,
            },
            amp: Adsr {
                attack_ms: 2.0,
                decay_ms: 800.0,
                sustain: 0.8,
                release_ms: 300.0,
            },
            lfo: [
                AnalogLfo {
                    wave: 0,
                    hz: 5.0,
                    dest: 0,
                    amount: 0.0,
                },
                AnalogLfo {
                    wave: 1,
                    hz: 0.5,
                    dest: 1,
                    amount: 0.0,
                },
            ],
            mono: false,
            glide_ms: 0.0,
            vel_amp: 0.6,
            vel_filter: 0.2,
            gain_db: -12.0,
        }
    }
}

impl AnalogSettings {
    /// Per oscillator: wave, octave, semitones, detune (cents), width, level; noise, noise
    /// colour; per filter: kind, cutoff (Hz), resonance, drive, key, env (oct); routing,
    /// filter 2 on; filter envelope and amp envelope (attack, decay, sustain, release); per
    /// LFO: wave, rate (Hz), destination, amount; mono, glide (ms), velocity to level,
    /// velocity to filter, gain (dB).
    pub fn to_floats(&self) -> [f32; ANALOG_FLOATS] {
        let mut v = [0.0; ANALOG_FLOATS];
        let mut i = 0;
        let mut put = |x: f32| {
            v[i] = x;
            i += 1;
        };
        for o in &self.osc {
            for x in [o.wave as f32, o.octave, o.semi, o.detune, o.width, o.level] {
                put(x);
            }
        }
        put(self.noise);
        put(self.noise_color);
        for f in &self.filter {
            for x in [f.kind as f32, f.cutoff, f.res, f.drive, f.key, f.env] {
                put(x);
            }
        }
        put(self.routing as f32);
        put(self.filter2_on as u32 as f32);
        for a in [&self.filter_env, &self.amp] {
            for x in [a.attack_ms, a.decay_ms, a.sustain, a.release_ms] {
                put(x);
            }
        }
        for l in &self.lfo {
            for x in [l.wave as f32, l.hz, l.dest as f32, l.amount] {
                put(x);
            }
        }
        put(self.mono as u32 as f32);
        put(self.glide_ms);
        put(self.vel_amp);
        put(self.vel_filter);
        put(self.gain_db);
        v
    }

    /// The inverse of [`AnalogSettings::to_floats`] (missing numbers read 0), every value held
    /// to its range.
    pub fn from_floats(v: &[f32]) -> AnalogSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        let idx = |i: usize, n: u32| (at(i).max(0.0) as u32).min(n - 1);
        let osc = |b: usize| AnalogOsc {
            wave: idx(b, 4),
            octave: at(b + 1).round().clamp(-3.0, 3.0),
            semi: at(b + 2).round().clamp(-12.0, 12.0),
            detune: at(b + 3).clamp(-100.0, 100.0),
            width: at(b + 4).clamp(0.05, 0.95),
            level: u(b + 5),
        };
        let filter = |b: usize| AnalogFilter {
            kind: idx(b, 6),
            cutoff: at(b + 1).clamp(20.0, 20_000.0),
            res: u(b + 2),
            drive: u(b + 3),
            key: u(b + 4),
            env: at(b + 5).clamp(-8.0, 8.0),
        };
        let adsr = |b: usize| Adsr {
            attack_ms: at(b).clamp(0.1, 20_000.0),
            decay_ms: at(b + 1).clamp(1.0, 20_000.0),
            sustain: u(b + 2),
            release_ms: at(b + 3).clamp(1.0, 20_000.0),
        };
        let lfo = |b: usize| AnalogLfo {
            wave: idx(b, 5),
            hz: at(b + 1).clamp(0.01, 40.0),
            dest: idx(b + 2, 6),
            amount: u(b + 3),
        };
        AnalogSettings {
            osc: [osc(0), osc(6)],
            noise: u(12),
            noise_color: u(13),
            filter: [filter(14), filter(20)],
            routing: idx(26, 3),
            filter2_on: at(27) != 0.0,
            filter_env: adsr(28),
            amp: adsr(32),
            lfo: [lfo(36), lfo(40)],
            mono: at(44) != 0.0,
            glide_ms: at(45).clamp(0.0, 5000.0),
            vel_amp: u(46),
            vel_filter: u(47),
            gain_db: at(48).clamp(-60.0, 12.0),
        }
    }
}

/// A filter kind's response and how many stages it runs (two for 24 dB/oct).
pub fn filter_stages(kind: u32) -> (FilterKind, usize) {
    match kind {
        0 => (FilterKind::LowPass, 1),
        1 => (FilterKind::LowPass, 2),
        2 => (FilterKind::BandPass, 1),
        3 => (FilterKind::HighPass, 1),
        4 => (FilterKind::HighPass, 2),
        _ => (FilterKind::Notch, 1),
    }
}

/// An LFO's wave at `phase` (0..1), -1..1 (`held`: the random level).
fn lfo_wave(wave: u32, phase: f32, held: f32) -> f32 {
    match wave {
        0 => (std::f32::consts::TAU * phase).sin(),
        1 => 1.0 - 4.0 * (phase - 0.5).abs(),
        2 => 2.0 * phase - 1.0,
        3 => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        _ => held,
    }
}

#[inline]
fn osc_wave(wave: u32, p: f32, dt: f32, width: f32, noise: f32) -> f32 {
    match wave {
        0 => crate::wavetable::fast_sine((p * 4_294_967_296.0) as u32),
        1 => saw(p, dt),
        2 => pulse(p, dt, width),
        _ => noise,
    }
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    velocity: f32,
    gate: bool,
    pedal: bool,
    age: u64,
    /// The pitch now (gliding to `target`), in notes.
    pitch: f32,
    target: f32,
    phase: [f32; 2],
    amp: Env,
    fenv: Env,
    /// Two filters, two stages each.
    svf: [[Svf; 2]; 2],
    /// The noise's colour filter.
    tint: f32,
    noise: Noise,
}

impl Voice {
    fn idle() -> Voice {
        Voice {
            note: 0,
            velocity: 0.0,
            gate: false,
            pedal: false,
            age: 0,
            pitch: 60.0,
            target: 60.0,
            phase: [0.0; 2],
            amp: Env::IDLE,
            fenv: Env::IDLE,
            svf: [[Svf::default(); 2]; 2],
            tint: 0.0,
            noise: Noise(0x2545_f491),
        }
    }

    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }

    fn release(&mut self) {
        self.gate = false;
        self.pedal = false;
        self.amp.stage = Stage::Release;
        self.fenv.stage = Stage::Release;
    }
}

#[derive(Debug, Clone)]
pub struct Analog {
    s: AnalogSettings,
    amp: Rates,
    fenv: Rates,
    gain: f32,
    voices: Box<[Voice]>,
    clock: u64,
    controls: Controls,
    lfo_phase: [f32; 2],
    lfo_held: [f32; 2],
    noise: Noise,
    last: f32,
    fs: f32,
}

impl Default for Analog {
    fn default() -> Self {
        Self::new(16)
    }
}

impl Analog {
    /// With `voices` voices (made on the control side).
    pub fn new(voices: usize) -> Self {
        Self::at_rate(voices, FS)
    }

    /// [`Analog::new`] at the sample rate `fs`.
    pub fn at_rate(voices: usize, fs: f32) -> Self {
        let mut a = Self {
            s: AnalogSettings::default(),
            amp: Rates::default(),
            fenv: Rates::default(),
            gain: 0.0,
            voices: vec![Voice::idle(); voices.max(1)].into_boxed_slice(),
            clock: 0,
            controls: Controls::default(),
            lfo_phase: [0.0; 2],
            lfo_held: [0.0; 2],
            noise: Noise(0x7f4a_7c15),
            last: f32::NAN,
            fs,
        };
        a.set(&AnalogSettings::default());
        a
    }

    pub fn set(&mut self, s: &AnalogSettings) {
        if s.mono != self.s.mono {
            self.release_all();
        }
        self.s = *s;
        self.amp = Rates::at(&s.amp, self.fs);
        self.fenv = Rates::at(&s.filter_env, self.fs);
        self.gain = crate::fx::db_to_gain(s.gain_db);
    }

    pub fn settings(&self) -> &AnalogSettings {
        &self.s
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    fn start(&mut self, i: usize, note: u8, velocity: f32) {
        self.clock += 1;
        let glide = self.s.glide_ms > 0.0;
        let last = self.last;
        let seed = (self.clock as u32).wrapping_mul(0x9e37_79b9) | 1;
        let v = &mut self.voices[i];
        if !v.active() {
            *v = Voice::idle();
            v.noise = Noise(seed);
            v.pitch = if glide && last.is_finite() {
                last
            } else {
                note as f32
            };
        }
        if !glide {
            v.pitch = note as f32;
        }
        v.note = note;
        v.target = note as f32;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.amp.stage = Stage::Attack;
        v.fenv.stage = Stage::Attack;
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        if self.s.mono {
            let v = &mut self.voices[0];
            if v.gate {
                // Legato: no new attack while a note is held.
                v.note = note;
                v.target = note as f32;
                if self.s.glide_ms <= 0.0 {
                    v.pitch = note as f32;
                }
            } else {
                self.start(0, note, velocity);
            }
        } else {
            let vs = &self.voices;
            let i = pick_voice(
                vs.len(),
                |i| vs[i].active(),
                |i| vs[i].note == note,
                |i| vs[i].gate,
                |i| vs[i].amp.level,
                |i| vs[i].age,
            );
            self.start(i, note, velocity);
        }
        self.last = note as f32;
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.controls.sustain;
        for v in self.voices.iter_mut() {
            if v.gate && v.note == note {
                if held {
                    v.pedal = true;
                } else {
                    v.release();
                }
            }
        }
    }

    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        if self.controls.set(kind, number, value) {
            for v in self.voices.iter_mut().filter(|v| v.gate && v.pedal) {
                v.release();
            }
        }
    }

    pub fn reset_controls(&mut self) {
        self.control(crate::EventKind::Cc, 121, 0.0);
    }

    pub fn release_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            v.release();
        }
    }

    /// Adds the voices into `left` and `right`; whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let fs = self.fs;
        if !self.active() {
            return false;
        }
        let n = left.len().min(right.len());
        let s = self.s;
        let bend = crate::dsp::bend_semitones(self.controls.bend, self.controls.modulation, 0.0);
        let glide = if s.glide_ms > 0.0 {
            1.0 - (-(CONTROL as f32) / (s.glide_ms * 0.001 * fs)).exp()
        } else {
            1.0
        };
        let stages = [
            filter_stages(s.filter[0].kind),
            filter_stages(s.filter[1].kind),
        ];
        let drive = [1.0 + 8.0 * s.filter[0].drive, 1.0 + 8.0 * s.filter[1].drive];
        let tint_a = one_pole_at(400.0 * 50f32.powf(s.noise_color), fs);
        // Noise is made only when something hears it.
        let noisy = s.noise > 0.0 || s.osc.iter().any(|o| o.wave == 3 && o.level > 0.0);
        let mut c0 = 0;
        while c0 < n {
            let m = (n - c0).min(CONTROL);
            // The LFOs, once per stretch: their pushes on each destination.
            let mut push = [0.0f32; 6];
            for k in 0..2 {
                let l = s.lfo[k];
                let w = lfo_wave(l.wave, self.lfo_phase[k], self.lfo_held[k]) * l.amount;
                push[l.dest.min(5) as usize] += w;
                self.lfo_phase[k] += m as f32 * l.hz / fs;
                if self.lfo_phase[k] >= 1.0 {
                    self.lfo_phase[k] -= self.lfo_phase[k].floor();
                    self.lfo_held[k] = self.noise.sample();
                }
            }
            let pitch_push = push[0] * 12.0;
            let filt_push = [(push[1] + push[3]) * 4.0, (push[2] + push[3]) * 4.0];
            let width_push = push[4] * 0.45;
            let amp_push = (1.0 + push[5]).clamp(0.0, 2.0);
            for v in self.voices.iter_mut().filter(|v| v.active()) {
                v.pitch += (v.target - v.pitch) * glide;
                let pitch = v.pitch + bend + pitch_push;
                let mut dt = [0.0f32; 2];
                for (k, o) in s.osc.iter().enumerate() {
                    let f = note_hz(pitch + 12.0 * o.octave + o.semi + o.detune / 100.0);
                    dt[k] = (f / fs).min(0.45);
                }
                let widths = [
                    (s.osc[0].width + width_push).clamp(0.05, 0.95),
                    (s.osc[1].width + width_push).clamp(0.05, 0.95),
                ];
                let fe = v.fenv.level;
                let vel_oct = s.vel_filter * 4.0 * (v.velocity - 1.0);
                let coefs = [0, 1].map(|k| {
                    let f = s.filter[k];
                    let oct = f.key * (v.pitch - 60.0) / 12.0 + f.env * fe + filt_push[k] + vel_oct;
                    let fc = (f.cutoff * oct.exp2()).clamp(20.0, 0.45 * fs);
                    SvfCoefs::new(svf_g_at(fc, fs), svf_k(f.res * 0.97))
                });
                let vel = 1.0 - s.vel_amp + s.vel_amp * v.velocity;
                let g = vel * amp_push * self.gain;
                for i in c0..c0 + m {
                    let a = v.amp.next(&self.amp);
                    v.fenv.next(&self.fenv);
                    let nz = if noisy {
                        let white = v.noise.sample();
                        v.tint += tint_a * (white - v.tint);
                        v.tint
                    } else {
                        0.0
                    };
                    let o1 =
                        osc_wave(s.osc[0].wave, v.phase[0], dt[0], widths[0], nz) * s.osc[0].level;
                    let o2 =
                        osc_wave(s.osc[1].wave, v.phase[1], dt[1], widths[1], nz) * s.osc[1].level;
                    for k in 0..2 {
                        v.phase[k] += dt[k];
                        if v.phase[k] >= 1.0 {
                            v.phase[k] -= 1.0;
                        }
                    }
                    let noise = nz * s.noise;
                    let run = |k: usize, x: f32, svf: &mut [Svf; 2]| {
                        let (kind, n) = stages[k];
                        let mut y = if drive[k] > 1.0 {
                            crate::effects::soft_clip(x * drive[k]) / drive[k].sqrt()
                        } else {
                            x
                        };
                        for st in svf.iter_mut().take(n) {
                            y = st.tick(&coefs[k], kind, y);
                        }
                        y
                    };
                    let [s1, s2] = &mut v.svf;
                    let y = if !s.filter2_on {
                        run(0, o1 + o2 + noise, s1)
                    } else {
                        match s.routing {
                            0 => {
                                let y1 = run(0, o1 + o2 + noise, s1);
                                run(1, y1, s2)
                            }
                            1 => {
                                let x = o1 + o2 + noise;
                                0.7 * (run(0, x, s1) + run(1, x, s2))
                            }
                            _ => run(0, o1, s1) + run(1, o2 + noise, s2),
                        }
                    };
                    let out = y * a * g;
                    left[i] += out;
                    right[i] += out;
                }
                for st in v.svf.iter_mut().flatten() {
                    st.flush();
                }
                if !v.tint.is_finite() {
                    v.tint = 0.0;
                }
            }
            c0 += m;
        }
        true
    }
}

// ---- In the device registry ----

/// Its parameters' holder's code (what automation, macros, clip envelopes and knob surfaces
/// move: its settings' numbers; [`crate::chain::KindInfo::instrument_params`]). The page's
/// `analog` kind code.
pub const PARAMS: u16 = 102;
/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/analog.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 102,
    key: "analog",
    name: "Analog",
    role: crate::chain::Role::Params,
    about: "A subtractive synth: two oscillators and noise into two multimode filters, with two envelopes and two LFOs. The filters run in series, in parallel or split between the oscillators, and each can be driven. It plays polyphonic or mono with glide.",
    tags: &["instrument", "synth", "analog", "subtractive"],
    fields: &[
        Field::choice("osc.0.wave", "Wave", &["sine", "saw", "pulse", "noise"], 1),
        Field::int("osc.0.oct", "Oct", -3.0, 3.0, 0.0),
        Field::int("osc.0.semi", "Semi", -12.0, 12.0, 0.0),
        Field::linear("osc.0.detune", "Osc 1 detune", -100.0, 100.0, 0.0, "ct")
            .param("Analog osc 1 detune"),
        Field::linear("osc.0.width", "Osc 1 width", 0.05, 0.95, 0.5, "")
            .param("Analog osc 1 width"),
        Field::linear("osc.0.level", "Osc 1 level", 0.0, 1.0, 0.7, "%")
            .param("Analog osc 1 level"),
        Field::choice("osc.1.wave", "Wave", &["sine", "saw", "pulse", "noise"], 2),
        Field::int("osc.1.oct", "Oct", -3.0, 3.0, 0.0),
        Field::int("osc.1.semi", "Semi", -12.0, 12.0, 0.0),
        Field::linear("osc.1.detune", "Osc 2 detune", -100.0, 100.0, 7.0, "ct")
            .param("Analog osc 2 detune"),
        Field::linear("osc.1.width", "Osc 2 width", 0.05, 0.95, 0.5, "")
            .param("Analog osc 2 width"),
        Field::linear("osc.1.level", "Osc 2 level", 0.0, 1.0, 0.5, "%")
            .param("Analog osc 2 level"),
        Field::linear("noise", "Noise", 0.0, 1.0, 0.0, "%")
            .param("Analog noise"),
        Field::linear("noiseColor", "Noise color", 0.0, 1.0, 0.5, "%")
            .param("Analog noise color"),
        Field::choice("filter.0.type", "Type", &["lp12", "lp24", "bp", "hp12", "hp24", "notch"], 1),
        Field::log("filter.0.cutoff", "Filter 1 cutoff", 20.0, 20000.0, 1800.0, "Hz")
            .param("Analog filter 1 cutoff"),
        Field::linear("filter.0.res", "Filter 1 resonance", 0.0, 1.0, 0.25, "%")
            .param("Analog filter 1 resonance"),
        Field::linear("filter.0.drive", "Filter 1 drive", 0.0, 1.0, 0.0, "%")
            .param("Analog filter 1 drive"),
        Field::linear("filter.0.key", "Key", 0.0, 1.0, 0.5, ""),
        Field::linear("filter.0.env", "Filter 1 envelope", -8.0, 8.0, 2.0, "oct")
            .param("Analog filter 1 envelope"),
        Field::choice("filter.1.type", "Type", &["lp12", "lp24", "bp", "hp12", "hp24", "notch"], 3),
        Field::log("filter.1.cutoff", "Filter 2 cutoff", 20.0, 20000.0, 120.0, "Hz")
            .param("Analog filter 2 cutoff"),
        Field::linear("filter.1.res", "Filter 2 resonance", 0.0, 1.0, 0.25, "%")
            .param("Analog filter 2 resonance"),
        Field::linear("filter.1.drive", "Filter 2 drive", 0.0, 1.0, 0.0, "%")
            .param("Analog filter 2 drive"),
        Field::linear("filter.1.key", "Key", 0.0, 1.0, 0.0, ""),
        Field::linear("filter.1.env", "Filter 2 envelope", -8.0, 8.0, 0.0, "oct")
            .param("Analog filter 2 envelope"),
        Field::choice("routing", "Routing", &["serial", "parallel", "split"], 0),
        Field::flag("filter2", "Filter 2", false),
        Field::log("filterEnv.attack", "Filter env attack", 0.1, 20000.0, 2.0, "ms")
            .param("Analog filter env attack"),
        Field::log("filterEnv.decay", "Filter env decay", 1.0, 20000.0, 600.0, "ms")
            .param("Analog filter env decay"),
        Field::linear("filterEnv.sustain", "Filter env sustain", 0.0, 1.0, 0.3, "%")
            .param("Analog filter env sustain"),
        Field::log("filterEnv.release", "Filter env release", 1.0, 20000.0, 400.0, "ms")
            .param("Analog filter env release"),
        Field::log("amp.attack", "Amp attack", 0.1, 20000.0, 2.0, "ms")
            .param("Analog amp attack"),
        Field::log("amp.decay", "Amp decay", 1.0, 20000.0, 800.0, "ms")
            .param("Analog amp decay"),
        Field::linear("amp.sustain", "Amp sustain", 0.0, 1.0, 0.8, "%")
            .param("Analog amp sustain"),
        Field::log("amp.release", "Amp release", 1.0, 20000.0, 300.0, "ms")
            .param("Analog amp release"),
        Field::choice("lfo.0.wave", "Wave", &["sine", "triangle", "saw", "square", "random"], 0),
        Field::log("lfo.0.rate", "LFO 1 rate", 0.01, 40.0, 5.0, "Hz")
            .param("Analog LFO 1 rate"),
        Field::choice("lfo.0.dest", "Dest", &["pitch", "filter1", "filter2", "filters", "width", "amp"], 0),
        Field::linear("lfo.0.amount", "LFO 1 amount", 0.0, 1.0, 0.0, "%")
            .param("Analog LFO 1 amount"),
        Field::choice("lfo.1.wave", "Wave", &["sine", "triangle", "saw", "square", "random"], 1),
        Field::log("lfo.1.rate", "LFO 2 rate", 0.01, 40.0, 0.5, "Hz")
            .param("Analog LFO 2 rate"),
        Field::choice("lfo.1.dest", "Dest", &["pitch", "filter1", "filter2", "filters", "width", "amp"], 1),
        Field::linear("lfo.1.amount", "LFO 2 amount", 0.0, 1.0, 0.0, "%")
            .param("Analog LFO 2 amount"),
        Field::flag("mono", "Mono", false),
        Field::linear("glide", "Glide", 0.0, 5000.0, 0.0, "ms")
            .param("Analog glide"),
        Field::linear("velAmp", "Vel Amp", 0.0, 1.0, 0.6, ""),
        Field::linear("velFilter", "Vel Filter", 0.0, 1.0, 0.2, ""),
        Field::linear("gain", "Volume", -60.0, 12.0, -12.0, "dB")
            .param("Analog volume"),
    ],
    round_trip: Some(|v| AnalogSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[crate::chain::KindInfo] =
    &[
        crate::chain::KindInfo::instrument_params(PARAMS, "analogParams", 6, ANALOG_FLOATS)
            .manifest(&MANIFEST),
    ];

/// The Analog as a registered instrument ([`crate::kinds`]): code 6 (the page's
/// `rl_instrument_kind` and `rl_synth3` kind), named "analog".
pub const INSTRUMENTS: &[crate::instrument::InstrumentInfo] =
    &[crate::instrument::InstrumentInfo {
        manifest: Some(&MANIFEST),
        code: 6,
        name: "analog",
        floats: ANALOG_FLOATS,
        make: |m| Box::new(Analog::at_rate(m.voices, m.sample_rate)),
    }];

impl crate::instrument::Instrument for Analog {
    fn set(&mut self, v: &[f32]) {
        Analog::set(self, &AnalogSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Analog::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Analog::note_off(self, pitch);
    }
    fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        Analog::control(self, kind, number, value);
    }
    fn reset_controls(&mut self) {
        Analog::reset_controls(self);
    }
    fn release_all(&mut self) {
        Analog::release_all(self);
    }
    fn active(&self) -> bool {
        Analog::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Analog::process(self, left, right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(a: &mut Analog, frames: usize) -> Vec<f32> {
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            a.process(bl, br);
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

    #[test]
    fn settings_come_back_from_their_numbers() {
        let s = AnalogSettings {
            routing: 2,
            filter2_on: true,
            mono: true,
            ..Default::default()
        };
        assert_eq!(AnalogSettings::from_floats(&s.to_floats()), s);
        // Broken numbers are held to their ranges.
        let a = AnalogSettings::from_floats(&[f32::NAN; ANALOG_FLOATS]);
        assert!(a.filter[0].cutoff >= 20.0);
    }

    #[test]
    fn a_note_sounds_at_its_pitch_and_stops() {
        let mut a = Analog::new(4);
        a.set(&AnalogSettings {
            osc: [
                AnalogOsc {
                    wave: 0,
                    octave: 0.0,
                    semi: 0.0,
                    detune: 0.0,
                    width: 0.5,
                    level: 1.0,
                },
                AnalogOsc {
                    level: 0.0,
                    ..AnalogSettings::default().osc[1]
                },
            ],
            ..Default::default()
        });
        a.note_on(69, 1.0);
        let x = play(&mut a, 24_000);
        assert!(level_at(&x[4800..], 440.0) > 20.0 * level_at(&x[4800..], 330.0));
        a.note_off(69);
        play(&mut a, 48_000);
        assert!(!a.active());
    }

    #[test]
    fn the_filter_darkens_and_the_envelope_opens_it() {
        let saw = |cutoff: f32, env: f32| {
            let mut a = Analog::new(2);
            let mut s = AnalogSettings::default();
            s.osc[1].level = 0.0;
            s.filter[0].cutoff = cutoff;
            s.filter[0].env = env;
            s.filter[0].key = 0.0;
            s.filter_env.sustain = 1.0;
            a.set(&s);
            a.note_on(45, 1.0);
            let x = play(&mut a, 24_000);
            level_at(&x[4800..], 110.0 * 16.0)
        };
        assert!(saw(400.0, 0.0) < 0.05 * saw(8000.0, 0.0));
        assert!(saw(400.0, 4.0) > 5.0 * saw(400.0, 0.0));
    }

    #[test]
    fn every_routing_and_filter_kind_stays_finite() {
        for routing in 0..3 {
            for kind in 0..6 {
                let mut a = Analog::new(4);
                let mut s = AnalogSettings {
                    routing,
                    filter2_on: true,
                    noise: 0.5,
                    ..Default::default()
                };
                s.filter[0].kind = kind;
                s.filter[1].kind = 5 - kind;
                s.filter[0].res = 1.0;
                s.filter[0].drive = 1.0;
                s.lfo[0].amount = 1.0;
                s.lfo[1].amount = 1.0;
                s.lfo[1].dest = 4;
                a.set(&s);
                a.note_on(60, 1.0);
                a.note_on(64, 0.5);
                let x = play(&mut a, 9600);
                assert!(
                    x.iter().all(|v| v.is_finite() && v.abs() < 8.0),
                    "{routing} {kind}"
                );
                assert!(x.iter().any(|v| v.abs() > 1e-3), "{routing} {kind}");
            }
        }
    }

    #[test]
    fn mono_glides_without_a_new_attack() {
        let mut a = Analog::new(4);
        a.set(&AnalogSettings {
            mono: true,
            glide_ms: 100.0,
            ..Default::default()
        });
        a.note_on(60, 1.0);
        play(&mut a, 4800);
        a.note_on(72, 1.0);
        assert_eq!(a.voices.iter().filter(|v| v.active()).count(), 1);
        play(&mut a, 128);
        let p = a.voices[0].pitch;
        assert!(p > 60.0 && p < 72.0, "{p}");
        play(&mut a, 48_000);
        assert!((a.voices[0].pitch - 72.0).abs() < 0.01);
    }
}
