//! Ripple's second synth: **Wavetable**. Two wavetable oscillators that morph through their
//! table's frames, each with up to eight unison voices (detuned and spread across the stereo
//! field), a sub sine and noise; two filters (a zero-delay-feedback state-variable filter or a
//! four-pole ladder) in series or in parallel; three envelopes, two LFOs and an eight-slot
//! modulation matrix. Voices are made up front (how many is up to the engine's `Config`);
//! nothing allocates once it exists.
//!
//! Tables are band-limited *mipmaps*, made on the control side ([`Wavetable`]): every frame is
//! kept at [`LEVELS`] levels, level `k` holding harmonics `1..=1024 >> k` (cut in the frequency
//! domain with an FFT), and a note reads the richest level whose top harmonic stays below
//! `FS - 20 kHz`, so whatever folds over Nyquist lands above hearing. References (ideas and
//! equations, no code copied):
//!
//! * mipmapped wavetables: T. Stilson & J. Smith, "Alias-Free Digital Synthesis of Classic
//!   Analog Waveforms" (ICMC 1996), and Nigel Redmon's EarLevel Engineering wavetable
//!   oscillator articles (2012);
//! * the filters: Vadim Zavalishin, "The Art of VA Filter Design" (Native Instruments, rev.
//!   2.1.2, 2020): the TPT state-variable filter (ch. 4) and the TPT ladder with its zero-delay
//!   feedback solved in closed form (ch. 5); and Andrew Simper's (Cytomic) "Solving the
//!   continuous SVF equations using trapezoidal integration" (2013).

use crate::synth::{note_hz, Adsr, Controls, Env, Rates, Stage, SWAY};
use crate::SAMPLE_RATE;
use std::sync::Arc;

const FS: f32 = SAMPLE_RATE as f32;
/// Samples in one frame (one cycle) of a table: the size Serum-style wavetable files use.
pub const TABLE: usize = 2048;
/// A level's samples: the frame and one more (the first again), so reading `i + 1` never wraps.
const STRIDE: usize = TABLE + 1;
/// Mip levels: level `k` keeps harmonics `1..=TOP >> k`.
pub const LEVELS: usize = 11;
const TOP: usize = TABLE / 2;
/// The most frames a table keeps (longer files are thinned evenly).
pub const MAX_FRAMES: usize = 64;
/// Unison voices per oscillator at most.
pub const UNISON: usize = 8;
/// Modulation matrix slots.
pub const MODS: usize = 8;
/// Coefficients and modulation are worked out once per this many frames.
const CONTROL: usize = 16;
/// The longest stretch [`WavetableSynth::process`] renders at once (longer ones are split).
const MAX_RUN: usize = 1024;
/// A harmonic may sit up to here: above Nyquist it folds back, but to above 20 kHz.
const ALIAS_FREE_HZ: f32 = FS - 20_000.0;

// ---- Tables ----

/// One wavetable: up to [`MAX_FRAMES`] single-cycle frames, each at [`LEVELS`] band limits.
/// Made on the control side and shared by `Arc`; the engine hands a replaced one back.
#[derive(Debug, Clone)]
pub struct Wavetable {
    frames: usize,
    /// Frame-major: frame `f`, level `k` starts at `(f * LEVELS + k) * STRIDE`.
    data: Vec<f32>,
}

/// The built-in tables, by index (the page names them `WAVETABLES` in core/lite.js).
pub const BUILTINS: [&str; 6] = ["basic", "pwm", "formant", "harmonics", "sync", "fold"];

/// The mip level a note stepping `dt` cycles a frame reads: the richest one whose top
/// harmonic stays at or below [`ALIAS_FREE_HZ`].
pub fn level_for(dt: f32) -> usize {
    let f = dt.abs() * FS;
    if f <= 0.0 {
        return 0;
    }
    // Harmonics allowed, and the first level with no more than that.
    let allowed = ALIAS_FREE_HZ / f;
    let mut k = 0;
    while k + 1 < LEVELS && (TOP >> k) as f32 > allowed {
        k += 1;
    }
    k
}

impl Wavetable {
    /// How many frames it has.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Frame `f` at level `k`: `TABLE + 1` samples.
    #[inline(always)]
    fn level(&self, f: usize, k: usize) -> &[f32] {
        let at = (f * LEVELS + k) * STRIDE;
        &self.data[at..at + STRIDE]
    }

    /// One built-in table (an index into [`BUILTINS`]; past the end, the first).
    pub fn builtin(index: usize) -> Wavetable {
        let n = TOP;
        match BUILTINS.get(index).copied().unwrap_or("basic") {
            // Sine, triangle, saw, square: the classic shapes, morphing one into the next.
            "basic" => {
                let shapes: [fn(usize) -> f32; 4] = [
                    |k| (k == 1) as u8 as f32,
                    |k| {
                        if k % 2 == 1 {
                            let s = if (k / 2) % 2 == 0 { 1.0 } else { -1.0 };
                            s * 8.0 / (std::f32::consts::PI * k as f32).powi(2)
                        } else {
                            0.0
                        }
                    },
                    |k| 2.0 / (std::f32::consts::PI * k as f32),
                    |k| {
                        if k % 2 == 1 {
                            4.0 / (std::f32::consts::PI * k as f32)
                        } else {
                            0.0
                        }
                    },
                ];
                Self::from_harmonics(&shapes.map(|s| (1..=n).map(s).collect::<Vec<_>>()))
            }
            // A pulse narrowing from square to a thin spike.
            "pwm" => Self::from_cycles(16, |f, t| {
                let width = 0.5 - 0.45 * f;
                if t < width {
                    1.0
                } else {
                    -1.0
                }
            }),
            // A saw through two formant peaks that glide through the vowels a, e, i, o, u.
            "formant" => {
                const VOWELS: [(f32, f32); 5] = [
                    (800.0, 1150.0),
                    (400.0, 1600.0),
                    (270.0, 2300.0),
                    (450.0, 800.0),
                    (325.0, 700.0),
                ];
                let frames: Vec<Vec<f32>> = (0..16)
                    .map(|i| {
                        let x = i as f32 / 15.0 * 4.0;
                        let (a, b) = (x.floor() as usize, (x.floor() as usize + 1).min(4));
                        let t = x - a as f32;
                        let f1 = VOWELS[a].0 + (VOWELS[b].0 - VOWELS[a].0) * t;
                        let f2 = VOWELS[a].1 + (VOWELS[b].1 - VOWELS[a].1) * t;
                        // As if the cycle were 110 Hz: harmonic k sits at 110 k Hz.
                        (1..=n)
                            .map(|k| {
                                let hz = 110.0 * k as f32;
                                let peak = |c: f32, w: f32| 1.0 / (1.0 + ((hz - c) / w).powi(2));
                                (peak(f1, 90.0) + 0.7 * peak(f2, 120.0) + 0.02) / k as f32
                            })
                            .collect()
                    })
                    .collect();
                Self::from_harmonics(&frames)
            }
            // The harmonic series building up: frame i holds harmonics 1..=2^(i/3), each 1/k.
            "harmonics" => {
                let frames: Vec<Vec<f32>> = (0..24)
                    .map(|i| {
                        let top = 2f32.powf(i as f32 / 3.0).round() as usize;
                        (1..=n)
                            .map(|k| if k <= top { 1.0 / k as f32 } else { 0.0 })
                            .collect()
                    })
                    .collect();
                Self::from_harmonics(&frames)
            }
            // Hard sync: a saw restarted each cycle, its own pitch rising up to four octaves.
            "sync" => Self::from_cycles(16, |f, t| {
                let ratio = 2f32.powf(4.0 * f);
                let p = t * ratio;
                2.0 * (p - p.floor()) - 1.0
            }),
            // A sine folded back on itself harder and harder.
            _ => Self::from_cycles(16, |f, t| {
                let drive = 1.0 + 7.0 * f;
                (drive * (t * std::f32::consts::TAU).sin() * std::f32::consts::FRAC_PI_2).sin()
            }),
        }
    }

    /// Built-in table `index`, made the first time it is asked for and shared from then on
    /// (control side only: the first call builds it). `None` for no such table.
    pub fn shared(index: usize) -> Option<Arc<Wavetable>> {
        static TABLES: [std::sync::OnceLock<Arc<Wavetable>>; BUILTINS.len()] =
            [const { std::sync::OnceLock::new() }; BUILTINS.len()];
        let cell = TABLES.get(index)?;
        Some(
            cell.get_or_init(|| Arc::new(Wavetable::builtin(index)))
                .clone(),
        )
    }

    /// A table of `frames` cycles, `wave(f, t)` giving frame `f` (0..1 across the table) at
    /// phase `t` (0..1).
    fn from_cycles(frames: usize, wave: impl Fn(f32, f32) -> f32) -> Wavetable {
        let mut samples = vec![0.0f32; frames * TABLE];
        for f in 0..frames {
            let x = f as f32 / (frames - 1).max(1) as f32;
            for (i, s) in samples[f * TABLE..(f + 1) * TABLE].iter_mut().enumerate() {
                *s = wave(x, i as f32 / TABLE as f32);
            }
        }
        Self::from_samples(&samples)
    }

    /// A table from audio: consecutive single cycles of [`TABLE`] samples (a wavetable WAV).
    /// Fewer than `TABLE` samples are taken as one cycle, stretched to fit; a remainder is
    /// dropped; more than [`MAX_FRAMES`] cycles are thinned evenly. Silence gives one silent frame.
    pub fn from_samples(samples: &[f32]) -> Wavetable {
        let mut cycles: Vec<&[f32]> = samples
            .as_chunks::<TABLE>()
            .0
            .iter()
            .map(|c| &c[..])
            .collect();
        let stretched;
        if cycles.is_empty() {
            // One short cycle, read across a whole frame.
            let len = samples.len().max(1);
            stretched = (0..TABLE)
                .map(|i| {
                    let p = i as f32 * len as f32 / TABLE as f32;
                    let a = p as usize;
                    let t = p - a as f32;
                    let x = |j: usize| samples.get(j % len).copied().unwrap_or(0.0);
                    x(a) + (x(a + 1) - x(a)) * t
                })
                .collect::<Vec<f32>>();
            cycles.push(&stretched);
        }
        let picked: Vec<&[f32]> = if cycles.len() > MAX_FRAMES {
            (0..MAX_FRAMES)
                .map(|i| cycles[i * (cycles.len() - 1) / (MAX_FRAMES - 1)])
                .collect()
        } else {
            cycles
        };
        let mut b = Builder::new(picked.len());
        for (f, c) in picked.iter().enumerate() {
            b.re.copy_from_slice(c);
            b.im.fill(0.0);
            crate::master::fft(&mut b.re, &mut b.im);
            b.levels(f);
        }
        b.finish()
    }

    /// A table from each frame's harmonic amplitudes (sine phase; index 0 is harmonic 1).
    fn from_harmonics(frames: &[Vec<f32>]) -> Wavetable {
        let mut b = Builder::new(frames.len());
        let half = TABLE as f32 / 2.0;
        for (f, h) in frames.iter().enumerate() {
            b.re.fill(0.0);
            b.im.fill(0.0);
            // a sin(2 pi k t) is -a/2 i at bin k and +a/2 i at bin N - k (times N, unscaled).
            for (i, a) in h.iter().enumerate().take(TOP) {
                let k = i + 1;
                b.im[k] = -a * half;
                if k < TOP {
                    b.im[TABLE - k] = a * half;
                }
            }
            b.levels(f);
        }
        b.finish()
    }
}

