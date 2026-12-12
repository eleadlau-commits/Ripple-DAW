//! Drift: a light analogue-style synth. Two oscillators (the first with six waves, each bent by
//! its Shape control; the second a plain sine, triangle, saw or square), noise, a high pass and
//! a 12 or 24 dB low pass whose cutoff and pitch wander a little per voice ("drift", as
//! analogue voices do), two envelopes, an LFO and one modulation slot. Poly, mono (with glide)
//! or stereo (two detuned voices a note, spread left and right). Cheap enough for many tracks:
//! filters and envelopes are worked out every 16 frames, oscillators every frame.
//!
//! Each voice keeps its own bend and pressure, set from the track's controllers today, so
//! per-note expression (MPE) can drive them without changing the voice.
//!
//! Sources (published descriptions; no code was copied):
//! * band-limited saw and pulse by polyBLEP (Välimäki & Huovilainen, "Antialiasing oscillators
//!   in subtractive synthesis", IEEE Signal Processing Magazine 24(2), 2007);
//! * the filters are [`crate::wavetable`]'s TPT state-variable filter and ladder (Zavalishin,
//!   "The Art of VA Filter Design", rev. 2.1.2, 2020, ch. 4 and 5);
//! * the drift is low-passed noise on pitch and cutoff, the usual model of oscillator and
//!   component wander (e.g. Pirkle, "Designing Software Synthesizer Plug-Ins in C++", 2nd ed.,
//!   Focal 2021, "analog modelling" chapters).

use crate::fx2::{flush, note_hz, Noise};
use crate::synth::{Adsr, Controls, Env, Rates, Stage};
use crate::wavetable::{ladder_coefs, ladder_tick, svf_coefs, svf_tick};
use crate::SAMPLE_RATE;

const FS: f32 = SAMPLE_RATE as f32;
pub const DRIFT_FLOATS: usize = 36;
/// Frames between control updates (filters, drift, LFO).
const CONTROL: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriftSettings {
    /// Oscillator 1: wave (sine triangle shark saw pulse saturated), shape 0..1, octave -3..3.
    pub osc1: u32,
    pub shape: f32,
    pub oct1: f32,
    /// Oscillator 2: wave (sine triangle saw square), octave, detune (semitones, -12..12).
    pub osc2: u32,
    pub oct2: f32,
    pub detune: f32,
    pub level1: f32,
    pub level2: f32,
    pub noise: f32,
    /// The low pass: cutoff (Hz), resonance 0..1, type (0 12 dB, 1 24 dB ladder); the high
    /// pass (Hz); key tracking 0..1; envelope 2's amount (-1..1, ±5 octaves); drift 0..1.
    pub cutoff: f32,
    pub res: f32,
    pub ladder: bool,
    pub hp: f32,
    pub key: f32,
    pub env_amount: f32,
    pub drift: f32,
    pub amp: Adsr,
    pub env2: Adsr,
    /// The LFO: rate (Hz), shape (sine triangle saw square random), amount, and where to
    /// (pitch, cutoff, shape, amp).
    pub lfo_rate: f32,
    pub lfo_shape: u32,
    pub lfo_amount: f32,
    pub lfo_dest: u32,
    /// The modulation slot: source (env 2, LFO, velocity, mod wheel, pressure), destination
    /// (pitch, cutoff, shape, osc 2 level, amp), amount -1..1.
    pub mod_src: u32,
    pub mod_dest: u32,
    pub mod_amount: f32,
    /// How much velocity sets the level, 0..1.
    pub velocity: f32,
    /// 0 poly, 1 mono, 2 stereo.
    pub mode: u32,
    pub glide_ms: f32,
    /// Stereo: the two voices' spread 0..1 (pan and ±10 cents).
    pub spread: f32,
    pub gain_db: f32,
}

