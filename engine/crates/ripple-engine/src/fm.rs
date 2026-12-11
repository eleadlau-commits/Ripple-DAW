//! FM: a four-operator FM synth. Each operator is a sine with its own frequency (a ratio of the
//! note's, with fine tuning, or a fixed frequency), level, envelope and velocity sensitivity;
//! eleven algorithms wire them (who modulates whom, who is heard); the top operator can feed
//! back on itself; a filter with its own envelope follows, and an LFO adds vibrato.
//!
//! Sources (published descriptions; no code was copied):
//! * FM synthesis is John Chowning's ("The synthesis of complex audio spectra by means of
//!   frequency modulation", JAES 21(7), 1973), as phase modulation of sines, the form Yamaha's
//!   DX and TX instruments used; the algorithms follow the published four-operator algorithm
//!   charts of those instruments (1-8) plus three more common wirings;
//! * operator feedback averages its last two outputs, as described for the DX7 (it stops the
//!   feedback from ringing at Nyquist);
//! * the filter is [`crate::wavetable`]'s TPT state-variable filter (Zavalishin, "The Art of VA
//!   Filter Design", rev. 2.1.2, 2020, ch. 4).

use crate::drift::pick_voice;
use crate::fx2::{flush, note_hz};
use crate::synth::{Adsr, Controls, Env, Rates, Stage};
#[cfg(test)]
use crate::wavetable::svf_tick;
use crate::wavetable::{fast_sine, svf_coefs};
use crate::SAMPLE_RATE;

const FS: f32 = SAMPLE_RATE as f32;
pub const OPS: usize = 4;
pub const ALGORITHMS: usize = 11;
const OP_FLOATS: usize = 10;
pub const FM_FLOATS: usize = 1 + OPS * OP_FLOATS + 13;
const CONTROL: usize = 16;
/// How far a full-level modulator moves its carrier's phase, cycles (a modulation index of
/// about 4.7 radians).
const DEPTH: f32 = 0.75;

/// Per algorithm, per operator (0 = operator 1 .. 3 = operator 4): which operators modulate it
/// (a bit each); and which operators are heard. Modulators always have higher numbers, so the
/// operators run from 4 down to 1.
pub const MODULATORS: [[u8; OPS]; ALGORITHMS] = [
    // 1: 4 → 3 → 2 → 1
    [0b0010, 0b0100, 0b1000, 0],
    // 2: (3 + 4) → 2 → 1
    [0b0010, 0b1100, 0, 0],
    // 3: 3 → 2 → 1, 4 → 1
    [0b1010, 0b0100, 0, 0],
    // 4: 4 → 3 → 1, 2 → 1
    [0b0110, 0, 0b1000, 0],
    // 5: 2 → 1, 4 → 3; heard: 1 and 3
    [0b0010, 0, 0b1000, 0],
    // 6: 4 → 1, 2, 3; heard: 1, 2, 3
    [0b1000, 0b1000, 0b1000, 0],
    // 7: 4 → 3; heard: 1, 2, 3
    [0, 0, 0b1000, 0],
    // 8: all heard (additive)
    [0, 0, 0, 0],
    // 9: 4 → 3 → 2; heard: 1 and 2
    [0, 0b0100, 0b1000, 0],
    // 10: (2 + 3 + 4) → 1
    [0b1110, 0, 0, 0],
    // 11: 4 → 2 and 3, (2 + 3) → 1 (a diamond)
    [0b0110, 0b1000, 0b1000, 0],
];