/// Builds a table frame by frame from each frame's spectrum.
struct Builder {
    re: Vec<f32>,
    im: Vec<f32>,
    level_re: Vec<f32>,
    level_im: Vec<f32>,
    table: Wavetable,
}

impl Builder {
    fn new(frames: usize) -> Self {
        let frames = frames.clamp(1, MAX_FRAMES);
        Self {
            re: vec![0.0; TABLE],
            im: vec![0.0; TABLE],
            level_re: vec![0.0; TABLE],
            level_im: vec![0.0; TABLE],
            table: Wavetable {
                frames,
                data: vec![0.0; frames * LEVELS * STRIDE],
            },
        }
    }

    /// Frame `f`'s levels from the spectrum in `re`/`im` (unscaled forward FFT), each cut at
    /// its top harmonic, without DC; then the frame is brought to a peak of 1.
    fn levels(&mut self, f: usize) {
        for k in 0..LEVELS {
            let top = TOP >> k;
            self.level_re.fill(0.0);
            self.level_im.fill(0.0);
            for h in 1..=top.min(TOP - 1) {
                self.level_re[h] = self.re[h];
                self.level_im[h] = self.im[h];
                self.level_re[TABLE - h] = self.re[TABLE - h];
                self.level_im[TABLE - h] = self.im[TABLE - h];
            }
            if top >= TOP {
                self.level_re[TOP] = self.re[TOP];
            }
            // The inverse FFT by conjugation: ifft(X) = conj(fft(conj(X))) / N.
            for v in self.level_im.iter_mut() {
                *v = -*v;
            }
            crate::master::fft(&mut self.level_re, &mut self.level_im);
            let at = (f * LEVELS + k) * STRIDE;
            let out = &mut self.table.data[at..at + STRIDE];
            for (o, r) in out.iter_mut().zip(&self.level_re) {
                *o = r / TABLE as f32;
            }
            out[TABLE] = out[0];
        }
        let frame = &mut self.table.data[f * LEVELS * STRIDE..(f + 1) * LEVELS * STRIDE];
        let peak = frame.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if peak > 1e-9 {
            for v in frame.iter_mut() {
                *v /= peak;
            }
        }
    }

    fn finish(self) -> Wavetable {
        self.table
    }
}

// ---- Settings ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OscSettings {
    pub on: bool,
    /// Where in the table, 0 (first frame) .. 1 (last).
    pub position: f32,
    pub semis: f32,
    pub cents: f32,
    /// 0..1.
    pub level: f32,
    /// -1..1.
    pub pan: f32,
    /// Unison voices, 1..=8.
    pub unison: u32,
    /// How far the unison voices spread in pitch, 0..1 (1: ±50 cents at the edges).
    pub detune: f32,
    /// How far they spread across the stereo field, 0..1.
    pub spread: f32,
}

impl Default for OscSettings {
    fn default() -> Self {
        Self {
            on: true,
            position: 0.0,
            semis: 0.0,
            cents: 0.0,
            level: 0.8,
            pan: 0.0,
            unison: 1,
            detune: 0.25,
            spread: 0.5,
        }
    }
}

/// A filter's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterType {
    /// Passes the sound untouched.
    Off,
    /// 12 dB/octave state-variable low-pass.
    #[default]
    LowPass,
    HighPass,
    BandPass,
    Notch,
    /// 24 dB/octave ladder low-pass.
    Ladder,
}