impl Default for DriftSettings {
    fn default() -> Self {
        Self {
            osc1: 3,
            shape: 0.0,
            oct1: 0.0,
            osc2: 2,
            oct2: 0.0,
            detune: 0.07,
            level1: 0.8,
            level2: 0.5,
            noise: 0.0,
            cutoff: 2400.0,
            res: 0.2,
            ladder: false,
            hp: 10.0,
            key: 0.5,
            env_amount: 0.3,
            drift: 0.3,
            amp: Adsr {
                attack_ms: 2.0,
                decay_ms: 600.0,
                sustain: 0.7,
                release_ms: 250.0,
            },
            env2: Adsr {
                attack_ms: 2.0,
                decay_ms: 400.0,
                sustain: 0.2,
                release_ms: 300.0,
            },
            lfo_rate: 2.0,
            lfo_shape: 0,
            lfo_amount: 0.0,
            lfo_dest: 1,
            mod_src: 2,
            mod_dest: 1,
            mod_amount: 0.0,
            velocity: 0.6,
            mode: 0,
            glide_ms: 0.0,
            spread: 0.5,
            gain_db: -12.0,
        }
    }
}

fn adsr(v: &[f32]) -> Adsr {
    Adsr {
        attack_ms: v[0].clamp(0.1, 20_000.0),
        decay_ms: v[1].clamp(1.0, 20_000.0),
        sustain: v[2].clamp(0.0, 1.0),
        release_ms: v[3].clamp(1.0, 20_000.0),
    }
}

impl DriftSettings {
    /// The numbers [`DriftSettings::from_floats`] reads back.
    pub fn to_floats(&self) -> [f32; DRIFT_FLOATS] {
        let a = |e: &Adsr| [e.attack_ms, e.decay_ms, e.sustain, e.release_ms];
        let mut v = [0.0f32; DRIFT_FLOATS];
        v[..16].copy_from_slice(&[
            self.osc1 as f32,
            self.shape,
            self.oct1,
            self.osc2 as f32,
            self.oct2,
            self.detune,
            self.level1,
            self.level2,
            self.noise,
            self.cutoff,
            self.res,
            self.ladder as u32 as f32,
            self.hp,
            self.key,
            self.env_amount,
            self.drift,
        ]);
        v[16..20].copy_from_slice(&a(&self.amp));
        v[20..24].copy_from_slice(&a(&self.env2));
        v[24..].copy_from_slice(&[
            self.lfo_rate,
            self.lfo_shape as f32,
            self.lfo_amount,
            self.lfo_dest as f32,
            self.mod_src as f32,
            self.mod_dest as f32,
            self.mod_amount,
            self.velocity,
            self.mode as f32,
            self.glide_ms,
            self.spread,
            self.gain_db,
        ]);
        v
    }

    /// osc1 wave, shape, oct1, osc2 wave, oct2, detune, level1, level2, noise, cutoff, res,
    /// filter type, high pass, key, env amount, drift, amp ADSR (4, ms and 0..1), env 2 ADSR
    /// (4), LFO rate, LFO shape, LFO amount, LFO destination, mod source, mod destination, mod
    /// amount, velocity, mode (poly mono stereo), glide (ms), spread, gain (dB).
    pub fn from_floats(v: &[f32]) -> DriftSettings {
        let d = DriftSettings::default();
        if v.len() < DRIFT_FLOATS {
            return d;
        }
        let u = |i: usize, max: u32| (v[i].max(0.0) as u32).min(max);
        DriftSettings {
            osc1: u(0, 5),
            shape: v[1].clamp(0.0, 1.0),
            oct1: v[2].clamp(-3.0, 3.0).round(),
            osc2: u(3, 3),
            oct2: v[4].clamp(-3.0, 3.0).round(),
            detune: v[5].clamp(-12.0, 12.0),
            level1: v[6].clamp(0.0, 1.0),
            level2: v[7].clamp(0.0, 1.0),
            noise: v[8].clamp(0.0, 1.0),
            cutoff: v[9].clamp(20.0, 20_000.0),
            res: v[10].clamp(0.0, 1.0),
            ladder: v[11] != 0.0,
            hp: v[12].clamp(10.0, 2000.0),
            key: v[13].clamp(0.0, 1.0),
            env_amount: v[14].clamp(-1.0, 1.0),
            drift: v[15].clamp(0.0, 1.0),
            amp: adsr(&v[16..20]),
            env2: adsr(&v[20..24]),
            lfo_rate: v[24].clamp(0.01, 40.0),
            lfo_shape: u(25, 4),
            lfo_amount: v[26].clamp(0.0, 1.0),
            lfo_dest: u(27, 3),
            mod_src: u(28, 4),
            mod_dest: u(29, 4),
            mod_amount: v[30].clamp(-1.0, 1.0),
            velocity: v[31].clamp(0.0, 1.0),
            mode: u(32, 2),
            glide_ms: v[33].clamp(0.0, 5000.0),
            spread: v[34].clamp(0.0, 1.0),
            gain_db: v[35].clamp(-60.0, 12.0),
        }
    }
}