pub const CARRIERS: [u8; ALGORITHMS] = [
    0b0001, 0b0001, 0b0001, 0b0001, 0b0101, 0b0111, 0b0111, 0b1111, 0b0011, 0b0001, 0b0001,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Operator {
    /// The note's frequency times this (0.5..48), times 1 + fine/1000.
    pub ratio: f32,
    pub fine: f32,
    /// A fixed frequency (Hz) in place of the ratio.
    pub fixed: bool,
    pub freq: f32,
    /// 0..1: a carrier's loudness, a modulator's depth.
    pub level: f32,
    pub env: Adsr,
    /// How much velocity sets its level, 0..1.
    pub velocity: f32,
}

impl Default for Operator {
    fn default() -> Self {
        Self {
            ratio: 1.0,
            fine: 0.0,
            fixed: false,
            freq: 440.0,
            level: 0.0,
            env: Adsr {
                attack_ms: 1.0,
                decay_ms: 800.0,
                sustain: 0.6,
                release_ms: 300.0,
            },
            velocity: 0.5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FmSettings {
    pub algorithm: usize,
    pub ops: [Operator; OPS],
    /// Operator 4's feedback, 0..1.
    pub feedback: f32,
    /// The filter: 0 off, 1 low pass, 2 high pass, 3 band pass; cutoff (Hz), resonance,
    /// envelope amount (-1..1, ±5 octaves) and envelope.
    pub filter: u32,
    pub cutoff: f32,
    pub res: f32,
    pub filter_env: f32,
    pub fenv: Adsr,
    /// Vibrato: rate (Hz) and depth (semitones, 0..2).
    pub lfo_rate: f32,
    pub lfo_pitch: f32,
    /// Glide between notes (ms) and the output (dB).
    pub glide_ms: f32,
    pub gain_db: f32,
}

impl Default for FmSettings {
    fn default() -> Self {
        let op = Operator::default();
        Self {
            algorithm: 0,
            ops: [
                Operator { level: 1.0, ..op },
                Operator {
                    level: 0.35,
                    ratio: 1.0,
                    ..op
                },
                Operator {
                    level: 0.0,
                    ratio: 2.0,
                    ..op
                },
                Operator {
                    level: 0.0,
                    ratio: 3.0,
                    ..op
                },
            ],
            feedback: 0.0,
            filter: 0,
            cutoff: 8000.0,
            res: 0.1,
            filter_env: 0.0,
            fenv: Adsr {
                attack_ms: 1.0,
                decay_ms: 500.0,
                sustain: 0.3,
                release_ms: 300.0,
            },
            lfo_rate: 5.0,
            lfo_pitch: 0.0,
            glide_ms: 0.0,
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

impl FmSettings {
    /// The numbers [`FmSettings::from_floats`] reads back.
    pub fn to_floats(&self) -> [f32; FM_FLOATS] {
        let mut v = [0.0f32; FM_FLOATS];
        v[0] = self.algorithm as f32;
        for (k, op) in self.ops.iter().enumerate() {
            let o = 1 + k * OP_FLOATS;
            v[o..o + OP_FLOATS].copy_from_slice(&[
                op.ratio,
                op.fine,
                op.fixed as u32 as f32,
                op.freq,
                op.level,
                op.env.attack_ms,
                op.env.decay_ms,
                op.env.sustain,
                op.env.release_ms,
                op.velocity,
            ]);
        }
        let t = 1 + OPS * OP_FLOATS;
        let f = &self.fenv;
        v[t..t + 13].copy_from_slice(&[
            self.feedback,
            self.filter as f32,
            self.cutoff,
            self.res,
            self.filter_env,
            f.attack_ms,
            f.decay_ms,
            f.sustain,
            f.release_ms,
            self.lfo_rate,
            self.lfo_pitch,
            self.glide_ms,
            self.gain_db,
        ]);
        v
    }

    /// algorithm, then per operator (4): ratio, fine, fixed, freq (Hz), level, ADSR (4),
    /// velocity; then feedback, filter type (off lp hp bp), cutoff, resonance, filter envelope
    /// amount, filter ADSR (4), LFO rate, LFO pitch, glide (ms), gain (dB).
    pub fn from_floats(v: &[f32]) -> FmSettings {
        if v.len() < FM_FLOATS {
            return FmSettings::default();
        }
        let op = |o: usize| Operator {
            ratio: v[o].clamp(0.5, 48.0),
            fine: v[o + 1].clamp(-1000.0, 1000.0),
            fixed: v[o + 2] != 0.0,
            freq: v[o + 3].clamp(1.0, 20_000.0),
            level: v[o + 4].clamp(0.0, 1.0),
            env: adsr(&v[o + 5..o + 9]),
            velocity: v[o + 9].clamp(0.0, 1.0),
        };
        let t = 1 + OPS * OP_FLOATS;
        FmSettings {
            algorithm: (v[0].max(0.0) as usize).min(ALGORITHMS - 1),
            ops: std::array::from_fn(|k| op(1 + k * OP_FLOATS)),
            feedback: v[t].clamp(0.0, 1.0),
            filter: (v[t + 1].max(0.0) as u32).min(3),
            cutoff: v[t + 2].clamp(20.0, 20_000.0),
            res: v[t + 3].clamp(0.0, 1.0),
            filter_env: v[t + 4].clamp(-1.0, 1.0),
            fenv: adsr(&v[t + 5..t + 9]),
            lfo_rate: v[t + 9].clamp(0.01, 40.0),
            lfo_pitch: v[t + 10].clamp(0.0, 2.0),
            glide_ms: v[t + 11].clamp(0.0, 5000.0),
            gain_db: v[t + 12].clamp(-60.0, 12.0),
        }
    }
}

/// An operator's frequency for a note's.
#[inline]
pub fn op_freq(op: &Operator, note_hz: f32) -> f32 {
    if op.fixed {
        op.freq
    } else {
        note_hz * op.ratio * (1.0 + op.fine * 0.001)
    }
}

/// Voices run side by side in [`Fm::process`].
const LANES: usize = 8;

/// `floor(p)` for |p| < 2^22 without an integer conversion (whose saturating form does not
/// vectorise on SSE2): adding and taking away 1.5 * 2^23 rounds to the nearest whole number.
#[inline(always)]
fn lane_floor(p: f32) -> f32 {
    const BIG: f32 = 12_582_912.0;
    let r = (p + BIG) - BIG;
    if r > p {
        r - 1.0
    } else {
        r
    }
}

/// [`sine`] in a form that vectorises, to the bit: `p - floor(p)` is exactly the remainder
/// `rem_euclid` gives, and 2r - 1, with r in whole 2^-32ths, is the position `fast_sine`
/// works from.
// Not `clamp`: that keeps a NaN, and a NaN must read as the bottom of the range here.
#[allow(clippy::manual_clamp)]
#[inline(always)]
fn lane_sine(p: f32) -> f32 {
    // Far beyond any phase an operator reaches; NaN becomes -2^22 (and so a 0, as in `sine`).
    let p = p.max(-4_194_304.0).min(4_194_304.0);
    let r = p - lane_floor(p);
    // `fast_sine` takes whole 2^-32ths of a cycle: below 2^-9, r has finer steps than that.
    let r = if r < 1.0 / 512.0 {
        lane_floor(r * 4_294_967_296.0) * (1.0 / 4_294_967_296.0)
    } else {
        r
    };
    let x = (r * 2.0 - 1.0).min(1.0);
    let y = 4.0 * x * (1.0 - x.abs());
    -(y * (0.775 + 0.225 * y.abs()))
}

/// Steps an envelope through `out.len()` frames into lane `l`, as [`Env::next`] frame by frame
/// would, the common stages without a branch per frame.
#[inline]
fn env_run(e: &mut Env, r: &Rates, out: &mut [[f32; LANES]], l: usize) {
    let mut i = 0;
    while i < out.len() {
        match e.stage {
            Stage::Sustain => {
                e.level = r.sustain;
                for f in out[i..].iter_mut() {
                    f[l] = r.sustain;
                }
                return;
            }
            Stage::Idle => {
                for f in out[i..].iter_mut() {
                    f[l] = e.level;
                }
                return;
            }
            Stage::Decay => {
                // As `next`, until it settles.
                while i < out.len() {
                    e.level = r.sustain + (e.level - r.sustain) * r.decay;
                    if (e.level - r.sustain).abs() < 1e-4 {
                        e.level = r.sustain;
                        e.stage = Stage::Sustain;
                        out[i][l] = e.level;
                        i += 1;
                        break;
                    }
                    out[i][l] = e.level;
                    i += 1;
                }
            }
            _ => {
                out[i][l] = e.next(r);
                i += 1;
            }
        }
    }
}

/// One control stretch's voices, a lane each (see [`Fm::batch`]).
#[derive(Debug, Clone, Copy)]
struct FmLanes {
    phase: [[f32; LANES]; OPS],
    dt: [[f32; LANES]; OPS],
    lvl: [[f32; LANES]; OPS],
    env: [[[f32; LANES]; CONTROL]; OPS],
    fb: [[f32; LANES]; 2],
    filt: [[f32; LANES]; 4],
    co: [[f32; LANES]; 4],
    /// Scratch: each operator's output, what modulates the one running, what is heard.
    out: [[[f32; LANES]; CONTROL]; OPS],
    pm: [[f32; LANES]; CONTROL],
    heard: [[f32; LANES]; CONTROL],
}

impl Default for FmLanes {
    fn default() -> Self {
        Self {
            phase: [[0.0; LANES]; OPS],
            dt: [[0.0; LANES]; OPS],
            lvl: [[0.0; LANES]; OPS],
            env: [[[0.0; LANES]; CONTROL]; OPS],
            fb: [[0.0; LANES]; 2],
            filt: [[0.0; LANES]; 4],
            co: [[0.0; LANES]; 4],
            out: [[[0.0; LANES]; CONTROL]; OPS],
            pm: [[0.0; LANES]; CONTROL],
            heard: [[0.0; LANES]; CONTROL],
        }
    }
}

/// The state-variable filter ([`svf_tick`]'s arithmetic) on every lane, frame by frame.
#[inline(always)]
fn svf_lanes<const MODE: u8>(
    s1: &mut [f32; LANES],
    s2: &mut [f32; LANES],
    co: &[[f32; LANES]; 4],
    x: &mut [[f32; LANES]],
) {
    let [a0, a1, a2, a3] = co;
    for xs in x.iter_mut() {
        for l in 0..LANES {
            let x = xs[l];
            let (z1, z2) = (s1[l], s2[l]);
            let v3 = x - z2;
            let v1 = a0[l] * z1 + a1[l] * v3;
            let v2 = z2 + a1[l] * z1 + a2[l] * v3;
            s1[l] = 2.0 * v1 - z1;
            s2[l] = 2.0 * v2 - z2;
            xs[l] = match MODE {
                0 => v2,
                1 => x - a3[l] * v1 - v2,
                2 => v1,
                _ => x - a3[l] * v1,
            };
        }
    }
}

#[inline]
fn sine(p: f32) -> f32 {
    fast_sine((p.rem_euclid(1.0) * 4_294_967_296.0) as u32)
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    velocity: f32,
    gate: bool,
    pedal: bool,
    age: u64,
    pitch: f32,
    target: f32,
    phase: [f32; OPS],
    env: [Env; OPS],
    fenv: Env,
    fb: [f32; 2],
    filt: [f32; 4],
}

impl Voice {
    const IDLE: Voice = Voice {
        note: 0,
        velocity: 0.0,
        gate: false,
        pedal: false,
        age: 0,
        pitch: 60.0,
        target: 60.0,
        phase: [0.0; OPS],
        env: [Env::IDLE; OPS],
        fenv: Env::IDLE,
        fb: [0.0; 2],
        filt: [0.0; 4],
    };

    /// Sounding while any heard operator's envelope runs.
    fn active_for(&self, carriers: u8) -> bool {
        (0..OPS).any(|k| carriers & (1 << k) != 0 && self.env[k].stage != Stage::Idle)
    }

    fn release(&mut self) {
        self.gate = false;
        self.pedal = false;
        for e in &mut self.env {
            if e.stage != Stage::Idle {
                e.stage = Stage::Release;
            }
        }
        self.fenv.stage = Stage::Release;
    }
}

#[derive(Debug, Clone)]
pub struct Fm {
    s: FmSettings,
    rates: [Rates; OPS],
    frates: Rates,
    gain: f32,
    voices: Box<[Voice]>,
    clock: u64,
    controls: Controls,
    lfo: f32,
    last: f32,
    lanes: FmLanes,
}

impl Default for Fm {
    fn default() -> Self {
        Self::new(16)
    }
}

impl Fm {
    pub fn new(voices: usize) -> Self {
        let mut f = Self {
            s: FmSettings::default(),
            rates: [Rates::default(); OPS],
            frates: Rates::default(),
            gain: 0.0,
            voices: vec![Voice::IDLE; voices.max(1)].into_boxed_slice(),
            clock: 0,
            controls: Controls::default(),
            lfo: 0.0,
            last: f32::NAN,
            lanes: FmLanes::default(),
        };
        f.set(&FmSettings::default());
        f
    }

    pub fn set(&mut self, s: &FmSettings) {
        self.s = *s;
        self.s.algorithm = s.algorithm.min(ALGORITHMS - 1);
        for (r, op) in self.rates.iter_mut().zip(&s.ops) {
            *r = Rates::of(&op.env);
        }
        self.frates = Rates::of(&s.fenv);
        // Several carriers add up: keep the sum about as loud as one.
        let n = CARRIERS[self.s.algorithm].count_ones().max(1) as f32;
        self.gain = crate::fx::db_to_gain(s.gain_db) / n.sqrt();
    }

    fn carriers(&self) -> u8 {
        CARRIERS[self.s.algorithm]
    }

    pub fn active(&self) -> bool {
        let c = self.carriers();
        self.voices.iter().any(|v| v.active_for(c))
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        self.clock += 1;
        let c = self.carriers();
        let vs = &self.voices;
        let i = pick_voice(
            vs.len(),
            |i| vs[i].active_for(c),
            |i| vs[i].note == note,
            |i| vs[i].gate,
            |i| vs[i].env[0].level,
            |i| vs[i].age,
        );
        let glide = self.s.glide_ms > 0.0 && self.last.is_finite();
        let last = self.last;
        let v = &mut self.voices[i];
        if !v.active_for(c) {
            *v = Voice::IDLE;
            v.pitch = if glide { last } else { note as f32 };
        }
        v.note = note;
        v.target = note as f32;
        if !glide {
            v.pitch = note as f32;
        }
        v.velocity = velocity.clamp(0.0, 1.0);
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        for e in &mut v.env {
            e.stage = Stage::Attack;
        }
        v.fenv.stage = Stage::Attack;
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
        for v in self.voices.iter_mut() {
            v.release();
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let n = left.len().min(right.len());
        if !self.active() {
            return false;
        }
        let s = self.s;
        let carriers = CARRIERS[s.algorithm];
        let bend = crate::dsp::bend_semitones(self.controls.bend, 0.0, 0.0);
        let vib_amt = s.lfo_pitch + self.controls.modulation * 0.5;
        let glide = if s.glide_ms > 0.0 {
            1.0 - (-(CONTROL as f32) / (s.glide_ms * 0.001 * FS)).exp()
        } else {
            1.0
        };
        let mut c0 = 0;
        while c0 < n {
            let m = (n - c0).min(CONTROL);
            let vib = sine(self.lfo) * vib_amt;
            self.lfo = (self.lfo + m as f32 * s.lfo_rate / FS).fract();
            // The sounding voices, LANES at a time, in voice order (so each frame's sum adds
            // them up in the same order as one voice after another would).
            let mut idx = [0u16; LANES];
            let mut count = 0;
            for vi in 0..self.voices.len() {
                if self.voices[vi].active_for(carriers) {
                    idx[count] = vi as u16;
                    count += 1;
                    if count == LANES {
                        self.batch(
                            &idx,
                            &mut left[c0..c0 + m],
                            &mut right[c0..c0 + m],
                            [bend, vib],
                            glide,
                        );
                        count = 0;
                    }
                }
            }
            if count > 0 {
                self.batch(
                    &idx[..count],
                    &mut left[c0..c0 + m],
                    &mut right[c0..c0 + m],
                    [bend, vib],
                    glide,
                );
            }
            c0 += m;
        }
        true
    }

    /// One control stretch (at most [`CONTROL`] frames) of up to [`LANES`] voices side by side:
    /// every lane does the arithmetic the voice-by-voice loop ([`Fm::process_reference`] in the
    /// tests) does for its voice, so the compiler can run the lanes as vectors. The envelopes,
    /// which branch per stage, are stepped per voice first.
    fn batch(
        &mut self,
        idx: &[u16],
        left: &mut [f32],
        right: &mut [f32],
        shift: [f32; 2],
        glide: f32,
    ) {
        let s = self.s;
        let m = left.len().min(right.len()).min(CONTROL);
        let alg = s.algorithm;
        let mods = MODULATORS[alg];
        let carriers = CARRIERS[alg];
        let fb_amt = s.feedback * 0.25;
        let gain = self.gain;
        let Fm {
            lanes: b,
            voices,
            rates,
            frates,
            ..
        } = self;
        // Whether each operator runs: one whose level is 0 and is not heard is skipped (its
        // phase held), as in the voice-by-voice loop. A voice's level is 0 only when the
        // operator's is (velocities are above 0), so this is the same for every lane.
        let on: [bool; OPS] =
            std::array::from_fn(|k| !(s.ops[k].level == 0.0 && carriers & (1 << k) == 0));
        // Lanes without a voice: silent and still (their output is not used).
        for l in idx.len()..LANES {
            for k in 0..OPS {
                (b.phase[k][l], b.dt[k][l], b.lvl[k][l]) = (0.0, 0.0, 0.0);
                for f in b.env[k][..m].iter_mut() {
                    f[l] = 0.0;
                }
            }
            for q in b.fb.iter_mut().chain(&mut b.filt).chain(&mut b.co) {
                q[l] = 0.0;
            }
        }
        for (l, &vi) in idx.iter().enumerate() {
            let v = &mut voices[vi as usize];
            v.pitch += (v.target - v.pitch) * glide;
            let hz = note_hz(v.pitch + shift[0] + shift[1]);
            for k in 0..OPS {
                let op = &s.ops[k];
                b.lvl[k][l] = op.level * (1.0 - op.velocity + op.velocity * v.velocity);
                b.dt[k][l] = op_freq(op, hz) / FS;
                b.phase[k][l] = v.phase[k];
            }
            if s.filter > 0 {
                let oct = s.filter_env * 5.0 * v.fenv.level;
                let c = svf_coefs((s.cutoff * oct.exp2()).clamp(20.0, 0.45 * FS), s.res * 0.95);
                for (q, cq) in b.co.iter_mut().zip(c) {
                    q[l] = cq;
                }
            }
            for _ in 0..m {
                v.fenv.next(frates);
            }
            b.fb[0][l] = v.fb[0];
            b.fb[1][l] = v.fb[1];
            for (q, f) in b.filt.iter_mut().zip(v.filt) {
                q[l] = f;
            }
        }
        // The envelopes. While every voice's is decaying or holding (most of the time), all
        // lanes step together: a held level is the sustain, which the decay step leaves as it
        // is, so both are one formula, and the step that settles snaps to the sustain as
        // `Env::next` does. Otherwise voice by voice.
        for k in 0..OPS {
            let r = &rates[k];
            let steady = idx.iter().all(|&vi| {
                matches!(
                    voices[vi as usize].env[k].stage,
                    Stage::Decay | Stage::Sustain
                )
            });
            if steady {
                let mut lv = [r.sustain; LANES];
                for (l, &vi) in idx.iter().enumerate() {
                    let e = &voices[vi as usize].env[k];
                    // A held level is the sustain as it is now (it may just have changed).
                    if e.stage == Stage::Decay {
                        lv[l] = e.level;
                    }
                }
                let (sus, dec) = (r.sustain, r.decay);
                for f in b.env[k][..m].iter_mut() {
                    for v in lv.iter_mut() {
                        let y = sus + (*v - sus) * dec;
                        *v = if (y - sus).abs() < 1e-4 { sus } else { y };
                    }
                    *f = lv;
                }
                for (l, &vi) in idx.iter().enumerate() {
                    let e = &mut voices[vi as usize].env[k];
                    e.level = lv[l];
                    if lv[l] == sus {
                        e.stage = Stage::Sustain;
                    }
                }
            } else {
                for (l, &vi) in idx.iter().enumerate() {
                    env_run(&mut voices[vi as usize].env[k], r, &mut b.env[k][..m], l);
                }
            }
        }
        // Operator by operator, from 4 down to 1 (modulators always have higher numbers, so
        // everything an operator hears is done before it), each over the whole stretch.
        let heard = &mut b.heard[..m];
        heard.fill([0.0; LANES]);
        for k in (0..OPS).rev() {
            if !on[k] {
                b.out[k][..m].fill([0.0; LANES]);
                continue;
            }
            let pm = &mut b.pm[..m];
            pm.fill([0.0; LANES]);
            for (j, out) in b.out.iter().enumerate() {
                if mods[k] & (1 << j) != 0 {
                    for (p, o) in pm.iter_mut().zip(&out[..m]) {
                        for l in 0..LANES {
                            p[l] += o[l];
                        }
                    }
                }
            }
            let (mut ph, dt, lvl) = (b.phase[k], b.dt[k], b.lvl[k]);
            let (env, out) = (&b.env[k][..m], &mut b.out[k][..m]);
            if k == OPS - 1 && fb_amt > 0.0 {
                let [mut f0, mut f1] = b.fb;
                for ((o, p), e) in out.iter_mut().zip(pm.iter()).zip(env) {
                    let mut y = [0.0f32; LANES];
                    for l in 0..LANES {
                        let pm = p[l] + fb_amt * (f0[l] + f1[l]);
                        y[l] = lane_sine(ph[l] + DEPTH * pm) * e[l] * lvl[l];
                        let q = ph[l] + dt[l];
                        ph[l] = if q >= 1.0 { q - lane_floor(q) } else { q };
                    }
                    f1 = f0;
                    f0 = y;
                    *o = y;
                }
                b.fb = [f0, f1];
            } else {
                for ((o, p), e) in out.iter_mut().zip(pm.iter()).zip(env) {
                    for l in 0..LANES {
                        o[l] = lane_sine(ph[l] + DEPTH * p[l]) * e[l] * lvl[l];
                        let q = ph[l] + dt[l];
                        ph[l] = if q >= 1.0 { q - lane_floor(q) } else { q };
                    }
                }
                if k == OPS - 1 {
                    let [f0, f1] = &mut b.fb;
                    if let (Some(a), Some(z)) = (out.last(), out.len().checked_sub(2)) {
                        *f1 = out[z];
                        *f0 = *a;
                    } else if let Some(a) = out.last() {
                        *f1 = *f0;
                        *f0 = *a;
                    }
                }
            }
            b.phase[k] = ph;
            if carriers & (1 << k) != 0 {
                for (h, o) in heard.iter_mut().zip(out.iter()) {
                    for l in 0..LANES {
                        h[l] += o[l];
                    }
                }
            }
        }
        if s.filter > 0 {
            let [s1, s2, _, _] = &mut b.filt;
            match s.filter - 1 {
                0 => svf_lanes::<0>(s1, s2, &b.co, heard),
                1 => svf_lanes::<1>(s1, s2, &b.co, heard),
                2 => svf_lanes::<2>(s1, s2, &b.co, heard),
                _ => svf_lanes::<3>(s1, s2, &b.co, heard),
            }
        }
        let used = idx.len();
        for ((h, l), r) in heard.iter().zip(left.iter_mut()).zip(right.iter_mut()) {
            let (mut sl, mut sr) = (*l, *r);
            for v in &h[..used] {
                let y = v * gain;
                sl += y;
                sr += y;
            }
            *l = sl;
            *r = sr;
        }
        for (l, &vi) in idx.iter().enumerate() {
            let v = &mut voices[vi as usize];
            for k in 0..OPS {
                v.phase[k] = b.phase[k][l];
            }
            v.fb = [b.fb[0][l], b.fb[1][l]];
            for (f, q) in v.filt.iter_mut().zip(&b.filt) {
                *f = q[l];
            }
            for f in v.filt.iter_mut().chain(v.fb.iter_mut()) {
                flush(f);
            }
        }
    }

    /// The voice-by-voice loop the batched one replaced, kept to check it against.
    #[cfg(test)]
    pub(crate) fn process_reference(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let n = left.len().min(right.len());
        if !self.active() {
            return false;
        }
        let s = self.s;
        let alg = s.algorithm;
        let mods = MODULATORS[alg];
        let carriers = CARRIERS[alg];
        let bend = crate::dsp::bend_semitones(self.controls.bend, 0.0, 0.0);
        let vib_amt = s.lfo_pitch + self.controls.modulation * 0.5;
        let glide = if s.glide_ms > 0.0 {
            1.0 - (-(CONTROL as f32) / (s.glide_ms * 0.001 * FS)).exp()
        } else {
            1.0
        };
        let fb_amt = s.feedback * 0.25;
        let mut c0 = 0;
        while c0 < n {
            let m = (n - c0).min(CONTROL);
            let vib = sine(self.lfo) * vib_amt;
            self.lfo = (self.lfo + m as f32 * s.lfo_rate / FS).fract();
            for v in self.voices.iter_mut().filter(|v| v.active_for(carriers)) {
                v.pitch += (v.target - v.pitch) * glide;
                let hz = note_hz(v.pitch + bend + vib);
                let mut dt = [0.0f32; OPS];
                let mut lvl = [0.0f32; OPS];
                for k in 0..OPS {
                    let op = &s.ops[k];
                    dt[k] = op_freq(op, hz) / FS;
                    lvl[k] = op.level * (1.0 - op.velocity + op.velocity * v.velocity);
                }
                let filter = if s.filter > 0 {
                    let oct = s.filter_env * 5.0 * v.fenv.level;
                    Some(svf_coefs(
                        (s.cutoff * oct.exp2()).clamp(20.0, 0.45 * FS),
                        s.res * 0.95,
                    ))
                } else {
                    None
                };
                for i in c0..c0 + m {
                    let mut out = [0.0f32; OPS];
                    let mut heard = 0.0f32;
                    for k in (0..OPS).rev() {
                        let e = v.env[k].next(&self.rates[k]);
                        if lvl[k] == 0.0 && carriers & (1 << k) == 0 {
                            continue;
                        }
                        let mut pm = 0.0;
                        let mask = mods[k];
                        if mask != 0 {
                            for (j, o) in out.iter().enumerate() {
                                if mask & (1 << j) != 0 {
                                    pm += *o;
                                }
                            }
                        }
                        if k == OPS - 1 && fb_amt > 0.0 {
                            pm += fb_amt * (v.fb[0] + v.fb[1]);
                        }
                        let y = sine(v.phase[k] + DEPTH * pm) * e * lvl[k];
                        if k == OPS - 1 {
                            v.fb = [y, v.fb[0]];
                        }
                        out[k] = y;
                        if carriers & (1 << k) != 0 {
                            heard += y;
                        }
                        v.phase[k] += dt[k];
                        if v.phase[k] >= 1.0 {
                            v.phase[k] -= v.phase[k].floor();
                        }
                    }
                    v.fenv.next(&self.frates);
                    if let Some(c) = &filter {
                        heard = svf_tick(&mut v.filt, heard, c, (s.filter - 1) as u8);
                    }
                    let y = heard * self.gain;
                    left[i] += y;
                    right[i] += y;
                }
                for f in v.filt.iter_mut().chain(v.fb.iter_mut()) {
                    flush(f);
                }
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

    fn held() -> Adsr {
        Adsr {
            attack_ms: 0.1,
            decay_ms: 10.0,
            sustain: 1.0,
            release_ms: 50.0,
        }
    }

    fn play(s: FmSettings, note: u8, frames: usize) -> Vec<f32> {
        let mut f = Fm::new(8);
        f.set(&s);
        f.note_on(note, 1.0);
        let mut l = vec![0.0f32; frames];
        let mut r = vec![0.0f32; frames];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            f.process(a, b);
        }
        assert!(l.iter().all(|v| v.is_finite()));
        l
    }

    fn ops(levels: [f32; 4], ratios: [f32; 4]) -> [Operator; 4] {
        std::array::from_fn(|k| Operator {
            ratio: ratios[k],
            level: levels[k],
            env: held(),
            velocity: 0.0,
            ..Operator::default()
        })
    }

    #[test]
    fn additive_algorithm_makes_only_its_partials() {
        // Algorithm 8: every operator heard, none modulating. A3 = 220 Hz at ratios 1..4.
        let s = FmSettings {
            algorithm: 7,
            ops: ops([1.0, 0.5, 0.5, 0.5], [1.0, 2.0, 3.0, 4.0]),
            ..Default::default()
        };
        let y = play(s, 57, 24_000);
        let t = &y[2400..];
        for f in [220.0, 440.0, 660.0, 880.0] {
            assert!(energy(t, f) > 1e-4, "{f}");
        }
        // Nothing between them (no sidebands).
        assert!(energy(t, 330.0) < 1e-3 * energy(t, 220.0));
        assert!(energy(t, 1100.0) < 1e-3 * energy(t, 220.0));
    }

    #[test]
    fn modulation_makes_sidebands_at_the_modulators_spacing() {
        // Algorithm 1 with only 2 → 1 sounding: carrier 220 Hz, modulator ratio 3 (660 Hz):
        // sidebands at 220 ± 660k: 880, 1540 (and -440 → 440 reflected).
        let s = FmSettings {
            algorithm: 0,
            ops: ops([1.0, 0.5, 0.0, 0.0], [1.0, 3.0, 1.0, 1.0]),
            ..Default::default()
        };
        let y = play(s, 57, 24_000);
        let t = &y[2400..];
        assert!(energy(t, 880.0) > 0.01 * energy(t, 220.0));
        assert!(energy(t, 440.0) > 0.01 * energy(t, 220.0));
        assert!(
            energy(t, 660.0) < 1e-3 * energy(t, 220.0),
            "no partial at the modulator itself"
        );
        // Without modulation: a pure sine.
        let plain = play(
            FmSettings {
                ops: ops([1.0, 0.0, 0.0, 0.0], [1.0, 3.0, 1.0, 1.0]),
                ..s
            },
            57,
            24_000,
        );
        assert!(energy(&plain[2400..], 880.0) < 1e-4 * energy(&plain[2400..], 220.0));
    }

    #[test]
    fn feedback_adds_harmonics_and_every_algorithm_sounds() {
        let base = FmSettings {
            algorithm: 7,
            ops: ops([0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]),
            ..Default::default()
        };
        let clean = play(base, 57, 12_000);
        let fed = play(
            FmSettings {
                feedback: 1.0,
                ..base
            },
            57,
            12_000,
        );
        let h2 = |y: &[f32]| energy(&y[2400..], 440.0) / energy(&y[2400..], 220.0);
        assert!(h2(&fed) > 100.0 * h2(&clean).max(1e-9));
        for algorithm in 0..ALGORITHMS {
            let y = play(
                FmSettings {
                    algorithm,
                    ops: ops([0.8, 0.6, 0.5, 0.4], [1.0, 2.0, 3.0, 0.5]),
                    feedback: 0.5,
                    filter: (algorithm % 2) as u32,
                    ..Default::default()
                },
                60,
                4800,
            );
            let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.01 && peak < 2.0, "algorithm {algorithm}: {peak}");
        }
        // Every algorithm's modulators have higher numbers than what they modulate.
        for (a, ms) in MODULATORS.iter().enumerate() {
            for (k, m) in ms.iter().enumerate() {
                assert_eq!(m & ((1 << (k + 1)) - 1), 0, "algorithm {a}, operator {k}");
            }
            assert!(CARRIERS[a] & 1 != 0);
        }
    }

    /// Runs two copies of one synth side by side, the batched loop and the voice-by-voice one,
    /// through the same events (odd block sizes, bend and mod wheel halfway), and returns the
    /// largest difference and the peak.
    fn batched_against_reference(
        s: FmSettings,
        voices: usize,
        notes: &[(usize, u8, f32)],
        change: Option<(usize, FmSettings)>,
    ) -> (f32, f32) {
        let (mut a, mut b) = (Fm::new(voices), Fm::new(voices));
        a.set(&s);
        b.set(&s);
        let blocks = [128usize, 37, 64, 1, 200, 16, 17, 96];
        let (mut worst, mut peak) = (0.0f32, 0.0f32);
        let mut t = 0;
        for k in 0..400 {
            let n = blocks[k % blocks.len()];
            for &(at, note, vel) in notes {
                if at >= t && at < t + n {
                    for f in [&mut a, &mut b] {
                        if vel > 0.0 {
                            f.note_on(note, vel);
                        } else {
                            f.note_off(note);
                        }
                    }
                }
            }
            if let Some((at, c)) = change {
                if at >= t && at < t + n {
                    a.set(&c);
                    b.set(&c);
                }
            }
            if k == 150 {
                for f in [&mut a, &mut b] {
                    f.control(crate::EventKind::Bend, 0, 0.4);
                    f.control(crate::EventKind::Cc, 1, 0.7);
                }
            }
            let (mut la, mut ra) = (vec![0.01f32; n], vec![-0.02f32; n]);
            let (mut lb, mut rb) = (la.clone(), ra.clone());
            let sa = a.process(&mut la, &mut ra);
            let sb = b.process_reference(&mut lb, &mut rb);
            assert_eq!(sa, sb, "sounding at block {k}");
            for i in 0..n {
                worst = worst.max((la[i] - lb[i]).abs()).max((ra[i] - rb[i]).abs());
                peak = peak.max(lb[i].abs());
            }
            t += n;
        }
        (worst, peak)
    }

    #[test]
    fn the_batched_voice_loop_sounds_like_the_voice_by_voice_one() {
        let env = |a: f32, d: f32, s: f32, r: f32| Adsr {
            attack_ms: a,
            decay_ms: d,
            sustain: s,
            release_ms: r,
        };
        let mut patches = Vec::new();
        for algorithm in 0..ALGORITHMS {
            let mut s = FmSettings {
                algorithm,
                feedback: [0.0, 0.3, 0.9][algorithm % 3],
                filter: (algorithm % 4) as u32,
                filter_env: 0.5,
                res: 0.6,
                lfo_pitch: 0.3,
                glide_ms: if algorithm == 4 { 80.0 } else { 0.0 },
                ..Default::default()
            };
            for (k, op) in s.ops.iter_mut().enumerate() {
                op.level = [0.9, 0.6, 0.0, 0.5][(k + algorithm) % 4];
                op.ratio = [1.0, 2.0, 3.5, 0.5][(k * 3 + algorithm) % 4];
                op.fine = 3.0 * k as f32;
                op.velocity = [0.0, 0.5, 1.0, 0.3][k];
                op.env = env(
                    1.0 + 3.0 * k as f32,
                    60.0 + 100.0 * k as f32,
                    0.2 * k as f32,
                    40.0,
                );
            }
            s.ops[3].fixed = algorithm % 5 == 2;
            s.ops[3].freq = 1234.0;
            patches.push(s);
        }
        let notes: Vec<(usize, u8, f32)> = (0..12)
            .map(|i| (i * 700, 36 + (i * 7 % 40) as u8, 0.2 + 0.07 * i as f32))
            .chain((0..6).map(|i| (9000 + i * 1300, 36 + (i * 14 % 40) as u8, 0.0)))
            .chain([(20_000, 60, 1.0), (20_500, 61, 0.5)])
            .collect();
        for (p, s) in patches.iter().enumerate() {
            for voices in [3, 16] {
                // Halfway, the sustain and an operator's level change under held notes.
                let mut c = *s;
                c.ops[1].env.sustain = 0.9;
                c.ops[0].level = 0.4;
                c.feedback = 0.5;
                let (worst, peak) =
                    batched_against_reference(*s, voices, &notes, Some((14_000, c)));
                assert!(peak > 0.01, "patch {p} is silent");
                // Every lane does its voice's arithmetic in the same order: the same to the bit.
                assert!(
                    worst == 0.0,
                    "patch {p}, {voices} voices: {worst} against a peak of {peak}"
                );
            }
        }
    }

    #[test]
    fn notes_release_and_settings_read() {
        let mut f = Fm::new(4);
        f.set(&FmSettings {
            ops: ops([1.0, 0.3, 0.0, 0.0], [1.0, 2.0, 1.0, 1.0]),
            ..Default::default()
        });
        f.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
        assert!(f.process(&mut l, &mut r));
        f.note_off(60);
        for _ in 0..200 {
            f.process(&mut l, &mut r);
        }
        assert!(!f.active());
        let d = FmSettings::default();
        assert_eq!(FmSettings::from_floats(&d.to_floats()), d);
        let mut v = [0.0f32; FM_FLOATS];
        v[0] = 30.0;
        v[1] = 100.0; // operator 1's ratio
        let s = FmSettings::from_floats(&v);
        assert_eq!(s.algorithm, ALGORITHMS - 1);
        assert_eq!(s.ops[0].ratio, 48.0);
        assert_eq!(
            op_freq(
                &Operator {
                    fixed: true,
                    freq: 100.0,
                    ..Operator::default()
                },
                440.0
            ),
            100.0
        );
    }
}