impl FilterType {
    /// 0 off, 1 low-pass, 2 high-pass, 3 band-pass, 4 notch, 5 ladder.
    pub fn from_index(i: u32) -> FilterType {
        match i {
            1 => FilterType::LowPass,
            2 => FilterType::HighPass,
            3 => FilterType::BandPass,
            4 => FilterType::Notch,
            5 => FilterType::Ladder,
            _ => FilterType::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilterSettings {
    pub kind: FilterType,
    pub cutoff: f32,
    /// 0..1; the ladder sings near 1.
    pub resonance: f32,
    /// Envelope 2's reach on the cutoff, octaves (may be negative).
    pub env: f32,
    /// Keyboard tracking: 1 follows the note fully (from middle C).
    pub key: f32,
    /// Gain into the filter, dB (the ladder saturates).
    pub drive_db: f32,
}

impl Default for FilterSettings {
    fn default() -> Self {
        Self {
            kind: FilterType::LowPass,
            cutoff: 4000.0,
            resonance: 0.2,
            env: 0.0,
            key: 0.0,
            drive_db: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LfoShape {
    #[default]
    Sine,
    Triangle,
    Saw,
    Square,
    /// Sample and hold: a new random value each cycle.
    Random,
}

impl LfoShape {
    pub fn from_index(i: u32) -> LfoShape {
        match i {
            1 => LfoShape::Triangle,
            2 => LfoShape::Saw,
            3 => LfoShape::Square,
            4 => LfoShape::Random,
            _ => LfoShape::Sine,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LfoSettings {
    pub shape: LfoShape,
    /// Hz.
    pub rate: f32,
}

impl Default for LfoSettings {
    fn default() -> Self {
        Self {
            shape: LfoShape::Sine,
            rate: 2.0,
        }
    }
}

/// What a modulation slot listens to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModSource {
    #[default]
    None,
    Env2,
    Env3,
    Lfo1,
    Lfo2,
    Velocity,
    /// The note, from middle C: -1 five octaves down, 1 five up.
    Key,
    ModWheel,
    Pressure,
    /// A value fixed for each note, -1..1.
    Random,
}

impl ModSource {
    pub fn from_index(i: u32) -> ModSource {
        use ModSource::*;
        [
            None, Env2, Env3, Lfo1, Lfo2, Velocity, Key, ModWheel, Pressure, Random,
        ]
        .get(i as usize)
        .copied()
        .unwrap_or(None)
    }
}

/// What a modulation slot moves. Full amount (1) is: a whole table for positions, 12 semitones
/// for pitch, 6 octaves for cutoff, the whole range for resonance, levels and pan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModDest {
    #[default]
    None,
    PosA,
    PosB,
    PitchA,
    PitchB,
    Pitch,
    Cutoff1,
    Cutoff2,
    Res1,
    Res2,
    LevelA,
    LevelB,
    Volume,
    Pan,
}

/// How many destinations there are (for arrays indexed by them).
const DESTS: usize = 14;

impl ModDest {
    pub fn from_index(i: u32) -> ModDest {
        use ModDest::*;
        [
            None, PosA, PosB, PitchA, PitchB, Pitch, Cutoff1, Cutoff2, Res1, Res2, LevelA, LevelB,
            Volume, Pan,
        ]
        .get(i as usize)
        .copied()
        .unwrap_or(None)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ModSlot {
    pub source: ModSource,
    pub dest: ModDest,
    /// -1..1.
    pub amount: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WavetableSettings {
    pub osc: [OscSettings; 2],
    /// A sine an octave below oscillator A, 0..1.
    pub sub: f32,
    /// White noise, 0..1.
    pub noise: f32,
    pub filter: [FilterSettings; 2],
    /// The filters side by side (each hears the oscillators, their outputs summed); otherwise
    /// filter 1 feeds filter 2.
    pub parallel: bool,
    /// Envelope 1 is the volume's; 2 and 3 are free for the filters and the matrix.
    pub env: [Adsr; 3],
    pub lfo: [LfoSettings; 2],
    pub mods: [ModSlot; MODS],
    /// How much velocity sets the volume, 0..1.
    pub velocity: f32,
    pub gain_db: f32,
}

impl Default for WavetableSettings {
    fn default() -> Self {
        let mut b = OscSettings {
            on: false,
            position: 0.5,
            ..Default::default()
        };
        b.semis = 0.0;
        Self {
            osc: [OscSettings::default(), b],
            sub: 0.0,
            noise: 0.0,
            filter: [
                FilterSettings {
                    env: 2.0,
                    ..Default::default()
                },
                FilterSettings {
                    kind: FilterType::Off,
                    cutoff: 200.0,
                    ..Default::default()
                },
            ],
            parallel: false,
            env: [
                Adsr {
                    attack_ms: 2.0,
                    decay_ms: 400.0,
                    sustain: 0.8,
                    release_ms: 300.0,
                },
                Adsr {
                    attack_ms: 2.0,
                    decay_ms: 500.0,
                    sustain: 0.3,
                    release_ms: 400.0,
                },
                Adsr {
                    attack_ms: 500.0,
                    decay_ms: 1000.0,
                    sustain: 0.5,
                    release_ms: 500.0,
                },
            ],
            lfo: [
                LfoSettings::default(),
                LfoSettings {
                    shape: LfoShape::Triangle,
                    rate: 0.3,
                },
            ],
            mods: [ModSlot::default(); MODS],
            velocity: 0.6,
            gain_db: -12.0,
        }
    }
}

/// How many numbers [`WavetableSettings::from_floats`] reads.
pub const WAVETABLE_FLOATS: usize = 75;

impl WavetableSettings {
    /// The settings from the numbers the page sends (app/web/lite/mixwasm.js
    /// `wavetableFloats`), in this order; switches are 0 or 1, choices their index:
    ///
    /// * each oscillator (A, then B): on, position, semitones, cents, level, pan, unison,
    ///   detune, spread (9 each);
    /// * sub, noise;
    /// * each filter: kind, cutoff, resonance, envelope amount, key tracking, drive (6 each);
    /// * parallel;
    /// * each envelope: attack, decay, sustain, release (4 each);
    /// * each LFO: shape, rate;
    /// * each matrix slot: source, destination, amount (3 each);
    /// * velocity, gain.
    ///
    /// Missing numbers keep their defaults.
    pub fn from_floats(v: &[f32]) -> WavetableSettings {
        let mut s = WavetableSettings::default();
        let at = |i: usize, d: f32| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(d);
        let mut i = 0;
        for o in s.osc.iter_mut() {
            o.on = at(i, o.on as u8 as f32) != 0.0;
            o.position = at(i + 1, o.position);
            o.semis = at(i + 2, o.semis);
            o.cents = at(i + 3, o.cents);
            o.level = at(i + 4, o.level);
            o.pan = at(i + 5, o.pan);
            o.unison = at(i + 6, o.unison as f32).clamp(1.0, UNISON as f32) as u32;
            o.detune = at(i + 7, o.detune);
            o.spread = at(i + 8, o.spread);
            i += 9;
        }
        s.sub = at(i, s.sub);
        s.noise = at(i + 1, s.noise);
        i += 2;
        for f in s.filter.iter_mut() {
            f.kind = FilterType::from_index(at(i, f.kind as u32 as f32).max(0.0) as u32);
            f.cutoff = at(i + 1, f.cutoff);
            f.resonance = at(i + 2, f.resonance);
            f.env = at(i + 3, f.env);
            f.key = at(i + 4, f.key);
            f.drive_db = at(i + 5, f.drive_db);
            i += 6;
        }
        s.parallel = at(i, 0.0) != 0.0;
        i += 1;
        for e in s.env.iter_mut() {
            e.attack_ms = at(i, e.attack_ms);
            e.decay_ms = at(i + 1, e.decay_ms);
            e.sustain = at(i + 2, e.sustain);
            e.release_ms = at(i + 3, e.release_ms);
            i += 4;
        }
        for l in s.lfo.iter_mut() {
            l.shape = LfoShape::from_index(at(i, 0.0).max(0.0) as u32);
            l.rate = at(i + 1, l.rate);
            i += 2;
        }
        for m in s.mods.iter_mut() {
            m.source = ModSource::from_index(at(i, 0.0).max(0.0) as u32);
            m.dest = ModDest::from_index(at(i + 1, 0.0).max(0.0) as u32);
            m.amount = at(i + 2, 0.0).clamp(-1.0, 1.0);
            i += 3;
        }
        s.velocity = at(i, s.velocity);
        s.gain_db = at(i + 1, s.gain_db);
        debug_assert_eq!(i + 2, WAVETABLE_FLOATS);
        s
    }
}

// ---- Filters ----

/// Coefficients for one filter over one control stretch.
#[derive(Debug, Clone, Copy, Default)]
struct FilterCoefs {
    #[cfg_attr(not(test), allow(dead_code))]
    kind: FilterTypeCode,
    /// SVF: a1, a2, a3 and the damping k. Ladder: G (the one-pole gain), G^2..G^4 folded into
    /// the solve, 1 / (1 + g), and the feedback k.
    a: [f32; 8],
    #[cfg_attr(not(test), allow(dead_code))]
    drive: f32,
}

/// [`FilterType`] as plain data for the inner loop (Default for `FilterCoefs`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum FilterTypeCode {
    #[default]
    Off,
    Svf(u8),
    Ladder,
}

/// The TPT SVF's coefficients (Zavalishin ch. 4; Simper 2013) for a cutoff and resonance:
/// a1, a2, a3 and the damping k (the rest unused).
pub fn svf_coefs(cutoff: f32, resonance: f32) -> [f32; 8] {
    let g = (std::f32::consts::PI * cutoff.clamp(10.0, FS * 0.49) / FS).tan();
    let k = 2.0 - 2.0 * resonance.clamp(0.0, 0.99);
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    let a3 = g * a2;
    [a1, a2, a3, k, 0.0, 0.0, 0.0, 0.0]
}

/// The TPT ladder's coefficients (Zavalishin ch. 5), with the zero-delay feedback solved ahead:
/// the one-pole gain G = g / (1 + g); the four state weights k G^(3-i) / ((1 + g)(1 + k G^4));
/// and the input gain (1 + k/2) / (1 + k G^4), k being the feedback (0..4; 4 self-oscillates)
/// and k/2 a partial make-up for the bass a resonant ladder loses.
pub fn ladder_coefs(cutoff: f32, resonance: f32) -> [f32; 8] {
    let g = (std::f32::consts::PI * cutoff.clamp(10.0, FS * 0.45) / FS).tan();
    let big = g / (1.0 + g);
    let k = 4.0 * resonance.clamp(0.0, 1.0) * 0.985;
    let g2 = big * big;
    let den = 1.0 / (1.0 + k * g2 * g2);
    let w = k / (1.0 + g) * den;
    [
        big,
        w * g2 * big,
        w * g2,
        w * big,
        w,
        (1.0 + 0.5 * k) * den,
        0.0,
        0.0,
    ]
}

/// One step of the TPT state-variable filter (states `s`), output by `mode` (0 low, 1 high,
/// 2 band, 3 notch).
#[inline(always)]
pub fn svf_tick(s: &mut [f32; 4], x: f32, a: &[f32; 8], mode: u8) -> f32 {
    let (s1, s2) = (s[0], s[1]);
    let v3 = x - s2;
    let v1 = a[0] * s1 + a[1] * v3;
    let v2 = s2 + a[1] * s1 + a[2] * v3;
    s[0] = 2.0 * v1 - s1;
    s[1] = 2.0 * v2 - s2;
    match mode {
        0 => v2,
        1 => x - a[3] * v1 - v2,
        2 => v1,
        _ => x - a[3] * v1,
    }
}

/// One step of the four-pole TPT ladder: the feedback loop is solved without a unit delay
/// (u = ((1 + k/2) x - k S) / (1 + k G^4), where S is what the four stages would give with no
/// input; the weights come from [`ladder_coefs`]). The input is soft-clipped first (the drive's
/// colour) and the loop itself stays linear, so it is stable for every k below 4 (it is held
/// to 3.94) and the clip sits outside the frame-to-frame path.
#[inline(always)]
pub fn ladder_tick(s: &mut [f32; 4], x: f32, a: &[f32; 8]) -> f32 {
    let big = a[0];
    let u = a[5] * soft(x) - ((a[1] * s[0] + a[2] * s[1]) + (a[3] * s[2] + a[4] * s[3]));
    // Each stage is y = G x + (1 - G) s, then s = 2y - s: one multiply-add on the path from
    // stage to stage, the state terms worked out beside it.
    let keep = 1.0 - big;
    let held = [s[0] * keep, s[1] * keep, s[2] * keep, s[3] * keep];
    let y1 = big * u + held[0];
    let y2 = big * y1 + held[1];
    let y3 = big * y2 + held[2];
    let y4 = big * y3 + held[3];
    *s = [
        2.0 * y1 - s[0],
        2.0 * y2 - s[1],
        2.0 * y3 - s[2],
        2.0 * y4 - s[3],
    ];
    y4
}

/// A cubic soft clip: x - 4x^3/27 up to ±1.5, where it reaches ±1 flat; no division.
#[inline(always)]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-1.5, 1.5);
    x - (4.0 / 27.0) * x * x * x
}

impl FilterTypeCode {
    fn of(kind: FilterType) -> FilterTypeCode {
        match kind {
            FilterType::Off => FilterTypeCode::Off,
            FilterType::Ladder => FilterTypeCode::Ladder,
            FilterType::LowPass => FilterTypeCode::Svf(0),
            FilterType::HighPass => FilterTypeCode::Svf(1),
            FilterType::BandPass => FilterTypeCode::Svf(2),
            FilterType::Notch => FilterTypeCode::Svf(3),
        }
    }
}

impl FilterCoefs {
    fn of(kind: FilterType, cutoff: f32, resonance: f32, drive: f32) -> FilterCoefs {
        match kind {
            FilterType::Off => FilterCoefs::default(),
            FilterType::Ladder => FilterCoefs {
                kind: FilterTypeCode::Ladder,
                a: ladder_coefs(cutoff, resonance),
                drive,
            },
            k => FilterCoefs {
                kind: FilterTypeCode::Svf(match k {
                    FilterType::HighPass => 1,
                    FilterType::BandPass => 2,
                    FilterType::Notch => 3,
                    _ => 0,
                }),
                a: svf_coefs(cutoff, resonance),
                drive,
            },
        }
    }

    /// Filters a stretch in place (the kind chosen once, outside the loop).
    #[cfg(test)]
    fn run(&self, s: &mut [f32; 4], buf: &mut [f32]) {
        let d = self.drive;
        match self.kind {
            FilterTypeCode::Off => {}
            FilterTypeCode::Svf(mode) => {
                for x in buf.iter_mut() {
                    *x = svf_tick(s, *x * d, &self.a, mode);
                }
            }
            FilterTypeCode::Ladder => {
                for x in buf.iter_mut() {
                    *x = ladder_tick(s, *x * d, &self.a);
                }
            }
        }
    }

    #[cfg(test)]
    fn tick(&self, s: &mut [f32; 4], x: f32) -> f32 {
        match self.kind {
            FilterTypeCode::Off => x,
            FilterTypeCode::Svf(mode) => svf_tick(s, x * self.drive, &self.a, mode),
            FilterTypeCode::Ladder => ladder_tick(s, x * self.drive, &self.a),
        }
    }
}

// ---- Voices ----

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    /// The MPE channel it was played on, plus one (0: none); with `note`, which note it is.
    ch: u8,
    velocity: f32,
    gate: bool,
    pedal: bool,
    age: u64,
    /// Each oscillator's unison phases, then the sub's: fixed point, a whole cycle 2^32 (so a
    /// cycle wraps by itself and the top 11 bits index the table).
    phase: [[u32; UNISON]; 2],
    sub: u32,
    env: [Env; 3],
    /// Filter states: [filter][channel].
    fs: [[[f32; 4]; 2]; 2],
    noise: u32,
    random: f32,
    /// The last stretch's pitch offset (semitones) per oscillator and its ratio.
    pitch_key: [f32; 2],
    pitch_ratio: [f32; 2],
    /// The last stretch's (octaves, resonance) per filter and the coefficients they gave.
    filter_key: [[f32; 2]; 2],
    filter_a: [[f32; 8]; 2],
    /// The note's own expression (MPE).
    x: crate::mpe::Expr,
}

impl Voice {
    const IDLE: Voice = Voice {
        note: 0,
        ch: 0,
        velocity: 0.0,
        gate: false,
        pedal: false,
        age: 0,
        phase: [[0; UNISON]; 2],
        sub: 0,
        env: [Env::IDLE; 3],
        fs: [[[0.0; 4]; 2]; 2],
        noise: 1,
        random: 0.0,
        pitch_key: [f32::NAN; 2],
        pitch_ratio: [1.0; 2],
        filter_key: [[f32::NAN; 2]; 2],
        filter_a: [[0.0; 8]; 2],
        x: crate::mpe::Expr::REST,
    };

    fn active(&self) -> bool {
        self.env[0].stage != Stage::Idle
    }

    fn release(&mut self) {
        self.gate = false;
        self.pedal = false;
        for e in self.env.iter_mut() {
            if e.stage != Stage::Idle {
                e.stage = Stage::Release;
            }
        }
    }
}

/// A small, fast pseudo-random step (xorshift32); never zero once seeded non-zero.
#[inline(always)]
fn xorshift(s: &mut u32) -> u32 {
    let mut x = *s;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *s = x;
    x
}

#[inline(always)]
fn bipolar(x: u32) -> f32 {
    (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}

/// The LFOs' state, shared by every voice.
#[derive(Debug, Clone, Copy, Default)]
struct Lfos {
    phase: [f32; 2],
    held: [f32; 2],
    seed: u32,
}

/// An LFO's value (-1..1) at `phase` (cycles); `held` is its sample-and-hold value.
pub fn lfo_value(shape: LfoShape, phase: f32, held: f32) -> f32 {
    match shape {
        LfoShape::Sine => (phase * std::f32::consts::TAU).sin(),
        LfoShape::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
        LfoShape::Saw => 2.0 * phase - 1.0,
        LfoShape::Square => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        LfoShape::Random => held,
    }
}

/// The unison voice offsets: voice `u` of `n` sits at -1..1 across the spread (one voice: 0).
pub fn unison_offset(u: usize, n: usize) -> f32 {
    if n <= 1 {
        0.0
    } else {
        2.0 * u as f32 / (n - 1) as f32 - 1.0
    }
}

/// An envelope's rates for one step every [`CONTROL`] frames, landing where `CONTROL` steps at
/// the per-frame rates would.
pub(crate) fn control_rates(r: &Rates) -> Rates {
    Rates {
        attack: r.attack * CONTROL as f32,
        decay: r.decay.powi(CONTROL as i32),
        release: r.release.powi(CONTROL as i32),
        sustain: r.sustain,
    }
}

/// A phase step (cycles a frame, 0..1) in the voices' fixed point.
#[inline(always)]
fn phase_step(dt: f32) -> u32 {
    (dt.clamp(0.0, 0.999_999) as f64 * 4_294_967_296.0) as u32
}

/// A table level at fixed-point phase `p`, read between its two nearest samples.
#[cfg(test)]
#[inline(always)]
fn read(t: &[f32; STRIDE], p: u32) -> f32 {
    let a = (p >> 21) as usize & (TABLE - 1);
    let frac = (p & 0x1f_ffff) as f32 * (1.0 / 2_097_152.0);
    t[a] + (t[a + 1] - t[a]) * frac
}

/// sin(2 pi p) for a fixed-point phase, within 0.1%: a parabola, then a second one to straighten
/// it (the well-known "parabolic sine" refinement).
#[inline(always)]
pub fn fast_sine(p: u32) -> f32 {
    // x in -1..1 with sin(2 pi p) = -sin(pi x).
    let x = (p as f32) * (2.0 / 4_294_967_296.0) - 1.0;
    let y = 4.0 * x * (1.0 - x.abs());
    -(y * (0.775 + 0.225 * y.abs()))
}

/// What a voice's matrix adds up to for one control stretch, by [`ModDest`].
type ModSums = [f32; DESTS];

/// The polyphonic wavetable synth for one track.
#[derive(Debug, Clone)]
pub struct WavetableSynth {
    s: WavetableSettings,
    rates: [Rates; 3],
    /// Envelopes 2 and 3's rates for one step per control stretch.
    slow: [Rates; 2],
    gain: f32,
    tables: [Option<Arc<Wavetable>>; 2],
    /// Each oscillator's unison pitch ratios and left/right gains (level, pan, spread, 1/sqrt n).
    ratio: [[f32; UNISON]; 2],
    gains: [[[f32; 2]; UNISON]; 2],
    /// Whether any oscillator puts its voices off centre: the voice then runs in stereo.
    stereo: bool,
    voices: Box<[Voice]>,
    clock: u64,
    /// The channel of the note being played or moved now (MPE, plus one; 0: none), set
    /// around each call ([`crate::instrument::Instrument::set_channel`]).
    pub(crate) ch: u8,
    controls: Controls,
    pressure: f32,
    lfos: Lfos,
    /// The LFOs' values for each control stretch of the run being rendered.
    lfo_run: [[f32; 2]; MAX_RUN / CONTROL + 1],
    /// Each filter's input gain, and the sub's pitch ratio (from oscillator A's semitones).
    drive: [f32; 2],
    sub_ratio: f32,
    /// Room for the voices on their way through the filters.
    batch: Batch,
}

impl Default for WavetableSynth {
    fn default() -> Self {
        Self::new(16)
    }
}

impl WavetableSynth {
    /// A synth with `voices` voices (at least one), and the "basic" table on both oscillators
    /// until it is given others. Made on the control side.
    pub fn new(voices: usize) -> Self {
        let basic = Wavetable::shared(0);
        Self::with_tables(voices, [basic.clone(), basic])
    }

    /// The same, with these tables (or none: that oscillator is silent).
    pub fn with_tables(voices: usize, tables: [Option<Arc<Wavetable>>; 2]) -> Self {
        let mut w = Self {
            s: WavetableSettings::default(),
            rates: [Rates::default(); 3],
            slow: [Rates::default(); 2],
            gain: 0.0,
            tables,
            ratio: [[1.0; UNISON]; 2],
            gains: [[[0.0; 2]; UNISON]; 2],
            stereo: false,
            voices: vec![Voice::IDLE; voices.max(1)].into_boxed_slice(),
            clock: 0,
            ch: 0,
            controls: Controls::default(),
            pressure: 0.0,
            lfos: Lfos {
                seed: 0x9e37_79b9,
                ..Default::default()
            },
            lfo_run: [[0.0; 2]; MAX_RUN / CONTROL + 1],
            drive: [1.0; 2],
            sub_ratio: 1.0,
            batch: Batch::new(),
        };
        w.set(&WavetableSettings::default());
        w
    }

    pub fn settings(&self) -> &WavetableSettings {
        &self.s
    }

    pub fn voices(&self) -> usize {
        self.voices.len()
    }

    pub fn set(&mut self, s: &WavetableSettings) {
        self.s = *s;
        for (r, e) in self.rates.iter_mut().zip(&s.env) {
            *r = Rates::of(e);
        }
        for (slow, r) in self.slow.iter_mut().zip(&self.rates[1..]) {
            *slow = control_rates(r);
        }
        self.gain = crate::fx::db_to_gain(s.gain_db);
        self.drive = s.filter.map(|f| crate::fx::db_to_gain(f.drive_db));
        self.sub_ratio = crate::dsp::semitone_ratio(s.osc[0].semis);
        // The filters' coefficients come from these settings too: work them out afresh.
        for v in self.voices.iter_mut() {
            v.filter_key = [[f32::NAN; 2]; 2];
        }
        self.stereo = false;
        for (o, os) in s.osc.iter().enumerate() {
            let n = os.unison.clamp(1, UNISON as u32) as usize;
            let norm = 1.0 / (n as f32).sqrt();
            for u in 0..UNISON {
                let x = unison_offset(u, n);
                // Up to ±50 cents at the edges.
                self.ratio[o][u] = crate::dsp::semitone_ratio(x * os.detune.clamp(0.0, 1.0) * 0.5);
                let pan = (os.pan + x * os.spread.clamp(0.0, 1.0)).clamp(-1.0, 1.0);
                self.gains[o][u] = if u < n {
                    crate::pan_gains(
                        os.level.clamp(0.0, 1.0) * norm * std::f32::consts::SQRT_2,
                        pan,
                    )
                } else {
                    [0.0; 2]
                };
            }
            if os.on && (os.pan != 0.0 || (n > 1 && os.spread > 0.0)) {
                self.stereo = true;
            }
        }
    }

    /// Gives oscillator `osc` (0 or 1) a table (or none), handing back the one it had (or
    /// the new one, for an oscillator that doesn't exist).
    pub fn set_table(
        &mut self,
        osc: usize,
        table: Option<Arc<Wavetable>>,
    ) -> Option<Arc<Wavetable>> {
        match self.tables.get_mut(osc) {
            Some(t) => std::mem::replace(t, table),
            None => table,
        }
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        self.clock += 1;
        let i = self
            .voices
            .iter()
            .position(|v| v.active() && v.note == note && v.ch == self.ch)
            .or_else(|| self.voices.iter().position(|v| !v.active()))
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.gate)
                    .min_by(|a, b| a.1.env[0].level.total_cmp(&b.1.env[0].level))
                    .map(|(i, _)| i)
            })
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| v.age)
                    .map_or(0, |(i, _)| i)
            });
        let mut seed = (self.clock as u32).wrapping_mul(0x9e37_79b9) | 1;
        let v = &mut self.voices[i];
        let fresh = !v.active();
        if fresh {
            *v = Voice::IDLE;
            // Unison voices start at scattered phases, so they don't sum into one loud click.
            for osc in v.phase.iter_mut() {
                for p in &mut osc[1..] {
                    *p = xorshift(&mut seed);
                }
            }
        }
        v.note = note;
        v.ch = self.ch;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.noise = xorshift(&mut seed) | 1;
        v.random = bipolar(xorshift(&mut seed));
        v.x = crate::mpe::Expr::REST;
        for e in v.env.iter_mut() {
            e.stage = Stage::Attack;
        }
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

    /// Pitch bend, the mod wheel, the pedal (as the other synths), and channel pressure (a
    /// source in the matrix).
    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        if crate::mpe::per_note(kind) {
            for v in self
                .voices
                .iter_mut()
                .filter(|v| v.note == number && v.ch == self.ch)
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

    /// Adds the voices into `left` and `right`. Returns whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let mut any = false;
        for (l, r) in left.chunks_mut(MAX_RUN).zip(right.chunks_mut(MAX_RUN)) {
            if self.controls.still() {
                any |= self.run(l, r, 1.0);
                continue;
            }
            let step = if self.controls.modulation > 0.0 {
                SWAY
            } else {
                l.len().max(1)
            };
            for (a, b) in l.chunks_mut(step).zip(r.chunks_mut(step)) {
                let ratio = self.controls.ratio(a.len());
                any |= self.run(a, b, ratio);
            }
        }
        any
    }

    /// The LFOs over a run of `n` frames: one value pair per control stretch.
    fn advance_lfos(&mut self, n: usize) {
        let chunks = n.div_ceil(CONTROL);
        for c in 0..chunks {
            let len = (n - c * CONTROL).min(CONTROL);
            for k in 0..2 {
                let l = self.s.lfo[k];
                self.lfo_run[c][k] = lfo_value(l.shape, self.lfos.phase[k], self.lfos.held[k]);
                let p = self.lfos.phase[k] + len as f32 * l.rate.clamp(0.0, 100.0) / FS;
                if p >= 1.0 {
                    self.lfos.held[k] = bipolar(xorshift(&mut self.lfos.seed));
                }
                self.lfos.phase[k] = p - p.floor();
            }
        }
    }

    /// Renders a run of at most [`MAX_RUN`] frames, every pitch times `ratio`. Stretch by
    /// stretch, the voices go through the filters in batches of [`LANES`] voice-channels side
    /// by side (see [`Batch`]); voice by voice, the sound is what one voice alone would make.
    fn run(&mut self, left: &mut [f32], right: &mut [f32], ratio: f32) -> bool {
        let n = left.len();
        if !self.voices.iter().any(Voice::active) {
            self.advance_lfos(n);
            return false;
        }
        self.advance_lfos(n);
        let codes = self.s.filter.map(|f| FilterTypeCode::of(f.kind));
        let (wheel, pressure) = (self.controls.modulation, self.pressure);
        let mut i = 0;
        let mut c = 0;
        while i < n {
            let end = (i + CONTROL).min(n);
            let lfo = self.lfo_run[c];
            let (l, r) = (&mut left[i..end], &mut right[i..end]);
            for vi in 0..self.voices.len() {
                let v = &self.voices[vi];
                if !v.active() {
                    continue;
                }
                let m = mod_sums(&self.s, v, lfo, wheel, pressure);
                let stereo = self.stereo || m[ModDest::Pan as usize] != 0.0;
                if self.batch.lanes + 1 + stereo as usize > LANES {
                    self.flush(codes, l, r);
                }
                self.prepare(vi, &m, ratio, stereo, end - i);
            }
            self.flush(codes, l, r);
            i = end;
            c += 1;
        }
        for v in self.voices.iter_mut() {
            if v.fs.iter().flatten().flatten().any(|x| !x.is_finite()) {
                *v = Voice::IDLE;
            }
        }
        true
    }

    /// Voice `vi`'s oscillators for one control stretch of `n` frames into the batch's next
    /// lane (two lanes in stereo), with its filter coefficients, filter states and gains; steps
    /// envelopes 2 and 3.
    fn prepare(&mut self, vi: usize, m: &ModSums, ratio: f32, stereo: bool, n: usize) {
        let s = &self.s;
        let batch = &mut self.batch;
        let mut bl = [0.0f32; CONTROL];
        let mut br = [0.0f32; CONTROL];
        let v = &mut self.voices[vi];
        let note = v.note as f32;
        let base = note_hz(note) * ratio / FS;
        // The oscillators.
        for o in 0..2 {
            let os = &s.osc[o];
            let level = (1.0 + m[ModDest::LevelA as usize + o]).max(0.0);
            let Some(table) = self.tables[o].as_deref() else {
                continue;
            };
            if !os.on || os.level <= 0.0 || level <= 0.0 {
                continue;
            }
            let semis = os.semis
                + os.cents / 100.0
                + m[ModDest::PitchA as usize + o] * 12.0
                + m[ModDest::Pitch as usize] * 12.0;
            // The same pitch as the last stretch (no pitch modulation): no exp again.
            if semis.to_bits() != v.pitch_key[o].to_bits() {
                v.pitch_key[o] = semis;
                v.pitch_ratio[o] = crate::dsp::semitone_ratio(semis);
            }
            let dt = base * v.pitch_ratio[o];
            let units = os.unison.clamp(1, UNISON as u32) as usize;
            // The richest level the highest unison voice may read.
            let k = level_for(dt * self.ratio[o][units - 1].max(1.0));
            let pos = (os.position + m[ModDest::PosA as usize + o]).clamp(0.0, 1.0);
            let fpos = pos * (table.frames() - 1) as f32;
            let f0 = fpos as usize;
            let f1 = (f0 + 1).min(table.frames() - 1);
            let fx = fpos - f0 as f32;
            let ta: &[f32; STRIDE] = table.level(f0, k).try_into().expect("a level");
            let tb: &[f32; STRIDE] = table.level(f1, k).try_into().expect("a level");
            for u in 0..units {
                let d = dt * self.ratio[o][u];
                let [gl, gr] = self.gains[o][u];
                let (gl, gr) = (gl * level, gr * level);
                let inc = phase_step(d);
                let (p, g) = (v.phase[o][u], [gl, gr]);
                let (bl, br) = (&mut bl, &mut br);
                v.phase[o][u] = match (fx == 0.0, stereo) {
                    (true, true) => osc::<false, true>(ta, tb, fx, p, inc, g, n, bl, br),
                    (true, false) => osc::<false, false>(ta, tb, fx, p, inc, g, n, bl, br),
                    (false, true) => osc::<true, true>(ta, tb, fx, p, inc, g, n, bl, br),
                    (false, false) => osc::<true, false>(ta, tb, fx, p, inc, g, n, bl, br),
                };
            }
        }
        // The sub and the noise sit in the centre.
        if s.sub > 0.0 || s.noise > 0.0 {
            let inc = phase_step(base * 0.5 * self.sub_ratio);
            let (sub, noise) = (s.sub * 0.7, s.noise * 0.5);
            let mut y = [0.0f32; CONTROL];
            if sub > 0.0 {
                for (j, y) in y.iter_mut().enumerate() {
                    *y = fast_sine(v.sub.wrapping_add(inc.wrapping_mul(j as u32))) * sub;
                }
                v.sub = v.sub.wrapping_add(inc.wrapping_mul(n as u32));
            }
            if noise > 0.0 {
                for y in y[..n].iter_mut() {
                    *y += bipolar(xorshift(&mut v.noise)) * noise;
                }
            }
            for j in 0..CONTROL {
                let y = y[j] * std::f32::consts::FRAC_1_SQRT_2;
                bl[j] += y;
                br[j] += y;
            }
        }
        // Centred, one channel goes through the filters (the oscillators summed into `bl`).
        let lane = batch.lanes;
        for j in 0..n {
            batch.x[j][lane] = bl[j];
        }
        if stereo {
            for j in 0..n {
                batch.x[j][lane + 1] = br[j];
            }
        }
        // The filters' coefficients: worked out again only when what sets them moved.
        let env2 = v.env[1].level;
        for f in 0..2 {
            let fset = &s.filter[f];
            if fset.kind == FilterType::Off {
                continue;
            }
            let oct = fset.env * env2
                + fset.key * (note - 60.0) / 12.0
                + m[ModDest::Cutoff1 as usize + f] * 6.0;
            let res = (fset.resonance + m[ModDest::Res1 as usize + f]).clamp(0.0, 1.0);
            let key = [oct, res];
            if key.map(f32::to_bits) != v.filter_key[f].map(f32::to_bits) {
                v.filter_key[f] = key;
                let cutoff = fset.cutoff * 2f32.powf(oct.clamp(-12.0, 12.0));
                v.filter_a[f] = FilterCoefs::of(fset.kind, cutoff, res, 1.0).a;
            }
            for ch in 0..1 + stereo as usize {
                for (k, a) in batch.a[f].iter_mut().enumerate() {
                    a[lane + ch] = v.filter_a[f][k];
                }
                for (k, st) in batch.st[f].iter_mut().enumerate() {
                    st[lane + ch] = v.fs[f][ch][k];
                }
            }
        }
        // The amplitude: envelope 1, velocity, volume and pan.
        let vel = 1.0 - s.velocity.clamp(0.0, 1.0) * (1.0 - v.velocity);
        let volume = (1.0 + m[ModDest::Volume as usize]).max(0.0) * self.gain * vel;
        let gains = if stereo {
            let pan = m[ModDest::Pan as usize].clamp(-1.0, 1.0);
            let [a, b] = crate::pan_gains(std::f32::consts::SQRT_2, pan);
            [a * volume, b * volume]
        } else {
            [volume, volume]
        };
        // Envelopes 2 and 3 only feed the filters and the matrix: one step per stretch.
        v.env[1].next(&self.slow[0]);
        v.env[2].next(&self.slow[1]);
        let at = batch.count;
        batch.voice[at] = vi;
        batch.lane[at] = lane;
        batch.stereo[at] = stereo;
        batch.gains[at] = gains;
        batch.count += 1;
        batch.lanes += 1 + stereo as usize;
    }

    /// Runs the batch's lanes through the filters, hands each voice its filter states back and
    /// adds the voices (in order) into `left` and `right` through envelope 1; empties the batch.
    fn flush(&mut self, codes: [FilterTypeCode; 2], left: &mut [f32], right: &mut [f32]) {
        let batch = &mut self.batch;
        if batch.count == 0 {
            return;
        }
        let n = left.len();
        // Lanes nobody took: silent and at rest (whatever coefficients they hold).
        for l in batch.lanes..LANES {
            for x in batch.x[..n].iter_mut() {
                x[l] = 0.0;
            }
            for st in batch.st.iter_mut().flatten() {
                st[l] = 0.0;
            }
            for a in batch.a.iter_mut().flatten() {
                a[l] = 0.0;
            }
        }
        run_filters(
            codes,
            self.s.parallel,
            self.drive,
            &mut batch.st,
            &batch.a,
            &mut batch.x[..n],
        );
        let rates = self.rates[0];
        for b in 0..batch.count {
            let v = &mut self.voices[batch.voice[b]];
            let (lane, stereo) = (batch.lane[b], batch.stereo[b]);
            for f in 0..2 {
                if codes[f] == FilterTypeCode::Off {
                    continue;
                }
                // Flushed below 1e-20: a voice whose oscillators fall silent (a level, a
                // position or a table changed while it is held) would otherwise ring down into
                // denormals, many times slower where nothing flushes them (WebAssembly).
                for ch in 0..1 + stereo as usize {
                    for (k, st) in batch.st[f].iter().enumerate() {
                        let x = st[lane + ch];
                        v.fs[f][ch][k] = if x.abs() < 1e-20 { 0.0 } else { x };
                    }
                }
            }
            let [pl, pr] = batch.gains[b];
            let rl = lane + stereo as usize;
            let x = &batch.x;
            if v.env[0].stage == Stage::Sustain {
                // Held: envelope 1 sits at the sustain level the whole stretch.
                let a = rates.sustain;
                v.env[0].level = a;
                for j in 0..n {
                    left[j] += x[j][lane] * a * pl;
                    right[j] += x[j][rl] * a * pr;
                }
            } else {
                for j in 0..n {
                    let a = v.env[0].next(&rates);
                    left[j] += x[j][lane] * a * pl;
                    right[j] += x[j][rl] * a * pr;
                    if !v.active() {
                        break;
                    }
                }
            }
        }
        batch.lanes = 0;
        batch.count = 0;
    }
}

#[cfg(test)]
impl WavetableSynth {
    /// The voice loop as it was before the batched one (M16): one voice at a time, every
    /// coefficient worked out afresh. Kept to check the batched loop sounds the same.
    fn run_reference(&mut self, left: &mut [f32], right: &mut [f32], ratio: f32) -> bool {
        let n = left.len();
        self.advance_lfos(n);
        let mut any = false;
        let s = self.s;
        let (wheel, pressure) = (self.controls.modulation, self.pressure);
        for vi in 0..self.voices.len() {
            if !self.voices[vi].active() {
                continue;
            }
            any = true;
            let mut i = 0;
            let mut c = 0;
            while i < n {
                let end = (i + CONTROL).min(n);
                let lfo = self.lfo_run[c];
                let v = &self.voices[vi];
                let m = mod_sums(&s, v, lfo, wheel, pressure);
                let done = self.render_chunk_reference(
                    vi,
                    &m,
                    ratio,
                    &mut left[i..end],
                    &mut right[i..end],
                );
                if done {
                    break;
                }
                i = end;
                c += 1;
            }
            let v = &mut self.voices[vi];
            if v.fs.iter().flatten().flatten().any(|x| !x.is_finite()) {
                *v = Voice::IDLE;
            }
        }
        any
    }

    /// Adds one control stretch of voice `vi`; true once the voice has fallen silent.
    fn render_chunk_reference(
        &mut self,
        vi: usize,
        m: &ModSums,
        ratio: f32,
        left: &mut [f32],
        right: &mut [f32],
    ) -> bool {
        let n = left.len();
        let s = &self.s;
        let stereo = self.stereo || m[ModDest::Pan as usize] != 0.0;
        let mut bl = [0.0f32; CONTROL];
        let mut br = [0.0f32; CONTROL];
        let v = &mut self.voices[vi];
        let note = v.note as f32;
        let base = note_hz(note) * ratio / FS;
        // The oscillators.
        for o in 0..2 {
            let os = &s.osc[o];
            let level = (1.0 + m[ModDest::LevelA as usize + o]).max(0.0);
            let Some(table) = self.tables[o].as_deref() else {
                continue;
            };
            if !os.on || os.level <= 0.0 || level <= 0.0 {
                continue;
            }
            let semis = os.semis
                + os.cents / 100.0
                + m[ModDest::PitchA as usize + o] * 12.0
                + m[ModDest::Pitch as usize] * 12.0;
            let dt = base * crate::dsp::semitone_ratio(semis);
            let units = os.unison.clamp(1, UNISON as u32) as usize;
            // The richest level the highest unison voice may read.
            let k = level_for(dt * self.ratio[o][units - 1].max(1.0));
            let pos = (os.position + m[ModDest::PosA as usize + o]).clamp(0.0, 1.0);
            let fpos = pos * (table.frames() - 1) as f32;
            let f0 = fpos as usize;
            let f1 = (f0 + 1).min(table.frames() - 1);
            let fx = fpos - f0 as f32;
            let ta: &[f32; STRIDE] = table.level(f0, k).try_into().expect("a level");
            let tb: &[f32; STRIDE] = table.level(f1, k).try_into().expect("a level");
            for u in 0..units {
                let d = dt * self.ratio[o][u];
                let [gl, gr] = self.gains[o][u];
                let (gl, gr) = (gl * level, gr * level);
                let inc = phase_step(d);
                let mut p = v.phase[o][u];
                if fx == 0.0 {
                    // On a frame: one table.
                    for j in 0..n {
                        let y = read(ta, p);
                        bl[j] += y * gl;
                        br[j] += y * gr;
                        p = p.wrapping_add(inc);
                    }
                } else {
                    for j in 0..n {
                        let sa = read(ta, p);
                        let y = sa + (read(tb, p) - sa) * fx;
                        bl[j] += y * gl;
                        br[j] += y * gr;
                        p = p.wrapping_add(inc);
                    }
                }
                v.phase[o][u] = p;
            }
        }
        // The sub and the noise sit in the centre.
        if s.sub > 0.0 || s.noise > 0.0 {
            let inc = phase_step(base * 0.5 * crate::dsp::semitone_ratio(s.osc[0].semis));
            let (sub, noise) = (s.sub * 0.7, s.noise * 0.5);
            for j in 0..n {
                let mut y = 0.0;
                if sub > 0.0 {
                    y += fast_sine(v.sub) * sub;
                    v.sub = v.sub.wrapping_add(inc);
                }
                if noise > 0.0 {
                    y += bipolar(xorshift(&mut v.noise)) * noise;
                }
                bl[j] += y * std::f32::consts::FRAC_1_SQRT_2;
                br[j] += y * std::f32::consts::FRAC_1_SQRT_2;
            }
        }
        if !stereo {
            // Centred: one channel through the filters (the pan gains above were equal).
            for j in 0..n {
                bl[j] = 0.5 * (bl[j] + br[j]);
            }
        }
        // The filters.
        let env2 = v.env[1].level;
        let mut coefs = [FilterCoefs::default(); 2];
        for (f, c) in coefs.iter_mut().enumerate() {
            let fset = &s.filter[f];
            let oct = fset.env * env2
                + fset.key * (note - 60.0) / 12.0
                + m[ModDest::Cutoff1 as usize + f] * 6.0;
            let cutoff = fset.cutoff * 2f32.powf(oct.clamp(-12.0, 12.0));
            let res = (fset.resonance + m[ModDest::Res1 as usize + f]).clamp(0.0, 1.0);
            *c = FilterCoefs::of(fset.kind, cutoff, res, crate::fx::db_to_gain(fset.drive_db));
        }
        let channels = if stereo { 2 } else { 1 };
        for ch in 0..channels {
            let buf = if ch == 0 { &mut bl } else { &mut br };
            let [s1, s2] = &mut v.fs;
            let (s1, s2) = (&mut s1[ch], &mut s2[ch]);
            if s.parallel {
                let mut other = *buf;
                coefs[0].run(s1, &mut buf[..n]);
                coefs[1].run(s2, &mut other[..n]);
                for (x, b) in buf[..n].iter_mut().zip(&other) {
                    *x = 0.5 * (*x + b);
                }
            } else {
                coefs[0].run(s1, &mut buf[..n]);
                coefs[1].run(s2, &mut buf[..n]);
            }
        }
        // The amplitude: envelope 1, velocity, volume and pan.
        let vel = 1.0 - s.velocity.clamp(0.0, 1.0) * (1.0 - v.velocity);
        let volume = (1.0 + m[ModDest::Volume as usize]).max(0.0) * self.gain * vel;
        let [pl, pr] = if stereo {
            let pan = m[ModDest::Pan as usize].clamp(-1.0, 1.0);
            let [a, b] = crate::pan_gains(std::f32::consts::SQRT_2, pan);
            [a * volume, b * volume]
        } else {
            [volume, volume]
        };
        let rates = self.rates;
        // Envelopes 2 and 3 only feed the filters and the matrix: one step per stretch.
        v.env[1].next(&self.slow[0]);
        v.env[2].next(&self.slow[1]);
        for j in 0..n {
            let a = v.env[0].next(&rates[0]);
            let (l, r) = if stereo {
                (bl[j], br[j])
            } else {
                (bl[j], bl[j])
            };
            left[j] += l * a * pl;
            right[j] += r * a * pr;
            if !v.active() {
                return true;
            }
        }
        false
    }

    /// [`WavetableSynth::process`] through [`WavetableSynth::run_reference`].
    fn process_reference(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let mut any = false;
        for (l, r) in left.chunks_mut(MAX_RUN).zip(right.chunks_mut(MAX_RUN)) {
            if self.controls.still() {
                any |= self.run_reference(l, r, 1.0);
                continue;
            }
            let step = if self.controls.modulation > 0.0 {
                SWAY
            } else {
                l.len().max(1)
            };
            for (a, b) in l.chunks_mut(step).zip(r.chunks_mut(step)) {
                let ratio = self.controls.ratio(a.len());
                any |= self.run_reference(a, b, ratio);
            }
        }
        any
    }
}

/// Voice-channels whose filters run side by side. A filter's recursion is serial in time, so
/// one voice alone keeps the core waiting on each step's result; eight at once keep it busy,
/// and the lanes are plain arrays the compiler turns into SIMD.
const LANES: usize = 8;

type Lanes = [f32; LANES];

/// One control stretch of up to [`LANES`] voice-channels on their way through the filters.
#[derive(Debug, Clone)]
struct Batch {
    /// Lanes taken, and voices in the batch.
    lanes: usize,
    count: usize,
    /// Each voice: its index, its first lane, whether it takes two, its output gains.
    voice: [usize; LANES],
    lane: [usize; LANES],
    stereo: [bool; LANES],
    gains: [[f32; 2]; LANES],
    /// The signal, frame by frame and lane by lane.
    x: [Lanes; CONTROL],
    /// Each filter's states and coefficients, lane by lane.
    st: [[Lanes; 4]; 2],
    a: [[Lanes; 6]; 2],
}

impl Batch {
    fn new() -> Self {
        Self {
            lanes: 0,
            count: 0,
            voice: [0; LANES],
            lane: [0; LANES],
            stereo: [false; LANES],
            gains: [[0.0; 2]; LANES],
            x: [[0.0; LANES]; CONTROL],
            st: [[[0.0; LANES]; 4]; 2],
            a: [[[0.0; LANES]; 6]; 2],
        }
    }
}

/// One oscillator's unison voice over a stretch (all `CONTROL` frames: a fixed count runs
/// faster; past `n` they are thrown away), added into `bl` (and `br` in stereo; in mono
/// `bl` takes the mean of the two gains): on one frame of a table (`tb` unused), or `fx` of
/// the way from frame `ta` to frame `tb` (one phase worked out for both). Returns the phase
/// after `n` frames.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn osc<const MORPH: bool, const STEREO: bool>(
    ta: &[f32; STRIDE],
    tb: &[f32; STRIDE],
    fx: f32,
    p: u32,
    inc: u32,
    [gl, gr]: [f32; 2],
    n: usize,
    bl: &mut [f32; CONTROL],
    br: &mut [f32; CONTROL],
) -> u32 {
    let mut y = [0.0f32; CONTROL];
    let mut q = p;
    for y in y.iter_mut() {
        let i = (q >> 21) as usize & (TABLE - 1);
        let f = (q & 0x1f_ffff) as i32 as f32 * (1.0 / 2_097_152.0);
        let a = ta[i] + (ta[i + 1] - ta[i]) * f;
        *y = if MORPH {
            let b = tb[i] + (tb[i + 1] - tb[i]) * f;
            a + (b - a) * fx
        } else {
            a
        };
        q = q.wrapping_add(inc);
    }
    if STEREO {
        for j in 0..CONTROL {
            bl[j] += y[j] * gl;
            br[j] += y[j] * gr;
        }
    } else {
        let g = 0.5 * (gl + gr);
        for j in 0..CONTROL {
            bl[j] += y[j] * g;
        }
    }
    p.wrapping_add(inc.wrapping_mul(n as u32))
}

/// A filter kind as a number for the batched kernels: 0 off, 1-4 the state-variable filter's
/// low, high, band and notch outputs, 5 the ladder.
fn kernel_code(code: FilterTypeCode) -> u8 {
    match code {
        FilterTypeCode::Off => 0,
        FilterTypeCode::Svf(m) => 1 + m.min(3),
        FilterTypeCode::Ladder => 5,
    }
}

/// Both filters over a stretch of lanes (in series, or side by side and averaged), each lane
/// with its own coefficients `a` (as [`svf_coefs`] / [`ladder_coefs`] give them) and states,
/// each filter after its gain `drive`. Every lane gets exactly what [`svf_tick`] and
/// [`ladder_tick`] would give it. The two filters run in one loop, so the second one's
/// recursion overlaps the first's instead of waiting for the whole stretch.
fn run_filters(
    codes: [FilterTypeCode; 2],
    parallel: bool,
    drive: [f32; 2],
    st: &mut [[Lanes; 4]; 2],
    a: &[[Lanes; 6]; 2],
    x: &mut [Lanes],
) {
    match kernel_code(codes[0]) {
        0 => filters_with::<0>(codes[1], parallel, drive, st, a, x),
        1 => filters_with::<1>(codes[1], parallel, drive, st, a, x),
        2 => filters_with::<2>(codes[1], parallel, drive, st, a, x),
        3 => filters_with::<3>(codes[1], parallel, drive, st, a, x),
        4 => filters_with::<4>(codes[1], parallel, drive, st, a, x),
        _ => filters_with::<5>(codes[1], parallel, drive, st, a, x),
    }
}

#[inline(always)]
fn filters_with<const A: u8>(
    second: FilterTypeCode,
    parallel: bool,
    drive: [f32; 2],
    st: &mut [[Lanes; 4]; 2],
    a: &[[Lanes; 6]; 2],
    x: &mut [Lanes],
) {
    match (kernel_code(second), parallel) {
        (0, false) => filters::<A, 0, false>(drive, st, a, x),
        (1, false) => filters::<A, 1, false>(drive, st, a, x),
        (2, false) => filters::<A, 2, false>(drive, st, a, x),
        (3, false) => filters::<A, 3, false>(drive, st, a, x),
        (4, false) => filters::<A, 4, false>(drive, st, a, x),
        (_, false) => filters::<A, 5, false>(drive, st, a, x),
        (0, true) => filters::<A, 0, true>(drive, st, a, x),
        (1, true) => filters::<A, 1, true>(drive, st, a, x),
        (2, true) => filters::<A, 2, true>(drive, st, a, x),
        (3, true) => filters::<A, 3, true>(drive, st, a, x),
        (4, true) => filters::<A, 4, true>(drive, st, a, x),
        (_, true) => filters::<A, 5, true>(drive, st, a, x),
    }
}

#[inline(always)]
fn filters<const A: u8, const B: u8, const PARALLEL: bool>(
    drive: [f32; 2],
    st: &mut [[Lanes; 4]; 2],
    a: &[[Lanes; 6]; 2],
    x: &mut [Lanes],
) {
    let [mut s1, mut s2] = *st;
    for xs in x.iter_mut() {
        if PARALLEL {
            let mut other = *xs;
            step::<A>(xs, &mut s1, &a[0], drive[0]);
            step::<B>(&mut other, &mut s2, &a[1], drive[1]);
            for l in 0..LANES {
                xs[l] = 0.5 * (xs[l] + other[l]);
            }
        } else {
            step::<A>(xs, &mut s1, &a[0], drive[0]);
            step::<B>(xs, &mut s2, &a[1], drive[1]);
        }
    }
    *st = [s1, s2];
}

/// One frame of filter kind `K` (as [`kernel_code`]) on every lane.
#[inline(always)]
fn step<const K: u8>(xs: &mut Lanes, s: &mut [Lanes; 4], a: &[Lanes; 6], d: f32) {
    match K {
        0 => {}
        5 => {
            for l in 0..LANES {
                let big = a[0][l];
                let u = a[5][l] * soft(xs[l] * d)
                    - ((a[1][l] * s[0][l] + a[2][l] * s[1][l])
                        + (a[3][l] * s[2][l] + a[4][l] * s[3][l]));
                let keep = 1.0 - big;
                let held = [
                    s[0][l] * keep,
                    s[1][l] * keep,
                    s[2][l] * keep,
                    s[3][l] * keep,
                ];
                let y1 = big * u + held[0];
                let y2 = big * y1 + held[1];
                let y3 = big * y2 + held[2];
                let y4 = big * y3 + held[3];
                s[0][l] = 2.0 * y1 - s[0][l];
                s[1][l] = 2.0 * y2 - s[1][l];
                s[2][l] = 2.0 * y3 - s[2][l];
                s[3][l] = 2.0 * y4 - s[3][l];
                xs[l] = y4;
            }
        }
        _ => {
            for l in 0..LANES {
                let x = xs[l] * d;
                let (s1, s2) = (s[0][l], s[1][l]);
                let v3 = x - s2;
                let v1 = a[0][l] * s1 + a[1][l] * v3;
                let v2 = s2 + a[1][l] * s1 + a[2][l] * v3;
                s[0][l] = 2.0 * v1 - s1;
                s[1][l] = 2.0 * v2 - s2;
                xs[l] = match K {
                    1 => v2,
                    2 => x - a[3][l] * v1 - v2,
                    3 => v1,
                    _ => x - a[3][l] * v1,
                };
            }
        }
    }
}

/// What the matrix adds to each destination for voice `v`, at the start of a control stretch.
fn mod_sums(s: &WavetableSettings, v: &Voice, lfo: [f32; 2], wheel: f32, pressure: f32) -> ModSums {
    let mut m = [0.0f32; DESTS];
    for slot in &s.mods {
        if slot.dest == ModDest::None || slot.amount == 0.0 {
            continue;
        }
        let x = match slot.source {
            ModSource::None => continue,
            ModSource::Env2 => v.env[1].level,
            ModSource::Env3 => v.env[2].level,
            ModSource::Lfo1 => lfo[0],
            ModSource::Lfo2 => lfo[1],
            ModSource::Velocity => v.velocity,
            ModSource::Key => (v.note as f32 - 60.0) / 60.0,
            ModSource::ModWheel => wheel,
            ModSource::Pressure => pressure.max(v.x.pressure),
            ModSource::Random => v.random,
        };
        m[slot.dest as usize] += x * slot.amount;
    }
    // The note's own expression (MPE): its bend moves the pitch (12 semitones a unit), its
    // slide opens both filters (6 octaves a unit), its pressure makes it louder.
    if v.x != crate::mpe::Expr::REST {
        m[ModDest::Pitch as usize] += v.x.bend / 12.0;
        m[ModDest::Cutoff1 as usize] += v.x.octaves() / 6.0;
        m[ModDest::Cutoff2 as usize] += v.x.octaves() / 6.0;
        m[ModDest::Volume as usize] += v.x.gain() - 1.0;
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(s: &mut WavetableSynth, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            s.process(a, b);
        }
        (l, r)
    }

    /// Power spectrum (4-term Blackman-Harris window: sidelobes below -92 dB) of `x`, length
    /// a power of two.
    fn spectrum(x: &[f32]) -> Vec<f32> {
        let n = x.len();
        let mut re: Vec<f32> = x
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let a = std::f32::consts::TAU * i as f32 / n as f32;
                let w = 0.35875 - 0.48829 * a.cos() + 0.14128 * (2.0 * a).cos()
                    - 0.01168 * (3.0 * a).cos();
                v * w
            })
            .collect();
        let mut im = vec![0.0; n];
        crate::master::fft(&mut re, &mut im);
        (0..n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect()
    }

    fn pitch(x: &[f32]) -> f32 {
        let crossings = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f32 * FS / x.len() as f32
    }

    fn plain() -> WavetableSettings {
        let mut s = WavetableSettings::default();
        s.filter[0].kind = FilterType::Off;
        s.filter[1].kind = FilterType::Off;
        s.velocity = 0.0;
        s
    }

    /// The bench's patch (two oscillators, sub, ladder into band-pass, LFO and envelope
    /// modulation), with `unison` voices on each oscillator.
    fn busy(unison: u32) -> WavetableSettings {
        let mut s = WavetableSettings::default();
        s.osc[1].on = true;
        s.osc[1].semis = 7.0;
        for o in s.osc.iter_mut() {
            o.unison = unison;
            o.spread = 0.6;
        }
        s.sub = 0.3;
        s.filter[0].kind = FilterType::Ladder;
        s.filter[0].resonance = 0.5;
        s.filter[1].kind = FilterType::BandPass;
        s.mods[0] = ModSlot {
            source: ModSource::Lfo1,
            dest: ModDest::PosA,
            amount: 0.4,
        };
        s.mods[1] = ModSlot {
            source: ModSource::Env3,
            dest: ModDest::PosB,
            amount: 0.5,
        };
        s.mods[2] = ModSlot {
            source: ModSource::Lfo2,
            dest: ModDest::Cutoff1,
            amount: 0.2,
        };
        s
    }

    #[test]
    fn the_batched_voice_loop_sounds_like_the_voice_by_voice_one() {
        // Every path through the batched loop: mono and stereo voices (unison spread, and a
        // pan the matrix moves voice by voice), series and parallel filters of every kind,
        // pitch modulation, noise, the mod wheel's vibrato and a bend, odd block lengths,
        // notes ending (release, idle mid-stretch) and settings changed mid-note.
        let mut cases = vec![busy(1), busy(4), busy(8)];
        let mut s = busy(2);
        s.parallel = true;
        s.filter[0].kind = FilterType::Notch;
        s.filter[1].kind = FilterType::HighPass;
        s.noise = 0.2;
        s.mods[3] = ModSlot {
            source: ModSource::Random,
            dest: ModDest::Pan,
            amount: 0.8,
        };
        s.mods[4] = ModSlot {
            source: ModSource::Lfo1,
            dest: ModDest::Pitch,
            amount: 0.1,
        };
        s.mods[5] = ModSlot {
            source: ModSource::Env2,
            dest: ModDest::Res2,
            amount: 0.3,
        };
        cases.push(s);
        let mut s = busy(1);
        s.filter[0].kind = FilterType::LowPass;
        s.filter[1].kind = FilterType::Off;
        s.filter[0].drive_db = 9.0;
        s.filter[0].key = 1.0;
        s.osc[0].pan = -0.4;
        s.mods[6] = ModSlot {
            source: ModSource::Velocity,
            dest: ModDest::Volume,
            amount: -0.5,
        };
        cases.push(s);
        let mut s = busy(3);
        s.parallel = true;
        s.filter[1].kind = FilterType::Ladder;
        s.env[0].release_ms = 5.0;
        cases.push(s);
        for (ci, settings) in cases.iter().enumerate() {
            for voices in [3usize, 16] {
                let mut a = WavetableSynth::new(voices);
                a.set(settings);
                a.set_table(1, Wavetable::shared(2));
                let mut b = a.clone();
                let mut peak = 0.0f32;
                let mut worst = 0.0f32;
                let blocks = [128usize, 37, 100, 1, 64, 256, 128];
                for step in 0..240 {
                    for w in [&mut a, &mut b] {
                        match step {
                            0 => (0..10).for_each(|i| w.note_on(36 + i * 5, 0.3 + 0.07 * i as f32)),
                            40 => w.control(crate::EventKind::Cc, 1, 0.6),
                            60 => w.control(crate::EventKind::Bend, 0, -0.3),
                            80 => (0..5).for_each(|i| w.note_off(36 + i * 5)),
                            100 => {
                                let mut t = *settings;
                                t.filter[0].cutoff *= 0.5;
                                t.osc[0].position = 0.9;
                                w.set(&t);
                            }
                            150 => w.release_all(),
                            _ => {}
                        }
                    }
                    let len = blocks[step % blocks.len()];
                    let (mut al, mut ar) = (vec![0.0f32; len], vec![0.0f32; len]);
                    let (mut bl, mut br) = (al.clone(), ar.clone());
                    assert_eq!(
                        a.process(&mut al, &mut ar),
                        b.process_reference(&mut bl, &mut br)
                    );
                    for (x, y) in al.iter().chain(&ar).zip(bl.iter().chain(&br)) {
                        peak = peak.max(y.abs());
                        worst = worst.max((x - y).abs());
                    }
                }
                assert!(peak > 0.05, "case {ci}: silent ({peak})");
                assert!(
                    worst <= 1e-6 * peak,
                    "case {ci}, {voices} voices: {worst} against a peak of {peak}"
                );
                assert_eq!(a.active(), b.active());
            }
        }
    }

    #[test]
    fn a_voice_gone_quiet_does_not_ring_down_into_denormals() {
        let mut s = busy(1);
        s.sub = 0.0;
        s.mods = [ModSlot::default(); MODS];
        s.filter[0].cutoff = 60.0;
        s.filter[0].env = 0.0;
        s.filter[1].kind = FilterType::Off;
        let mut w = WavetableSynth::new(1);
        w.set(&s);
        w.note_on(48, 1.0);
        render(&mut w, 4800);
        // Both oscillators silent while the note is held: the filter only rings down.
        s.osc[0].level = 0.0;
        s.osc[1].level = 0.0;
        w.set(&s);
        let mut old = w.clone();
        let denormal = |w: &WavetableSynth| {
            w.voices[0]
                .fs
                .iter()
                .flatten()
                .flatten()
                .any(|x| *x != 0.0 && !x.is_normal())
        };
        let (mut l, mut r) = ([0.0f32; 128], [0.0f32; 128]);
        let (mut seen_old, mut seen_new) = (false, false);
        for _ in 0..1500 {
            w.process(&mut l, &mut r);
            old.process_reference(&mut l, &mut r);
            seen_new |= denormal(&w);
            seen_old |= denormal(&old);
        }
        assert!(w.active());
        assert!(
            seen_old,
            "the unflushed loop goes through denormals (the hazard this guards)"
        );
        assert!(!seen_new, "a denormal filter state");
    }

    #[test]
    fn levels_halve_the_harmonics_as_the_pitch_rises() {
        assert_eq!(level_for(0.0), 0);
        assert_eq!(level_for(20.0 / FS), 0);
        // 440 Hz: 28 kHz / 440 = 63 harmonics allowed, so the 32-harmonic level (5).
        assert_eq!(level_for(440.0 / FS), 5);
        assert_eq!(level_for(880.0 / FS), 6);
        assert_eq!(level_for(20_000.0 / FS), LEVELS - 1);
        for f in [30.0f32, 100.0, 440.0, 1000.0, 5000.0] {
            let k = level_for(f / FS);
            assert!((TOP >> k) as f32 * f <= ALIAS_FREE_HZ, "{f}");
        }
    }

    #[test]
    fn a_built_in_saw_frame_matches_the_harmonics_it_was_made_from() {
        let t = Wavetable::builtin(0);
        assert_eq!(t.frames(), 4);
        // Frame 0 is a sine at every level, peaking at 1.
        let sine = t.level(0, 3);
        for (i, v) in sine.iter().enumerate().take(TABLE).step_by(97) {
            let want = (std::f32::consts::TAU * i as f32 / TABLE as f32).sin();
            assert!((v - want).abs() < 1e-3, "{i}: {v} vs {want}");
        }
        assert_eq!(sine[TABLE], sine[0]);
        // The saw (frame 2) at level 9 has two harmonics: 1 and 1/2.
        let saw = t.level(2, 9);
        let mut re: Vec<f32> = saw[..TABLE].to_vec();
        let mut im = vec![0.0; TABLE];
        crate::master::fft(&mut re, &mut im);
        let mag = |k: usize| (re[k] * re[k] + im[k] * im[k]).sqrt();
        assert!((mag(2) / mag(1) - 0.5).abs() < 1e-3);
        assert!(mag(3) < 1e-3 * mag(1));
    }

    #[test]
    fn a_wav_of_cycles_becomes_frames_and_a_short_one_a_single_frame() {
        let cycles: Vec<f32> = (0..3 * TABLE)
            .map(|i| {
                let f = i / TABLE;
                let t = (i % TABLE) as f32 / TABLE as f32;
                ((f + 1) as f32 * std::f32::consts::TAU * t).sin()
            })
            .collect();
        let t = Wavetable::from_samples(&cycles);
        assert_eq!(t.frames(), 3);
        // Frame 2 is the third harmonic: it vanishes at level 9 (two harmonics) and below.
        assert!(t.level(2, 9).iter().all(|v| v.abs() < 1e-3));
        assert!(t.level(2, 8).iter().any(|v| v.abs() > 0.9));
        let short = Wavetable::from_samples(&[0.0, 1.0, 0.0, -1.0]);
        assert_eq!(short.frames(), 1);
        let long = Wavetable::from_samples(&vec![0.5; 200 * TABLE]);
        assert_eq!(long.frames(), MAX_FRAMES);
        let silent = Wavetable::from_samples(&[]);
        assert!(silent.level(0, 0).iter().all(|v| *v == 0.0));
    }

    #[test]
    fn a_high_note_does_not_alias() {
        // A saw at 3.52 kHz (A7): every partial must sit on a harmonic; what folds back below
        // 20 kHz is alias (a naive saw's 8th harmonic, 28.2 kHz, would land at 19.8 kHz, its
        // 9th at 16.3 kHz). Below -70 dB of the whole.
        let mut s = plain();
        s.osc[0].position = 2.0 / 3.0; // the saw frame of "basic"
        s.env[0].sustain = 1.0; // a steady level: no envelope skirts round the partials
        let mut w = WavetableSynth::new(4);
        w.set(&s);
        w.note_on(105, 1.0);
        let (l, _) = render(&mut w, 8192 + 2048);
        let p = spectrum(&l[2048..]);
        assert!(l[2048..].iter().all(|v| v.abs() < 1.0));
        let bin_hz = FS / 8192.0;
        let f0 = note_hz(105.0);
        let (mut harm, mut alias) = (0.0f64, 0.0f64);
        for (k, v) in p.iter().enumerate().skip(4) {
            let hz = k as f32 * bin_hz;
            if hz > 20_000.0 {
                break;
            }
            let h = (hz / f0).round();
            if h >= 1.0 && (hz - h * f0).abs() < 8.0 * bin_hz {
                harm += *v as f64;
            } else {
                alias += *v as f64;
            }
        }
        let db = 10.0 * (alias / harm).log10();
        assert!(db < -70.0, "alias at {db} dB");
    }

    #[test]
    fn a_note_plays_at_its_pitch_and_position_morphs_the_tone() {
        let mut s = plain();
        let mut w = WavetableSynth::new(8);
        w.set(&s);
        w.note_on(69, 1.0);
        let (l, _) = render(&mut w, 24_000);
        assert!((pitch(&l[2400..]) - 440.0).abs() < 3.0);
        // Position 0 is a sine: little above the fundamental. The square end is rich.
        let bright = |w: &mut WavetableSynth| {
            let (l, _) = render(w, 8192);
            let p = spectrum(&l);
            let k0 = (440.0 / (FS / 8192.0)).round() as usize;
            p[k0 + 10..].iter().sum::<f32>() / p[k0 - 3..k0 + 4].iter().sum::<f32>()
        };
        let sine = bright(&mut w);
        s.osc[0].position = 1.0;
        w.set(&s);
        let square = bright(&mut w);
        assert!(square > 100.0 * sine, "{sine} vs {square}");
        w.note_off(69);
        render(&mut w, 48_000);
        assert!(!w.active());
    }

    #[test]
    fn unison_spreads_across_the_stereo_field() {
        let mut s = plain();
        s.osc[0].position = 0.66;
        let mut w = WavetableSynth::new(4);
        w.set(&s);
        w.note_on(57, 1.0);
        let (l, r) = render(&mut w, 4800);
        assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6), "mono");
        s.osc[0].unison = 8;
        s.osc[0].spread = 1.0;
        s.osc[0].detune = 0.5;
        w.set(&s);
        let (l, r) = render(&mut w, 4800);
        let diff: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 10.0, "{diff}");
        assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 4.0));
    }

    #[test]
    fn filters_stay_stable_at_every_setting() {
        for kind in 1..=5 {
            for res in [0.0, 0.5, 0.95, 1.0] {
                for cutoff in [20.0, 500.0, 5000.0, 23_000.0] {
                    let mut st = [0.0f32; 4];
                    let c = FilterCoefs::of(FilterType::from_index(kind), cutoff, res, 4.0);
                    let (mut peak, mut tail) = (0.0f32, 0.0f32);
                    for i in 0..8 * 48_000 {
                        // A loud square wave in for a second, then silence: it must stay
                        // bounded (resonance rings, up to its Q) and die away.
                        let x = match i {
                            0..48_000 if (i / 50) % 2 == 0 => 1.0,
                            0..48_000 => -1.0,
                            _ => 0.0,
                        };
                        let y = c.tick(&mut st, x);
                        assert!(y.is_finite(), "kind {kind} res {res} cutoff {cutoff}");
                        peak = peak.max(y.abs());
                        if i > 8 * 48_000 - 4800 {
                            tail = tail.max(y.abs());
                        }
                    }
                    assert!(
                        peak < 1000.0,
                        "kind {kind} res {res} cutoff {cutoff}: {peak}"
                    );
                    assert!(
                        tail < 1e-3 * peak.max(1.0),
                        "kind {kind} res {res} cutoff {cutoff}: rings on at {tail}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_ladder_cuts_24_db_an_octave() {
        let gain_at = |hz: f32| {
            let c = FilterCoefs::of(FilterType::Ladder, 500.0, 0.0, 1.0);
            let mut st = [0.0f32; 4];
            let mut peak = 0.0f32;
            for i in 0..48_000 {
                // Quiet, so the soft clip stays about linear.
                let x = 0.1 * (std::f32::consts::TAU * hz * i as f32 / FS).sin();
                let y = c.tick(&mut st, x);
                if i > 24_000 {
                    peak = peak.max(y.abs());
                }
            }
            peak / 0.1
        };
        let (a, b) = (gain_at(1000.0), gain_at(2000.0));
        let slope = 20.0 * (a / b).log10();
        assert!((20.0..28.0).contains(&slope), "{slope} dB/oct");
        assert!(gain_at(50.0) > 0.9);
    }

    #[test]
    fn the_matrix_moves_the_position_and_an_envelope_sweeps_the_filter() {
        let mut s = plain();
        s.mods[0] = ModSlot {
            source: ModSource::Velocity,
            dest: ModDest::PosA,
            amount: 1.0,
        };
        let sums = mod_sums(
            &s,
            &Voice {
                velocity: 0.5,
                ..Voice::IDLE
            },
            [0.0; 2],
            0.0,
            0.0,
        );
        assert_eq!(sums[ModDest::PosA as usize], 0.5);
        s.mods[1] = ModSlot {
            source: ModSource::Lfo1,
            dest: ModDest::Pitch,
            amount: -0.5,
        };
        let sums = mod_sums(&s, &Voice::IDLE, [1.0, 0.0], 0.0, 0.0);
        assert_eq!(sums[ModDest::Pitch as usize], -0.5);
        // Floats round trip: what the page sends lands in its place.
        let mut v = vec![0.0f32; WAVETABLE_FLOATS];
        v[1] = 0.25; // A position
        v[6] = 5.0; // A unison
        v[18] = 0.3; // sub
        v[20] = 5.0; // filter 1 ladder
        v[73] = 0.0; // velocity
        v[74] = -6.0; // gain
        v[WAVETABLE_FLOATS - 5] = 1.0; // the last slot's source: env 2
        v[WAVETABLE_FLOATS - 4] = 6.0; // ...to cutoff 1
        v[WAVETABLE_FLOATS - 3] = 0.5;
        let p = WavetableSettings::from_floats(&v);
        assert_eq!(p.osc[0].position, 0.25);
        assert_eq!(p.osc[0].unison, 5);
        assert_eq!(p.sub, 0.3);
        assert_eq!(p.filter[0].kind, FilterType::Ladder);
        assert_eq!(p.gain_db, -6.0);
        assert_eq!(
            p.mods[MODS - 1],
            ModSlot {
                source: ModSource::Env2,
                dest: ModDest::Cutoff1,
                amount: 0.5
            }
        );
    }

    #[test]
    fn voices_come_from_the_count_given_and_the_oldest_is_stolen() {
        let mut w = WavetableSynth::new(3);
        assert_eq!(w.voices(), 3);
        for n in 60..64 {
            w.note_on(n, 0.8);
        }
        let notes: Vec<u8> = w.voices.iter().map(|v| v.note).collect();
        assert!(!notes.contains(&60), "{notes:?}");
        assert!(notes.contains(&63));
        // The pedal holds a let-go note; letting the pedal up releases it.
        w.control(crate::EventKind::Cc, 64, 1.0);
        w.note_off(63);
        assert!(w.voices.iter().any(|v| v.note == 63 && v.gate));
        w.control(crate::EventKind::Cc, 64, 0.0);
        assert!(w.voices.iter().all(|v| v.note != 63 || !v.gate));
    }

    #[test]
    fn a_missing_table_is_silent_and_tables_swap_back() {
        let mut w = WavetableSynth::with_tables(2, [None, None]);
        w.set(&plain());
        w.note_on(60, 1.0);
        let (l, _) = render(&mut w, 1024);
        assert!(l.iter().all(|v| *v == 0.0));
        let t = Arc::new(Wavetable::builtin(3));
        assert!(w.set_table(0, Some(t.clone())).is_none());
        let (l, _) = render(&mut w, 1024);
        assert!(l.iter().any(|v| v.abs() > 0.01));
        assert!(
            w.set_table(5, Some(t.clone())).is_some(),
            "no such oscillator"
        );
        for i in 0..BUILTINS.len() {
            let t = Wavetable::builtin(i);
            assert!(t.frames() >= 4);
            assert!(t
                .data
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1.0 + 1e-5));
        }
    }
}