/// polyBLEP: the correction near a jump at phase 0 (`t` the phase, `dt` the step).
#[inline]
pub fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// A band-limited saw at phase `p` (0..1), -1..1.
#[inline]
pub fn saw(p: f32, dt: f32) -> f32 {
    2.0 * p - 1.0 - poly_blep(p, dt)
}

/// A band-limited pulse of width `w` (0..1).
#[inline]
pub fn pulse(p: f32, dt: f32, w: f32) -> f32 {
    let q = (p + 1.0 - w).fract();
    // High (1) for the first `w` of the cycle, low (-1) after.
    saw(q, dt) - saw(p, dt) + (2.0 * w - 1.0)
}

#[inline]
fn tri(p: f32) -> f32 {
    4.0 * (p - (p + 0.5).floor()).abs() - 1.0
}

#[inline]
fn sine(p: f32) -> f32 {
    crate::wavetable::fast_sine((p * 4_294_967_296.0) as u32)
}

/// Oscillator 1's wave at phase `p`, bent by `shape` 0..1.
#[inline]
pub fn osc1_wave(wave: u32, p: f32, dt: f32, shape: f32) -> f32 {
    match wave {
        // Sine, its phase bent by itself: brighter as the shape rises.
        0 => sine((p + 0.15 * shape * sine(p)).fract().abs()),
        // Triangle towards saw.
        1 => (1.0 - shape) * tri(p) + shape * saw(p, dt),
        // Shark tooth: half saw, half triangle, the triangle side steepening.
        2 => {
            let s = saw(p, dt);
            let t = tri(p);
            0.5 * (s + t) + 0.5 * shape * (s - t)
        }
        // Saw, with a second saw half a cycle on blended in (an octave up at full).
        3 => {
            let a = saw(p, dt);
            if shape > 0.0 {
                let b = saw((p + 0.5).fract(), dt);
                (a + shape * b) / (1.0 + shape)
            } else {
                a
            }
        }
        // Pulse, 50% to 95%.
        4 => pulse(p, dt, 0.5 + 0.45 * shape),
        // A sine pushed into tanh.
        _ => {
            let k = 1.0 + 7.0 * shape;
            crate::devices::fast_tanh(k * sine(p)) / crate::devices::fast_tanh(k)
        }
    }
}

#[inline]
fn osc2_wave(wave: u32, p: f32, dt: f32) -> f32 {
    match wave {
        0 => sine(p),
        1 => tri(p),
        2 => saw(p, dt),
        _ => pulse(p, dt, 0.5),
    }
}

/// An LFO's value at phase `p` (-1..1); `held` is the random shape's value.
#[inline]
fn lfo(shape: u32, p: f32, held: f32) -> f32 {
    match shape {
        0 => sine(p),
        1 => tri(p),
        2 => 2.0 * p - 1.0,
        3 => {
            if p < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        _ => held,
    }
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    /// The MPE channel it was played on, plus one (0: none); with `note`, which note it is.
    ch: u8,
    velocity: f32,
    gate: bool,
    pedal: bool,
    age: u64,
    /// The pitch now and where it glides to (MIDI notes, fractional).
    pitch: f32,
    target: f32,
    /// Stereo: this voice's pan (-1..1) and detune (semitones).
    pan: f32,
    offset: f32,
    phase: [f32; 2],
    amp: Env,
    env2: Env,
    filt: [f32; 4],
    hp: f32,
    /// Its own wander, and its own expression (MPE-ready: bend in semitones, pressure 0..1).
    drift: [f32; 2],
    bend: f32,
    pressure: f32,
    /// The note's own expression (MPE), laid over the track's.
    x: crate::mpe::Expr,
    noise: Noise,
}

impl Voice {
    const IDLE: Voice = Voice {
        note: 0,
        ch: 0,
        velocity: 0.0,
        gate: false,
        pedal: false,
        age: 0,
        pitch: 60.0,
        target: 60.0,
        pan: 0.0,
        offset: 0.0,
        phase: [0.0; 2],
        amp: Env::IDLE,
        env2: Env::IDLE,
        filt: [0.0; 4],
        hp: 0.0,
        drift: [0.0; 2],
        bend: 0.0,
        pressure: 0.0,
        x: crate::mpe::Expr::REST,
        noise: Noise(0x2545_f491),
    };

    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }

    fn release(&mut self) {
        self.gate = false;
        self.pedal = false;
        self.amp.stage = Stage::Release;
        self.env2.stage = Stage::Release;
    }
}

/// Which voice a new note takes: the same note's (when `same`), a free one, the quietest
/// released one, else the oldest. Shared with the FM synth.
pub(crate) fn pick_voice(
    count: usize,
    active: impl Fn(usize) -> bool,
    same_note: impl Fn(usize) -> bool,
    gate: impl Fn(usize) -> bool,
    level: impl Fn(usize) -> f32,
    age: impl Fn(usize) -> u64,
) -> usize {
    (0..count)
        .find(|&i| active(i) && same_note(i))
        .or_else(|| (0..count).find(|&i| !active(i)))
        .or_else(|| {
            (0..count)
                .filter(|&i| !gate(i))
                .min_by(|&a, &b| level(a).total_cmp(&level(b)))
        })
        .unwrap_or_else(|| (0..count).min_by_key(|&i| age(i)).unwrap_or(0))
}

#[derive(Debug, Clone)]
pub struct Drift {
    s: DriftSettings,
    amp: Rates,
    env2: Rates,
    gain: f32,
    voices: Box<[Voice]>,
    clock: u64,
    /// The channel of the note being played or moved now (MPE, plus one; 0: none), set
    /// around each call ([`crate::instrument::Instrument::set_channel`]).
    pub(crate) ch: u8,
    controls: Controls,
    pressure: f32,
    lfo_phase: f32,
    lfo_held: f32,
    noise: Noise,
    /// The last note played, where a gliding new voice starts (none yet: NaN).
    last: f32,
}

impl Default for Drift {
    fn default() -> Self {
        Self::new(16)
    }
}

impl Drift {
    /// With `voices` voices (made on the control side).
    pub fn new(voices: usize) -> Self {
        let mut d = Self {
            s: DriftSettings::default(),
            amp: Rates::default(),
            env2: Rates::default(),
            gain: 0.0,
            voices: vec![Voice::IDLE; voices.max(2)].into_boxed_slice(),
            clock: 0,
            ch: 0,
            controls: Controls::default(),
            pressure: 0.0,
            lfo_phase: 0.0,
            lfo_held: 0.0,
            noise: Noise::default(),
            last: f32::NAN,
        };
        d.set(&DriftSettings::default());
        d
    }

    pub fn set(&mut self, s: &DriftSettings) {
        if s.mode != self.s.mode {
            self.release_all();
        }
        self.s = *s;
        self.amp = Rates::of(&s.amp);
        self.env2 = Rates::of(&s.env2);
        self.gain = crate::fx::db_to_gain(s.gain_db);
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    fn start(&mut self, i: usize, note: u8, velocity: f32, pan: f32, offset: f32) {
        self.clock += 1;
        let glide = self.s.glide_ms > 0.0;
        let last = self.last;
        let seed = (self.clock as u32).wrapping_mul(0x9e37_79b9) | 1;
        let v = &mut self.voices[i];
        let fresh = !v.active();
        if fresh {
            *v = Voice::IDLE;
            v.noise = Noise(seed);
            v.phase = [v.noise.sample().abs(), v.noise.sample().abs()];
            v.pitch = if glide && last.is_finite() {
                last
            } else {
                note as f32
            };
        }
        v.note = note;
        v.ch = self.ch;
        v.target = note as f32;
        if !glide {
            v.pitch = note as f32;
        }
        v.velocity = velocity.clamp(0.0, 1.0);
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.x = crate::mpe::Expr::REST;
        v.pan = pan;
        v.offset = offset;
        v.amp.stage = Stage::Attack;
        v.env2.stage = Stage::Attack;
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        match self.s.mode {
            1 => {
                // Mono: one voice, legato (no retrigger while held) and gliding.
                let v = &mut self.voices[0];
                if v.gate {
                    v.note = note;
                    v.ch = self.ch;
                    v.target = note as f32;
                    if self.s.glide_ms <= 0.0 {
                        v.pitch = note as f32;
                    }
                    v.velocity = velocity.clamp(0.0, 1.0);
                } else {
                    self.start(0, note, velocity, 0.0, 0.0);
                }
            }
            2 => {
                // Stereo: two voices, apart in pan and pitch.
                let sp = self.s.spread;
                for side in [-1.0f32, 1.0] {
                    let n = self.voices.len();
                    let vs = &self.voices;
                    let i = pick_voice(
                        n,
                        |i| vs[i].active(),
                        |i| {
                            vs[i].note == note
                                && vs[i].ch == self.ch
                                && vs[i].pan.signum() == side * sp.signum()
                        },
                        |i| vs[i].gate,
                        |i| vs[i].amp.level,
                        |i| vs[i].age,
                    );
                    self.start(i, note, velocity, side * sp, side * sp * 0.1);
                }
            }
            _ => {
                let n = self.voices.len();
                let vs = &self.voices;
                let i = pick_voice(
                    n,
                    |i| vs[i].active(),
                    |i| vs[i].note == note && vs[i].ch == self.ch,
                    |i| vs[i].gate,
                    |i| vs[i].amp.level,
                    |i| vs[i].age,
                );
                self.start(i, note, velocity, 0.0, 0.0);
            }
        }
        self.last = note as f32;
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
        match kind {
            crate::EventKind::Pressure => self.pressure = value.clamp(0.0, 1.0),
            crate::EventKind::Cc if number == 121 => self.pressure = 0.0,
            _ => {}
        }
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
        let n = left.len().min(right.len());
        if !self.active() {
            return false;
        }
        let s = self.s;
        let bend = crate::dsp::bend_semitones(self.controls.bend, 0.0, 0.0);
        let modwheel = self.controls.modulation;
        let glide = if s.glide_ms > 0.0 {
            1.0 - (-(CONTROL as f32) / (s.glide_ms * 0.001 * FS)).exp()
        } else {
            1.0
        };
        let drift_a = 1.0 - (-(CONTROL as f32) / (0.4 * FS)).exp();
        let mut c0 = 0;
        while c0 < n {
            let m = (n - c0).min(CONTROL);
            // The LFO, once per stretch.
            let lfo_v = lfo(s.lfo_shape, self.lfo_phase, self.lfo_held) * s.lfo_amount;
            self.lfo_phase += m as f32 * s.lfo_rate / FS;
            if self.lfo_phase >= 1.0 {
                self.lfo_phase -= self.lfo_phase.floor();
                self.lfo_held = self.noise.sample();
            }
            for v in self.voices.iter_mut().filter(|v| v.active()) {
                v.bend = bend + v.x.bend;
                v.pressure = self.pressure.max(v.x.pressure);
                v.pitch += (v.target - v.pitch) * glide;
                for d in &mut v.drift {
                    *d += drift_a * (v.noise.sample() - *d);
                }
                let src = match s.mod_src {
                    0 => v.env2.level,
                    1 => lfo_v,
                    2 => v.velocity,
                    3 => modwheel,
                    _ => v.pressure,
                } * s.mod_amount;
                let at = |dest: u32, lfo_dest: u32, lfo_scale: f32| {
                    (if s.mod_dest == dest { src } else { 0.0 })
                        + if s.lfo_dest == lfo_dest {
                            lfo_v * lfo_scale
                        } else {
                            0.0
                        }
                };
                let pitch = v.pitch
                    + v.offset
                    + v.bend
                    + at(0, 0, 1.0) * 12.0
                    + 0.08 * s.drift * v.drift[0] * 6.0;
                let shape = (s.shape + at(2, 2, 1.0)).clamp(0.0, 1.0);
                let level2 = (s.level2 + if s.mod_dest == 3 { src } else { 0.0 }).clamp(0.0, 1.0);
                let amp_mod = (1.0 + at(4, 3, 1.0)).clamp(0.0, 2.0) * v.x.gain();
                let octaves = s.key * (v.pitch - 60.0) / 12.0
                    + s.env_amount * 5.0 * v.env2.level
                    + at(1, 1, 3.0) * 1.0
                    + 0.25 * s.drift * v.drift[1] * 4.0
                    + v.x.octaves();
                let cutoff = (s.cutoff * octaves.exp2()).clamp(20.0, 0.45 * FS);
                let coefs = if s.ladder {
                    ladder_coefs(cutoff, s.res)
                } else {
                    svf_coefs(cutoff, s.res)
                };
                let f1 = note_hz(pitch + 12.0 * s.oct1);
                let f2 = note_hz(pitch + 12.0 * s.oct2 + s.detune);
                let (dt1, dt2) = ((f1 / FS).min(0.45), (f2 / FS).min(0.45));
                let hp_a = crate::fx2::one_pole(s.hp);
                let vel = 1.0 - s.velocity + s.velocity * v.velocity;
                let [pl, pr] = crate::pan_gains(1.0, v.pan);
                for i in c0..c0 + m {
                    let a = v.amp.next(&self.amp);
                    v.env2.next(&self.env2);
                    let o1 = osc1_wave(s.osc1, v.phase[0], dt1, shape);
                    let o2 = osc2_wave(s.osc2, v.phase[1], dt2);
                    v.phase[0] += dt1;
                    if v.phase[0] >= 1.0 {
                        v.phase[0] -= 1.0;
                    }
                    v.phase[1] += dt2;
                    if v.phase[1] >= 1.0 {
                        v.phase[1] -= 1.0;
                    }
                    let mut x = s.level1 * o1 + level2 * o2;
                    if s.noise > 0.0 {
                        x += s.noise * v.noise.sample();
                    }
                    v.hp += hp_a * (x - v.hp);
                    let x = x - v.hp;
                    let y = if s.ladder {
                        ladder_tick(&mut v.filt, x * 0.7, &coefs)
                    } else {
                        svf_tick(&mut v.filt, x, &coefs, 0)
                    };
                    let out = y * a * vel * amp_mod * self.gain;
                    left[i] += out * pl;
                    right[i] += out * pr;
                }
                for f in &mut v.filt {
                    flush(f);
                }
                flush(&mut v.hp);
            }
            c0 += m;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn energy(x: &[f32], f: f32) -> f32 {
        let w = std::f32::consts::TAU * f / FS;
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for v in x {
            let s0 = v + 2.0 * w.cos() * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2) / x.len() as f32
    }

    fn play(s: DriftSettings, notes: &[u8], frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut d = Drift::new(16);
        d.set(&s);
        for &n in notes {
            d.note_on(n, 1.0);
        }
        let mut l = vec![0.0f32; frames];
        let mut r = vec![0.0f32; frames];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            d.process(a, b);
        }
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        (l, r)
    }

    fn clean() -> DriftSettings {
        DriftSettings {
            drift: 0.0,
            level2: 0.0,
            cutoff: 20_000.0,
            env_amount: 0.0,
            key: 0.0,
            ..Default::default()
        }
    }

    #[test]
    fn plays_in_tune_and_the_filter_cuts() {
        // A4: 440 Hz, a saw: harmonics at 880, 1320...
        let (l, _) = play(clean(), &[69], 24_000);
        let tail = &l[4800..];
        assert!(energy(tail, 440.0) > 50.0 * energy(tail, 460.0));
        assert!(energy(tail, 1320.0) > 0.03 * energy(tail, 440.0));
        let (dark, _) = play(
            DriftSettings {
                cutoff: 500.0,
                ..clean()
            },
            &[69],
            24_000,
        );
        let t2 = &dark[4800..];
        assert!(
            energy(t2, 1320.0) / energy(t2, 440.0)
                < 0.05 * energy(tail, 1320.0) / energy(tail, 440.0)
        );
    }

    #[test]
    fn every_wave_sounds_and_stays_bounded() {
        for osc1 in 0..6 {
            for shape in [0.0, 0.5, 1.0] {
                let (l, _) = play(
                    DriftSettings {
                        osc1,
                        shape,
                        ladder: osc1 % 2 == 0,
                        res: 0.9,
                        drift: 1.0,
                        noise: 0.2,
                        ..Default::default()
                    },
                    &[48, 55, 60],
                    9600,
                );
                let peak = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(
                    peak > 0.01 && peak < 4.0,
                    "wave {osc1} shape {shape}: {peak}"
                );
            }
        }
    }

    #[test]
    fn stereo_spreads_mono_glides_and_notes_end() {
        let (l, r) = play(
            DriftSettings {
                mode: 2,
                spread: 1.0,
                ..clean()
            },
            &[60],
            9600,
        );
        let diff: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 1.0, "stereo voices differ");
        // Mono with glide: the second note slides from the first.
        let mut d = Drift::new(16);
        d.set(&DriftSettings {
            mode: 1,
            glide_ms: 200.0,
            ..clean()
        });
        d.note_on(48, 1.0);
        d.note_on(60, 1.0);
        assert_eq!(d.voices.iter().filter(|v| v.active()).count(), 1);
        let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
        d.process(&mut l, &mut r);
        assert!(d.voices[0].pitch < 59.0 && d.voices[0].pitch > 48.0);
        d.note_off(60);
        for _ in 0..200 {
            l.fill(0.0);
            r.fill(0.0);
            d.process(&mut l, &mut r);
        }
        assert!(!d.active());
        let d = DriftSettings::default();
        assert_eq!(DriftSettings::from_floats(&d.to_floats()), d);
        let s = DriftSettings::from_floats(&[0.0; DRIFT_FLOATS]);
        assert_eq!(s.osc1, 0);
        assert_eq!(s.amp.attack_ms, 0.1);
    }

    #[test]
    fn band_limited_waves() {
        // The saw's jump is smoothed: no sample far off the naive line except near the wrap.
        let dt = 0.01;
        assert!((saw(0.5, dt) - 0.0).abs() < 1e-6);
        assert!(saw(0.001, dt).abs() < 0.9);
        assert!((pulse(0.25, dt, 0.5) - 1.0).abs() < 1e-5);
        assert!((pulse(0.75, dt, 0.5) + 1.0).abs() < 1e-5);
    }
}
