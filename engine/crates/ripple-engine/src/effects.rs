//! A track's modulation, space and band devices: Auto Filter, Chorus, Phaser, the Reverb and
//! Delay, and Multiband Dynamics; a group's and a return's too. Like `devices`, each owns its
//! state, takes its settings as a small `Copy` struct and never allocates once it exists.
//!
//! The Reverb and Delay need far more memory than the rest (a 4 s delay line is 1.5 MB), so a
//! track gets theirs only when one is first switched on: [`crate::Controller::send`] makes it on
//! the control side and hands it over ([`Memory`]) ahead of the settings. Until it arrives the
//! device passes its sound through. A return has both from the start, on and all wet
//! ([`Effects::send`]).

use crate::devices::Device;
use crate::fx::{self, coef_ms, db_to_gain, fast_db, fast_gain, Coefs};
use crate::inserts::{
    BandKind, Eq8, Eq8Band, Eq8Settings, Glue, GlueSettings, InsertLimiter, Redux, ReduxSettings,
    EQ8_BANDS,
};
use crate::master::LimiterSettings;
use crate::SAMPLE_RATE;

const FS: f32 = SAMPLE_RATE as f32;
/// Frames between control updates: LFOs, envelopes and filter coefficients move at this rate.
const CTRL: usize = 16;
/// Frames the inserts and the multiband work through at once (their dry copies live on the stack).
pub const CHUNK: usize = 64;

/// Where the song is, for tempo-synced LFOs and delays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub playing: bool,
    /// The position in quarter notes from bar one, at the block's start.
    pub quarters: f64,
    /// Frames per beat (a quarter note) at the song's tempo.
    pub frames_per_beat: f64,
}

impl Clock {
    /// Stopped, at 120 bpm.
    pub const STOPPED: Clock = Clock {
        playing: false,
        quarters: 0.0,
        frames_per_beat: FS as f64 / 2.0,
    };
}

/// Silences values too small to matter, so filter states never go denormal, and recovers from
/// a blow-up.
#[inline]
fn flush(x: &mut f32) {
    if !x.is_finite() || x.abs() < 1e-20 {
        *x = 0.0;
    }
}

/// A gain glided from `from` to `to` across `n` frames, at frame `i` (reaching `to` on the last).
#[inline]
fn glide(from: f32, to: f32, i: usize, n: usize) -> f32 {
    from + (to - from) * ((i + 1) as f32 / n as f32)
}

/// A cheap tanh (a Padé approximant, exact at 0 and reaching ±1 at ±3), for drive.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

// ---- LFOs ----

/// An LFO's wave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    Sine,
    Triangle,
    SawUp,
    SawDown,
    Square,
    /// A new random level each cycle (sample and hold).
    Random,
}

impl Shape {
    pub const ALL: [Shape; 6] = [
        Shape::Sine,
        Shape::Triangle,
        Shape::SawUp,
        Shape::SawDown,
        Shape::Square,
        Shape::Random,
    ];

    pub fn from_index(i: u32) -> Shape {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }

    /// The wave at `phase` (cycles, 0..1), -1..1. Random gives `held`, the level it holds.
    pub fn at(self, phase: f32, held: f32) -> f32 {
        let p = phase - phase.floor();
        match self {
            Shape::Sine => (std::f32::consts::TAU * p).sin(),
            Shape::Triangle => 1.0 - 4.0 * (p - 0.5).abs(),
            Shape::SawUp => 2.0 * p - 1.0,
            Shape::SawDown => 1.0 - 2.0 * p,
            Shape::Square => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            Shape::Random => held,
        }
    }
}

/// An LFO's speed in cycles per frame: `hz`, or one cycle every `beats` beats when synced.
pub fn lfo_step(sync: bool, hz: f32, beats: f32, frames_per_beat: f64) -> f64 {
    if sync {
        1.0 / (beats.max(1.0 / 64.0) as f64 * frames_per_beat.max(1.0))
    } else {
        hz.max(0.0) as f64 / FS as f64
    }
}

/// Where a synced LFO is at a song position: whole cycles of `beats` beats since bar one, so it
/// lands on the beat however playback got there.
pub fn synced_phase(quarters: f64, beats: f32) -> f64 {
    (quarters / beats.max(1.0 / 64.0) as f64).rem_euclid(1.0)
}

/// One LFO, read by both channels (the right a fixed share of a cycle later).
#[derive(Debug, Clone, Copy)]
pub struct Lfo {
    phase: f64,
    /// Random's levels, per channel, and its generator.
    held: [f32; 2],
    seed: u32,
}

impl Default for Lfo {
    fn default() -> Self {
        Self {
            phase: 0.0,
            held: [0.0; 2],
            seed: 0x2545_f491,
        }
    }
}

impl Lfo {
    /// At the start of a block: a synced LFO follows the song while it plays.
    pub fn begin(&mut self, sync: bool, beats: f32, clock: &Clock) {
        if sync && clock.playing {
            self.phase = synced_phase(clock.quarters, beats);
        }
    }

    fn random(&mut self) -> f32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// Both channels' levels now (the right `offset` cycles on), then moves on `step` cycles.
    pub fn tick(&mut self, shape: Shape, offset: f64, step: f64) -> [f32; 2] {
        let phases = [self.phase, self.phase + offset];
        let out = [
            shape.at(phases[0].fract() as f32, self.held[0]),
            shape.at(phases[1].fract() as f32, self.held[1]),
        ];
        let next = self.phase + step;
        if shape == Shape::Random {
            for (c, p) in phases.iter().enumerate() {
                if (p + step).floor() != p.floor() {
                    self.held[c] = self.random();
                }
            }
        }
        self.phase = next.fract();
        out
    }
}

// ---- Auto Filter ----

/// The Auto Filter's response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterKind {
    #[default]
    LowPass,
    HighPass,
    BandPass,
    Notch,
}

impl FilterKind {
    pub fn from_index(i: u32) -> FilterKind {
        match i {
            1 => FilterKind::HighPass,
            2 => FilterKind::BandPass,
            3 => FilterKind::Notch,
            _ => FilterKind::LowPass,
        }
    }
}

/// The state-variable filter's damping for a resonance 0..1: 2 (Q 0.5) down to 0.04 (Q 25).
/// At 0.3 it is about Butterworth (Q 0.7).
pub fn svf_k(resonance: f32) -> f32 {
    2.0 - 1.96 * resonance.clamp(0.0, 1.0)
}

/// The filter's frequency warp for a cutoff, held below Nyquist.
pub fn svf_g(freq: f32) -> f32 {
    (std::f32::consts::PI * freq.clamp(10.0, 0.45 * FS) / FS).tan()
}

/// A zero-delay-feedback state-variable filter's coefficients (Andrew Simper's, Cytomic).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvfCoefs {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}

impl SvfCoefs {
    pub fn new(g: f32, k: f32) -> Self {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self {
            a1,
            a2,
            a3: g * a2,
            k,
        }
    }
}

/// One channel of the state-variable filter.
#[derive(Debug, Clone, Copy, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// One frame: the filter's response of `kind` to `x`.
    #[inline]
    pub fn tick(&mut self, c: &SvfCoefs, kind: FilterKind, x: f32) -> f32 {
        let v3 = x - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        match kind {
            FilterKind::LowPass => v2,
            FilterKind::HighPass => x - c.k * v1 - v2,
            // Scaled to unity at the centre, whatever the resonance.
            FilterKind::BandPass => c.k * v1,
            FilterKind::Notch => x - c.k * v1,
        }
    }

    pub(crate) fn flush(&mut self) {
        flush(&mut self.ic1);
        flush(&mut self.ic2);
    }
}

/// The analogue filter's gain at `freq` (what the digital one matches, warped near Nyquist), for
/// tests and the curve.
pub fn filter_magnitude(kind: FilterKind, cutoff: f32, resonance: f32, freq: f32) -> f32 {
    let w = freq / cutoff;
    let k = svf_k(resonance);
    let re = 1.0 - w * w;
    let im = k * w;
    let d = (re * re + im * im).sqrt();
    match kind {
        FilterKind::LowPass => 1.0 / d,
        FilterKind::HighPass => w * w / d,
        FilterKind::BandPass => k * w / d,
        FilterKind::Notch => re.abs() / d,
    }
}

/// The envelope follower's level as a share 0..1: -48 dBFS and below is 0, full level 1.
pub fn env_share(level: f32) -> f32 {
    ((fast_db(level) + 48.0) / 48.0).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoFilterSettings {
    pub on: bool,
    pub kind: FilterKind,
    /// Hz, 20..20000.
    pub cutoff: f32,
    /// 0..1.
    pub resonance: f32,
    /// Gain into a soft clip before the filter, dB (0: none).
    pub drive_db: f32,
    /// How far the LFO moves the cutoff, 0..1 (±4 octaves).
    pub lfo_amount: f32,
    pub lfo_shape: Shape,
    /// The LFO follows the song's tempo: one cycle every `lfo_beats` beats.
    pub lfo_sync: bool,
    /// Hz, when not synced.
    pub lfo_rate: f32,
    pub lfo_beats: f32,
    /// How far the right channel's LFO runs ahead, degrees (0..360).
    pub lfo_stereo: f32,
    /// How far the sound's own level moves the cutoff, -1..1 (±4 octaves at full level).
    pub env_amount: f32,
    pub env_attack_ms: f32,
    pub env_release_ms: f32,
    /// How much of the filtered sound is heard, 0..1.
    pub mix: f32,
}

impl Default for AutoFilterSettings {
    fn default() -> Self {
        Self {
            on: false,
            kind: FilterKind::LowPass,
            cutoff: 2000.0,
            resonance: 0.3,
            drive_db: 0.0,
            lfo_amount: 0.0,
            lfo_shape: Shape::Sine,
            lfo_sync: false,
            lfo_rate: 1.0,
            lfo_beats: 1.0,
            lfo_stereo: 0.0,
            env_amount: 0.0,
            env_attack_ms: 5.0,
            env_release_ms: 200.0,
            mix: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AutoFilter {
    s: AutoFilterSettings,
    svf: [Svf; 2],
    lfo: Lfo,
    /// The cutoff in use per channel, log2 Hz (it glides to where it is sent).
    oct: [f32; 2],
    /// The follower's level (a gain).
    env: f32,
    attack: f32,
    release: f32,
    mix: f32,
}

/// How far the cutoff glides each control step towards where it is going (about 5 ms).
fn cutoff_glide() -> f32 {
    (-(CTRL as f32) / (0.005 * FS)).exp()
}

impl AutoFilter {
    pub fn set(&mut self, s: &AutoFilterSettings) {
        if s.on && !self.s.on {
            *self = AutoFilter::default();
            self.oct = [s.cutoff.clamp(20.0, 20_000.0).log2(); 2];
            self.mix = s.mix.clamp(0.0, 1.0);
        }
        self.s = *s;
        self.attack = coef_ms(s.env_attack_ms);
        self.release = coef_ms(s.env_release_ms);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len();
        self.lfo.begin(s.lfo_sync, s.lfo_beats, clock);
        let step = lfo_step(s.lfo_sync, s.lfo_rate, s.lfo_beats, clock.frames_per_beat);
        let k = svf_k(s.resonance);
        let base = s.cutoff.clamp(20.0, 20_000.0).log2();
        let lfo_oct = s.lfo_amount.clamp(0.0, 1.0) * 4.0;
        let env_oct = s.env_amount.clamp(-1.0, 1.0) * 4.0;
        let offset = (s.lfo_stereo.clamp(0.0, 360.0) / 360.0) as f64;
        let drive = (s.drive_db > 0.01).then(|| db_to_gain(s.drive_db));
        let glide_to = cutoff_glide();
        let (mix_from, mix_to) = (self.mix, s.mix.clamp(0.0, 1.0));
        let kind = s.kind;
        let mut i = 0;
        while i < n {
            let end = (i + CTRL).min(n);
            let lfo = if lfo_oct > 0.0 {
                self.lfo.tick(s.lfo_shape, offset, step * (end - i) as f64)
            } else {
                [0.0; 2]
            };
            let env = if env_oct != 0.0 {
                env_share(self.env)
            } else {
                0.0
            };
            let mut c = [SvfCoefs::new(0.0, k); 2];
            for (ch, coefs) in c.iter_mut().enumerate() {
                let target = base + lfo[ch] * lfo_oct + env * env_oct;
                self.oct[ch] = target + glide_to * (self.oct[ch] - target);
                *coefs = SvfCoefs::new(svf_g(self.oct[ch].exp2()), k);
            }
            for j in i..end {
                let (xl, xr) = (left[j], right[j]);
                if env_oct != 0.0 {
                    let x = xl.abs().max(xr.abs());
                    let a = if x > self.env {
                        self.attack
                    } else {
                        self.release
                    };
                    self.env = x + a * (self.env - x);
                }
                let (il, ir) = match drive {
                    Some(g) => (soft_clip(xl * g), soft_clip(xr * g)),
                    None => (xl, xr),
                };
                let yl = self.svf[0].tick(&c[0], kind, il);
                let yr = self.svf[1].tick(&c[1], kind, ir);
                let m = glide(mix_from, mix_to, j, n);
                left[j] = xl + (yl - xl) * m;
                right[j] = xr + (yr - xr) * m;
            }
            i = end;
        }
        self.mix = mix_to;
        for f in &mut self.svf {
            f.flush();
        }
        flush(&mut self.env);
        for o in &mut self.oct {
            if !o.is_finite() {
                *o = base;
            }
        }
    }
}

// ---- Chorus ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChorusSettings {
    pub on: bool,
    /// Three voices a channel (120° apart) in place of one: thicker, like a string ensemble.
    pub ensemble: bool,
    /// Hz.
    pub rate: f32,
    /// How far the delays swing, 0..1 (±6 ms).
    pub depth: f32,
    /// -0.9..0.9.
    pub feedback: f32,
    pub mix: f32,
    /// Vibrato (Live 12's Chorus-Ensemble mode): one voice a side, both in step, no feedback;
    /// the pitch wavers rather than thickening (all wet sounds as a pure vibrato).
    pub vibrato: bool,
}

impl Default for ChorusSettings {
    fn default() -> Self {
        Self {
            on: false,
            ensemble: false,
            rate: 0.8,
            depth: 0.5,
            feedback: 0.0,
            mix: 0.5,
            vibrato: false,
        }
    }
}

/// The chorus's delay line per channel, frames: a power of two longer than the longest delay.
const CHORUS_LEN: usize = 2048;
/// The voices' centre delay and widest swing, ms.
const CHORUS_CENTRE_MS: f32 = 10.0;
const CHORUS_SWING_MS: f32 = 6.0;

/// A chorus voice's delay in frames, for the LFO at `lfo` (-1..1).
pub fn chorus_delay(depth: f32, lfo: f32) -> f32 {
    (CHORUS_CENTRE_MS + CHORUS_SWING_MS * depth.clamp(0.0, 1.0) * lfo) * 0.001 * FS
}

/// Reads a delay line `delay` frames (fractional) behind `write`; `len` is a power of two.
#[inline]
fn read_frac(buf: &[f32], write: usize, delay: f32) -> f32 {
    let mask = buf.len() - 1;
    let d = delay.max(1.0);
    let whole = d as usize;
    let frac = d - whole as f32;
    let a = buf[(write.wrapping_sub(whole)) & mask];
    let b = buf[(write.wrapping_sub(whole + 1)) & mask];
    a + (b - a) * frac
}

#[derive(Debug, Clone)]
pub struct Chorus {
    s: ChorusSettings,
    buf: [Box<[f32]>; 2],
    write: usize,
    /// The LFO as a turning pointer (cos, sin): no sine per frame.
    rot: (f32, f32),
    /// The last wet output per channel, fed back.
    last: [f32; 2],
    mix: f32,
}

impl Default for Chorus {
    fn default() -> Self {
        Self {
            s: ChorusSettings::default(),
            buf: [
                vec![0.0; CHORUS_LEN].into_boxed_slice(),
                vec![0.0; CHORUS_LEN].into_boxed_slice(),
            ],
            write: 0,
            rot: (1.0, 0.0),
            last: [0.0; 2],
            mix: 0.0,
        }
    }
}

impl Chorus {
    pub fn set(&mut self, s: &ChorusSettings) {
        if s.on && !self.s.on {
            for b in &mut self.buf {
                b.fill(0.0);
            }
            self.last = [0.0; 2];
            self.mix = s.mix.clamp(0.0, 1.0);
        }
        self.s = *s;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len();
        let w = std::f32::consts::TAU * s.rate.clamp(0.01, 20.0) / FS;
        let (cw, sw) = (w.cos(), w.sin());
        let fb = if s.vibrato {
            0.0
        } else {
            s.feedback.clamp(-0.9, 0.9)
        };
        let depth = s.depth.clamp(0.0, 1.0);
        // Each voice's phase (as cos, sin of its offset): one a channel, the right 90° on; or
        // three a channel 120° apart, the right 60° on.
        let deg = |d: f32| (d.to_radians().cos(), d.to_radians().sin());
        let (voices, phases): (usize, [[(f32, f32); 3]; 2]) = if s.vibrato {
            // Both sides in step: the pitch moves, the image stays put.
            (1, [[deg(0.0); 3]; 2])
        } else if s.ensemble {
            (
                3,
                [
                    [deg(0.0), deg(120.0), deg(240.0)],
                    [deg(60.0), deg(180.0), deg(300.0)],
                ],
            )
        } else {
            (1, [[deg(0.0); 3], [deg(90.0); 3]])
        };
        let norm = 1.0 / voices as f32;
        let (mix_from, mix_to) = (self.mix, s.mix.clamp(0.0, 1.0));
        let (mut c, mut sn) = self.rot;
        let mask = CHORUS_LEN - 1;
        for i in 0..n {
            let m = glide(mix_from, mix_to, i, n);
            for (ch, x) in [&mut left[i], &mut right[i]].into_iter().enumerate() {
                let buf = &mut self.buf[ch];
                // Fed back, a line would otherwise decay into denormals.
                let v = *x + fb * self.last[ch];
                buf[self.write] = if v.abs() < 1e-20 { 0.0 } else { v };
                let mut wet = 0.0;
                for &(pc, ps) in &phases[ch][..voices] {
                    let lfo = sn * pc + c * ps; // sin(θ + φ)
                    wet += read_frac(buf, self.write, chorus_delay(depth, lfo));
                }
                wet *= norm;
                self.last[ch] = wet;
                *x += (wet - *x) * m;
            }
            self.write = (self.write + 1) & mask;
            (c, sn) = (c * cw - sn * sw, sn * cw + c * sw);
        }
        // Keep the pointer on the unit circle.
        let r = (c * c + sn * sn).sqrt();
        self.rot = if r.is_finite() && r > 0.5 {
            (c / r, sn / r)
        } else {
            (1.0, 0.0)
        };
        self.mix = mix_to;
        for l in &mut self.last {
            flush(l);
        }
    }
}

// ---- Phaser ----

/// The most allpass stages a phaser channel runs.
pub const PHASER_POLES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhaserSettings {
    pub on: bool,
    /// Allpass stages, 2..12 (even): two make one notch.
    pub poles: u32,
    /// The sweep's centre, Hz.
    pub freq: f32,
    /// Hz, when not synced.
    pub rate: f32,
    pub sync: bool,
    pub beats: f32,
    /// How far the sweep goes, 0..1 (±3 octaves).
    pub depth: f32,
    /// -0.95..0.95.
    pub feedback: f32,
    pub mix: f32,
    /// Phaser, Flanger or Doubler (Live 12's Phaser-Flanger modes).
    pub mode: PhaserMode,
    /// Flanger and Doubler: the delay at the sweep's centre, ms (0.1..40).
    pub time_ms: f32,
}

/// The Phaser-Flanger's modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhaserMode {
    /// Allpass stages: notches spread through the spectrum.
    #[default]
    Phaser,
    /// A short delay swept by the LFO, with feedback: notches in a comb, evenly spaced.
    Flanger,
    /// A longer delay (about 10 to 40 ms) gently swept, no feedback: a second player slightly
    /// out of time and tune.
    Doubler,
}

impl PhaserMode {
    pub fn from_index(i: f32) -> Self {
        match i.round() as i32 {
            1 => PhaserMode::Flanger,
            2 => PhaserMode::Doubler,
            _ => PhaserMode::Phaser,
        }
    }
}

impl Default for PhaserSettings {
    fn default() -> Self {
        Self {
            on: false,
            poles: 4,
            freq: 800.0,
            rate: 0.5,
            sync: false,
            beats: 4.0,
            depth: 0.6,
            feedback: 0.3,
            mix: 0.5,
            mode: PhaserMode::Phaser,
            time_ms: 2.5,
        }
    }
}

/// The Flanger's or Doubler's delay, frames, for the LFO at `lfo` (-1..1): the Flanger sweeps
/// from almost nothing to twice its time, the Doubler ±3 ms around its time. Held inside the
/// line ([`CHORUS_LEN`]).
pub fn flanger_delay(mode: PhaserMode, time_ms: f32, depth: f32, lfo: f32) -> f32 {
    let t = time_ms.clamp(0.1, 40.0);
    let d = depth.clamp(0.0, 1.0);
    let ms = match mode {
        PhaserMode::Doubler => t.max(8.0) + 3.0 * d * lfo,
        _ => t * (1.0 + 0.95 * d * lfo),
    };
    (ms * 0.001 * FS).clamp(1.0, (CHORUS_LEN - 4) as f32)
}

/// A first-order allpass's coefficient for a break frequency.
pub fn allpass_coef(freq: f32) -> f32 {
    let t = (std::f32::consts::PI * freq.clamp(10.0, 0.45 * FS) / FS).tan();
    (t - 1.0) / (t + 1.0)
}

#[derive(Debug, Clone)]
pub struct Phaser {
    s: PhaserSettings,
    z: [[f32; PHASER_POLES]; 2],
    last: [f32; 2],
    lfo: Lfo,
    mix: f32,
    /// The Flanger's and Doubler's delay lines (made with the device) and where they write.
    line: [Box<[f32]>; 2],
    write: usize,
}

impl Default for Phaser {
    fn default() -> Self {
        Self {
            s: PhaserSettings::default(),
            z: [[0.0; PHASER_POLES]; 2],
            last: [0.0; 2],
            lfo: Lfo::default(),
            mix: 0.0,
            line: [
                vec![0.0; CHORUS_LEN].into_boxed_slice(),
                vec![0.0; CHORUS_LEN].into_boxed_slice(),
            ],
            write: 0,
        }
    }
}

impl Phaser {
    pub fn set(&mut self, s: &PhaserSettings) {
        if (s.on && !self.s.on) || s.mode != self.s.mode {
            // Starts afresh (in place: nothing is allocated).
            self.z = [[0.0; PHASER_POLES]; 2];
            self.last = [0.0; 2];
            for l in &mut self.line {
                l.fill(0.0);
            }
            if s.on && !self.s.on {
                self.mix = s.mix.clamp(0.0, 1.0);
            }
        }
        self.s = *s;
    }

    /// The Flanger and Doubler: a swept delay (the right side a quarter cycle on).
    fn process_delay(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        let s = self.s;
        let n = left.len();
        self.lfo.begin(s.sync, s.beats, clock);
        let step = lfo_step(s.sync, s.rate, s.beats, clock.frames_per_beat);
        let fb = if s.mode == PhaserMode::Doubler {
            0.0
        } else {
            s.feedback.clamp(-0.95, 0.95)
        };
        let (mix_from, mix_to) = (self.mix, s.mix.clamp(0.0, 1.0));
        let mask = CHORUS_LEN - 1;
        let mut i = 0;
        while i < n {
            let end = (i + CTRL).min(n);
            let lfo = self.lfo.tick(Shape::Sine, 0.25, step * (end - i) as f64);
            let d = [
                flanger_delay(s.mode, s.time_ms, s.depth, lfo[0]),
                flanger_delay(s.mode, s.time_ms, s.depth, lfo[1]),
            ];
            for j in i..end {
                let m = glide(mix_from, mix_to, j, n);
                for (ch, x) in [&mut left[j], &mut right[j]].into_iter().enumerate() {
                    let v = *x + fb * self.last[ch];
                    self.line[ch][self.write] = if v.abs() < 1e-20 { 0.0 } else { v };
                    let y = read_frac(&self.line[ch], self.write, d[ch]);
                    self.last[ch] = y;
                    // The Flanger sums dry and delayed (its notches); Dry/Wet blends towards it.
                    let wet = if s.mode == PhaserMode::Flanger {
                        0.5 * (*x + y)
                    } else {
                        y
                    };
                    *x += (wet - *x) * m;
                }
                self.write = (self.write + 1) & mask;
            }
            i = end;
        }
        self.mix = mix_to;
        for l in &mut self.last {
            flush(l);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            return;
        }
        if self.s.mode != PhaserMode::Phaser {
            self.process_delay(left, right, clock);
            return;
        }
        let s = self.s;
        let n = left.len();
        let poles = ((s.poles.clamp(2, PHASER_POLES as u32) / 2) * 2) as usize;
        self.lfo.begin(s.sync, s.beats, clock);
        let step = lfo_step(s.sync, s.rate, s.beats, clock.frames_per_beat);
        let depth = s.depth.clamp(0.0, 1.0) * 3.0;
        let centre = s.freq.clamp(20.0, 18_000.0);
        let fb = s.feedback.clamp(-0.95, 0.95);
        let (mix_from, mix_to) = (self.mix, s.mix.clamp(0.0, 1.0));
        let mut i = 0;
        while i < n {
            let end = (i + CTRL).min(n);
            let lfo = self.lfo.tick(Shape::Sine, 0.25, step * (end - i) as f64);
            let a = [
                allpass_coef(centre * (depth * lfo[0]).exp2()),
                allpass_coef(centre * (depth * lfo[1]).exp2()),
            ];
            for j in i..end {
                let m = glide(mix_from, mix_to, j, n);
                for (ch, x) in [&mut left[j], &mut right[j]].into_iter().enumerate() {
                    let mut y = *x + fb * self.last[ch];
                    for z in &mut self.z[ch][..poles] {
                        let out = a[ch] * y + *z;
                        *z = y - a[ch] * out;
                        y = out;
                    }
                    self.last[ch] = y;
                    *x += (y - *x) * m;
                }
            }
            i = end;
        }
        self.mix = mix_to;
        for z in self.z.iter_mut().flatten() {
            flush(z);
        }
        for l in &mut self.last {
            flush(l);
        }
    }
}

// ---- Reverb and Delay ----
//
// One device each, on tracks, groups and returns alike: fx.rs's reverb and delay with dry/wet.
// A return's start on and all wet ([`ReverbFxSettings::send`]), which is how the two fixed
// returns of older songs sounded; the other defaults are theirs too.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbFxSettings {
    pub on: bool,
    pub size: f32,
    pub damp: f32,
    pub width: f32,
    pub predelay_ms: f32,
    /// How much of the reverb is heard, 0..1 (the rest is the dry sound).
    pub mix: f32,
}

impl Default for ReverbFxSettings {
    fn default() -> Self {
        Self {
            on: false,
            size: 0.7,
            damp: 0.4,
            width: 1.0,
            predelay_ms: 20.0,
            mix: 0.3,
        }
    }
}

impl ReverbFxSettings {
    /// A return's: on and all wet.
    pub fn send() -> Self {
        Self {
            on: true,
            mix: 1.0,
            ..Self::default()
        }
    }

    /// The reverb's own settings (what fx.rs's takes).
    pub fn reverb(&self) -> fx::ReverbSettings {
        fx::ReverbSettings {
            size: self.size,
            damp: self.damp,
            width: self.width,
            predelay_ms: self.predelay_ms,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DelayFxSettings {
    pub on: bool,
    /// The time follows the song's tempo (`beats`), or is `ms`.
    pub sync: bool,
    pub beats: f32,
    pub ms: f32,
    pub feedback: f32,
    pub ping_pong: bool,
    /// The echoes darken above this, Hz.
    pub tone: f32,
    pub mix: f32,
}

impl Default for DelayFxSettings {
    fn default() -> Self {
        Self {
            on: false,
            sync: true,
            beats: 0.75,
            ms: 375.0,
            feedback: 0.35,
            ping_pong: true,
            tone: 6000.0,
            mix: 0.3,
        }
    }
}

impl DelayFxSettings {
    /// A return's: on and all wet.
    pub fn send() -> Self {
        Self {
            on: true,
            mix: 1.0,
            ..Self::default()
        }
    }
}

/// A delay's time in frames: `beats` of the tempo when synced, else `ms`.
pub fn delay_frames(sync: bool, beats: f32, ms: f32, frames_per_beat: f64) -> f64 {
    if sync {
        beats.max(0.0) as f64 * frames_per_beat
    } else {
        ms.max(0.0) as f64 * 0.001 * FS as f64
    }
}

/// The big buffers a Reverb or Delay needs, made on the control side.
#[derive(Debug)]
pub enum Memory {
    Reverb(Box<fx::Reverb>),
    Delay(Box<fx::Delay>),
}

impl Memory {
    pub fn reverb() -> Memory {
        Memory::Reverb(Box::default())
    }
    pub fn delay() -> Memory {
        Memory::Delay(Box::default())
    }
}

/// Runs an all-wet effect over the block in chunks and mixes it with the dry sound.
fn wet_dry(
    left: &mut [f32],
    right: &mut [f32],
    from: f32,
    to: f32,
    mut wet: impl FnMut(&mut [f32], &mut [f32]),
) {
    if from >= 1.0 && to >= 1.0 {
        // All wet (a return's): the effect alone, exactly.
        wet(left, right);
        return;
    }
    let n = left.len();
    let mut dry = [[0.0f32; CHUNK]; 2];
    let mut i = 0;
    while i < n {
        let end = (i + CHUNK).min(n);
        let len = end - i;
        dry[0][..len].copy_from_slice(&left[i..end]);
        dry[1][..len].copy_from_slice(&right[i..end]);
        wet(&mut left[i..end], &mut right[i..end]);
        for j in 0..len {
            let m = glide(from, to, i + j, n);
            left[i + j] = dry[0][j] + (left[i + j] - dry[0][j]) * m;
            right[i + j] = dry[1][j] + (right[i + j] - dry[1][j]) * m;
        }
        i = end;
    }
}

#[derive(Debug, Default)]
pub struct ReverbFx {
    s: ReverbFxSettings,
    mem: Option<Box<fx::Reverb>>,
    mix: f32,
}

impl ReverbFx {
    pub fn set(&mut self, s: &ReverbFxSettings) {
        if s.on && !self.s.on {
            self.mix = s.mix.clamp(0.0, 1.0);
        }
        self.s = *s;
        if let Some(r) = &mut self.mem {
            r.set(&s.reverb());
        }
    }

    /// Takes its buffers; gives back any it had.
    pub fn give(&mut self, mem: Box<fx::Reverb>) -> Option<Box<fx::Reverb>> {
        let old = self.mem.replace(mem);
        let s = self.s;
        self.s.on = false;
        self.set(&s);
        old
    }

    pub fn has_memory(&self) -> bool {
        self.mem.is_some()
    }

    /// How long it rings on after its input stops, frames (0 while off).
    pub fn tail(&self) -> u64 {
        match &self.mem {
            Some(r) if self.s.on && self.s.mix > 0.0 => r.tail(),
            _ => 0,
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let Some(r) = &mut self.mem else { return };
        if !self.s.on {
            return;
        }
        let to = self.s.mix.clamp(0.0, 1.0);
        wet_dry(left, right, self.mix, to, |l, r2| r.process(l, r2));
        self.mix = to;
    }
}

#[derive(Debug, Default)]
pub struct DelayFx {
    s: DelayFxSettings,
    mem: Option<Box<fx::Delay>>,
    mix: f32,
}

impl DelayFx {
    pub fn set(&mut self, s: &DelayFxSettings) {
        if s.on && !self.s.on {
            self.mix = s.mix.clamp(0.0, 1.0);
        }
        self.s = *s;
        if let Some(d) = &mut self.mem {
            d.set(&fx::DelaySettings {
                beats: 1.0, // the time is given in frames per "beat" when it runs
                feedback: s.feedback,
                ping_pong: s.ping_pong,
                tone: s.tone,
            });
        }
    }

    pub fn give(&mut self, mem: Box<fx::Delay>) -> Option<Box<fx::Delay>> {
        let old = self.mem.replace(mem);
        let s = self.s;
        self.s.on = false;
        self.set(&s);
        old
    }

    pub fn has_memory(&self) -> bool {
        self.mem.is_some()
    }

    /// How long it rings on after its input stops at this tempo (`frames_per_beat`), frames.
    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        let s = &self.s;
        match &self.mem {
            Some(d) if s.on && s.mix > 0.0 => {
                d.tail(delay_frames(s.sync, s.beats, s.ms, frames_per_beat).max(1.0))
            }
            _ => 0,
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        let Some(d) = &mut self.mem else { return };
        if !self.s.on {
            return;
        }
        let s = self.s;
        let frames = delay_frames(s.sync, s.beats, s.ms, clock.frames_per_beat).max(1.0);
        let to = s.mix.clamp(0.0, 1.0);
        wet_dry(left, right, self.mix, to, |l, r| d.process(l, r, frames));
        self.mix = to;
    }
}

// ---- Multiband Dynamics ----

/// One band's dynamics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandSettings {
    /// Above this level (dBFS) the band is turned down by `ratio`.
    pub above: f32,
    pub ratio: f32,
    /// Below this level the band is brought up by `below_ratio` (1: not at all), like OTT.
    pub below: f32,
    pub below_ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// The band's level afterwards, dB.
    pub gain_db: f32,
}

impl BandSettings {
    const fn new(attack_ms: f32, release_ms: f32) -> Self {
        Self {
            above: -18.0,
            ratio: 3.0,
            below: -40.0,
            below_ratio: 1.0,
            attack_ms,
            release_ms,
            gain_db: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MultibandSettings {
    pub on: bool,
    /// The crossovers between low and mid, and mid and high, Hz.
    pub low_freq: f32,
    pub high_freq: f32,
    /// Low, mid, high.
    pub bands: [BandSettings; 3],
    /// How much of the dynamics is applied, 0..1 (the bands' gains always are).
    pub amount: f32,
    pub output_db: f32,
}

impl Default for MultibandSettings {
    fn default() -> Self {
        Self {
            on: false,
            low_freq: 200.0,
            high_freq: 2500.0,
            bands: [
                BandSettings::new(20.0, 150.0),
                BandSettings::new(10.0, 100.0),
                BandSettings::new(5.0, 80.0),
            ],
            amount: 1.0,
            output_db: 0.0,
        }
    }
}

/// The most a band is brought up from below, dB.
pub const LIFT_MAX: f32 = 24.0;
/// Below this level nothing is brought up (so silence and hiss stay down), fading in over 12 dB.
pub const LIFT_FLOOR: f32 = -80.0;

/// A band's gain change for a level `x_db`, dB: turned down above `above` by `ratio`, brought
/// up below `below` by `below_ratio` (at most [`LIFT_MAX`], and not near silence).
pub fn band_gain_db(x_db: f32, above: f32, ratio: f32, below: f32, below_ratio: f32) -> f32 {
    let mut g = 0.0;
    if x_db > above {
        g -= (x_db - above) * (1.0 - 1.0 / ratio.max(1.0));
    }
    if x_db < below && below_ratio > 1.0 {
        let lift = ((below - x_db) * (1.0 - 1.0 / below_ratio)).min(LIFT_MAX);
        g += lift * ((x_db - LIFT_FLOOR) / 12.0).clamp(0.0, 1.0);
    }
    g
}

/// A second-order allpass with a Butterworth pair of poles at `freq`: what a Linkwitz-Riley
/// crossover's two halves add up to, so the low band can be put in phase with the other two.
pub fn all_pass(freq: f32) -> Coefs {
    let w = 2.0 * std::f64::consts::PI * freq as f64 / SAMPLE_RATE as f64;
    let (c, s) = (w.cos(), w.sin());
    let alpha = s / std::f64::consts::SQRT_2;
    let a0 = 1.0 + alpha;
    Coefs {
        b0: ((1.0 - alpha) / a0) as f32,
        b1: (-2.0 * c / a0) as f32,
        b2: 1.0,
        a1: (-2.0 * c / a0) as f32,
        a2: ((1.0 - alpha) / a0) as f32,
    }
}

/// The crossovers, held apart and in range: low 30..2000 Hz, high at least 1.5 times it.
pub fn crossovers(low: f32, high: f32) -> (f32, f32) {
    let low = low.clamp(30.0, 2000.0);
    (low, high.clamp(low * 1.5, 16_000.0))
}

/// Three bands with 4th-order Linkwitz-Riley crossovers: low, mid and high add up to the input
/// through an allpass (flat in level).
///
/// Nine biquads a channel, run side by side in one loop: the low band's chain and the rest's are
/// independent, so the processor overlaps them (four sections deep, not nine).
#[derive(Debug, Clone, Copy)]
pub struct Crossover {
    /// Low pass and high pass at the low crossover, low pass and high pass at the high one, and
    /// the high one's allpass: in use, and where they glide to.
    c: [Coefs; 5],
    to: [Coefs; 5],
    /// Per channel, the nine sections' states: low pass twice, allpass (low band); high pass
    /// twice (the rest); low pass twice (mid); high pass twice (high).
    z: [[[f32; 2]; 9]; 2],
}

impl Default for Crossover {
    fn default() -> Self {
        Self {
            c: [Coefs::IDENTITY; 5],
            to: [Coefs::IDENTITY; 5],
            z: [[[0.0; 2]; 9]; 2],
        }
    }
}

#[inline(always)]
fn tick(c: &Coefs, z: &mut [f32; 2], x: f32) -> f32 {
    // Transposed direct form II.
    let y = c.b0 * x + z[0];
    z[0] = c.b1 * x - c.a1 * y + z[1];
    z[1] = c.b2 * x - c.a2 * y;
    y
}

fn lerp_coefs(a: &Coefs, b: &Coefs, t: f32) -> Coefs {
    let m = |x: f32, y: f32| x + (y - x) * t;
    Coefs {
        b0: m(a.b0, b.b0),
        b1: m(a.b1, b.b1),
        b2: m(a.b2, b.b2),
        a1: m(a.a1, b.a1),
        a2: m(a.a2, b.a2),
    }
}

impl Crossover {
    /// New crossovers, glided to across the next block (or at once, with `snap`).
    pub fn set(&mut self, low: f32, high: f32, snap: bool) {
        let (low, high) = crossovers(low, high);
        self.to = [
            Coefs::low_pass(low),
            Coefs::high_pass(low),
            Coefs::low_pass(high),
            Coefs::high_pass(high),
            all_pass(high),
        ];
        if snap {
            self.c = self.to;
        }
    }

    /// Splits `l`/`r` (at most CHUNK frames) into the three bands.
    pub fn split(&mut self, l: &[f32], r: &[f32], bands: &mut [[[f32; CHUNK]; 2]; 3]) {
        let n = l.len();
        let mut i = 0;
        while i < n {
            // Coefficients glide in steps of 16 frames, as the EQ's do.
            let end = (i + CTRL).min(n);
            let c = if self.c == self.to {
                self.to
            } else {
                let t = end as f32 / n as f32;
                std::array::from_fn(|k| lerp_coefs(&self.c[k], &self.to[k], t))
            };
            for j in i..end {
                for (ch, x) in [l[j], r[j]].into_iter().enumerate() {
                    let z = &mut self.z[ch];
                    let [z0, z1, z2, z3, z4, z5, z6, z7, z8] = z;
                    let lo = tick(&c[4], z2, tick(&c[0], z1, tick(&c[0], z0, x)));
                    let rest = tick(&c[1], z4, tick(&c[1], z3, x));
                    let mid = tick(&c[2], z6, tick(&c[2], z5, rest));
                    let hi = tick(&c[3], z8, tick(&c[3], z7, rest));
                    bands[0][ch][j] = lo;
                    bands[1][ch][j] = mid;
                    bands[2][ch][j] = hi;
                }
            }
            i = end;
        }
        self.c = self.to;
        for z in self.z.iter_mut().flatten().flatten() {
            flush(z);
        }
    }
}

/// Frames a band's detector looks at per gain step.
const MB_STEP: usize = 8;

#[derive(Debug, Clone, Copy, Default)]
pub struct Multiband {
    s: MultibandSettings,
    xo: Crossover,
    /// Per band: the detector's level (dB), the gain in use (linear) and the smoothing
    /// coefficients per step (attack, release).
    level: [f32; 3],
    gain: [f32; 3],
    coefs: [(f32, f32); 3],
    /// The deepest cut and the highest lift per band in the last block, dB (for a meter).
    pub moves: [f32; 3],
}

impl Multiband {
    pub fn set(&mut self, s: &MultibandSettings) {
        let start = s.on && !self.s.on;
        if start {
            *self = Multiband::default();
            self.level = [-120.0; 3];
            self.gain = [1.0; 3];
        }
        self.s = *s;
        self.xo.set(s.low_freq, s.high_freq, start);
        for (c, b) in self.coefs.iter_mut().zip(&s.bands) {
            let per = |ms: f32| coef_ms(ms).powi(MB_STEP as i32);
            *c = (per(b.attack_ms), per(b.release_ms));
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let amount = s.amount.clamp(0.0, 1.0);
        let out = db_to_gain(s.output_db);
        let n = left.len();
        let mut bands = [[[0.0f32; CHUNK]; 2]; 3];
        let mut moves = [0.0f32; 3];
        let mut i = 0;
        while i < n {
            let end = (i + CHUNK).min(n);
            let len = end - i;
            self.xo.split(&left[i..end], &right[i..end], &mut bands);
            left[i..end].fill(0.0);
            right[i..end].fill(0.0);
            for (b, [bl, br]) in bands.iter().enumerate() {
                let bs = &s.bands[b];
                let (att, rel) = self.coefs[b];
                let mut j = 0;
                while j < len {
                    let e = (j + MB_STEP).min(len);
                    let mut peak = 0.0f32;
                    for k in j..e {
                        peak = peak.max(bl[k].abs()).max(br[k].abs());
                    }
                    let x = fast_db(peak);
                    let lv = self.level[b];
                    let a = if x > lv { att } else { rel };
                    let lv = x + a * (lv - x);
                    self.level[b] = if lv.is_finite() { lv } else { -120.0 };
                    let dyn_db =
                        band_gain_db(self.level[b], bs.above, bs.ratio, bs.below, bs.below_ratio)
                            * amount;
                    if dyn_db.abs() > moves[b].abs() {
                        moves[b] = dyn_db;
                    }
                    let to = fast_gain(dyn_db + bs.gain_db) * out;
                    let mut g = self.gain[b];
                    let step = (to - g) / (e - j) as f32;
                    for k in j..e {
                        g += step;
                        left[i + k] += bl[k] * g;
                        right[i + k] += br[k] * g;
                    }
                    self.gain[b] = to;
                    j = e;
                }
            }
            i = end;
        }
        self.moves = moves;
    }
}

// ---- Settings, as one command ----

/// One of these devices' settings, as [`crate::Command::SetTrackEffect`] carries them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    AutoFilter(AutoFilterSettings),
    Chorus(ChorusSettings),
    Phaser(PhaserSettings),
    Reverb(ReverbFxSettings),
    Delay(DelayFxSettings),
    Multiband(MultibandSettings),
    Glue(GlueSettings),
    Limiter(LimiterSettings),
    Eq8(Eq8Settings),
    Redux(ReduxSettings),
}

/// How many numbers [`Effect::from_floats`] reads at most.
pub const EFFECT_FLOATS: usize = 48;

impl Effect {
    pub fn device(&self) -> Device {
        match self {
            Effect::AutoFilter(_) => Device::AutoFilter,
            Effect::Chorus(_) => Device::Chorus,
            Effect::Phaser(_) => Device::Phaser,
            Effect::Reverb(_) => Device::Reverb,
            Effect::Delay(_) => Device::Delay,
            Effect::Multiband(_) => Device::Multiband,
            Effect::Glue(_) => Device::Glue,
            Effect::Limiter(_) => Device::Limiter,
            Effect::Eq8(_) => Device::Eq8,
            Effect::Redux(_) => Device::Redux,
        }
    }

    /// The settings from a list of numbers, the form the page sends (app/web/lite/mixwasm.js
    /// `effectFloats`), in this order; switches are 0 or 1, choices their index:
    ///
    /// * Auto Filter: on, kind (lp hp bp notch), cutoff, resonance, drive, LFO amount, LFO shape
    ///   (sine triangle saw-up saw-down square random), LFO sync, LFO rate (Hz), LFO beats, LFO
    ///   stereo (degrees), envelope amount, envelope attack, envelope release, mix.
    /// * Chorus: on, ensemble, rate, depth, feedback, mix, vibrato.
    /// * Phaser: on, poles, freq, rate, sync, beats, depth, feedback, mix, mode (phaser flanger
    ///   doubler), time (ms).
    /// * Reverb: on, size, damp, width, predelay, mix.
    /// * Delay: on, sync, beats, ms, feedback, ping-pong, tone, mix.
    /// * Multiband: on, low crossover, high crossover, amount, output, then per band (low, mid,
    ///   high) above, ratio, below, below ratio, attack, release, gain.
    /// * Glue: on, threshold, ratio, attack (ms), release (ms, 0 auto), makeup, range, soft clip,
    ///   mix.
    /// * Limiter: on, gain, ceiling, release (ms).
    /// * EQ Eight: on, output (dB), then per band (8): on, kind (low cut 48, low cut 12, low
    ///   shelf, bell, notch, high shelf, high cut 12, high cut 48), freq, gain, Q.
    /// * Redux: on, bits, rate (Hz), mix.
    ///
    /// `None` for another device or too few numbers.
    pub fn from_floats(device: Device, v: &[f32]) -> Option<Effect> {
        let need = match device {
            Device::AutoFilter => 15,
            Device::Chorus | Device::Reverb => 6,
            Device::Phaser => 9,
            Device::Delay => 8,
            Device::Multiband => 26,
            Device::Glue => 9,
            Device::Limiter | Device::Redux => 4,
            Device::Eq8 => 2 + 5 * EQ8_BANDS,
            _ => return None,
        };
        if v.len() < need {
            return None;
        }
        let b = |i: usize| v[i] != 0.0;
        Some(match device {
            Device::AutoFilter => Effect::AutoFilter(AutoFilterSettings {
                on: b(0),
                kind: FilterKind::from_index(v[1] as u32),
                cutoff: v[2],
                resonance: v[3],
                drive_db: v[4],
                lfo_amount: v[5],
                lfo_shape: Shape::from_index(v[6] as u32),
                lfo_sync: b(7),
                lfo_rate: v[8],
                lfo_beats: v[9],
                lfo_stereo: v[10],
                env_amount: v[11],
                env_attack_ms: v[12],
                env_release_ms: v[13],
                mix: v[14],
            }),
            Device::Chorus => Effect::Chorus(ChorusSettings {
                on: b(0),
                ensemble: b(1),
                rate: v[2],
                depth: v[3],
                feedback: v[4],
                mix: v[5],
                // Later numbers: older senders leave them out (or 0).
                vibrato: v.get(6).is_some_and(|&x| x != 0.0),
            }),
            Device::Phaser => Effect::Phaser(PhaserSettings {
                on: b(0),
                poles: v[1].max(0.0) as u32,
                freq: v[2],
                rate: v[3],
                sync: b(4),
                beats: v[5],
                depth: v[6],
                feedback: v[7],
                mix: v[8],
                mode: PhaserMode::from_index(v.get(9).copied().unwrap_or(0.0)),
                time_ms: v
                    .get(10)
                    .copied()
                    .filter(|t| *t > 0.0)
                    .unwrap_or(2.5)
                    .clamp(0.1, 40.0),
            }),
            Device::Reverb => Effect::Reverb(ReverbFxSettings {
                on: b(0),
                size: v[1],
                damp: v[2],
                width: v[3],
                predelay_ms: v[4],
                mix: v[5],
            }),
            Device::Delay => Effect::Delay(DelayFxSettings {
                on: b(0),
                sync: b(1),
                beats: v[2],
                ms: v[3],
                feedback: v[4],
                ping_pong: b(5),
                tone: v[6],
                mix: v[7],
            }),
            Device::Glue => Effect::Glue(GlueSettings {
                on: b(0),
                threshold_db: v[1],
                ratio: v[2],
                attack_ms: v[3],
                release_ms: v[4],
                makeup_db: v[5],
                range_db: v[6],
                soft_clip: b(7),
                mix: v[8],
            }),
            Device::Limiter => Effect::Limiter(LimiterSettings {
                on: b(0),
                gain_db: v[1],
                ceiling_db: v[2],
                release_ms: v[3],
            }),
            Device::Eq8 => Effect::Eq8(Eq8Settings {
                on: b(0),
                output_db: v[1],
                bands: std::array::from_fn(|k| {
                    let o = 2 + 5 * k;
                    Eq8Band {
                        on: b(o),
                        kind: BandKind::from_index(v[o + 1].max(0.0) as u32),
                        freq: v[o + 2],
                        gain_db: v[o + 3],
                        q: v[o + 4],
                    }
                }),
            }),
            Device::Redux => Effect::Redux(ReduxSettings {
                on: b(0),
                bits: v[1],
                rate: v[2],
                mix: v[3],
            }),
            _ => {
                let band = |o: usize| BandSettings {
                    above: v[o],
                    ratio: v[o + 1],
                    below: v[o + 2],
                    below_ratio: v[o + 3],
                    attack_ms: v[o + 4],
                    release_ms: v[o + 5],
                    gain_db: v[o + 6],
                };
                Effect::Multiband(MultibandSettings {
                    on: b(0),
                    low_freq: v[1],
                    high_freq: v[2],
                    amount: v[3],
                    output_db: v[4],
                    bands: [band(5), band(12), band(19)],
                })
            }
        })
    }

    /// Whether it is switched on.
    pub fn on(&self) -> bool {
        match self {
            Effect::AutoFilter(s) => s.on,
            Effect::Chorus(s) => s.on,
            Effect::Phaser(s) => s.on,
            Effect::Reverb(s) => s.on,
            Effect::Delay(s) => s.on,
            Effect::Multiband(s) => s.on,
            Effect::Glue(s) => s.on,
            Effect::Limiter(s) => s.on,
            Effect::Eq8(s) => s.on,
            Effect::Redux(s) => s.on,
        }
    }
}

/// A track's set of these devices (boxed on the track: the chorus's lines are 16 kB).
#[derive(Debug, Default)]
pub struct Effects {
    pub auto_filter: AutoFilter,
    pub chorus: Chorus,
    pub phaser: Phaser,
    pub reverb: ReverbFx,
    pub delay: DelayFx,
    pub multiband: Multiband,
    pub glue: Glue,
    pub limiter: InsertLimiter,
    pub eq8: Eq8,
    pub redux: Redux,
}

impl Effects {
    /// A return's: the reverb and delay with their buffers, on and all wet (made on the control
    /// side, with the engine).
    pub fn send() -> Self {
        let mut e = Self::default();
        e.reverb.give(Box::default());
        e.reverb.set(&ReverbFxSettings::send());
        e.delay.give(Box::default());
        e.delay.set(&DelayFxSettings::send());
        e
    }

    /// Runs one of its devices; false for a device that isn't one of these.
    #[inline]
    pub fn run(&mut self, d: Device, left: &mut [f32], right: &mut [f32], clock: &Clock) -> bool {
        match d {
            Device::AutoFilter => self.auto_filter.process(left, right, clock),
            Device::Chorus => self.chorus.process(left, right),
            Device::Phaser => self.phaser.process(left, right, clock),
            Device::Reverb => self.reverb.process(left, right),
            Device::Delay => self.delay.process(left, right, clock),
            Device::Multiband => self.multiband.process(left, right),
            Device::Glue => self.glue.process(left, right),
            Device::Limiter => self.limiter.process(left, right),
            Device::Eq8 => self.eq8.process(left, right),
            Device::Redux => self.redux.process(left, right),
            _ => return false,
        }
        true
    }

    /// How long the devices in `chain` ring on once their input stops, frames, at this tempo:
    /// the reverb's and the delay's tails, and a little for the filters' and modulation's.
    pub fn tail(&self, chain: &crate::devices::Chain, frames_per_beat: f64) -> u64 {
        let mut t = 0;
        if chain.has(Device::Reverb) {
            t = t.max(self.reverb.tail());
        }
        if chain.has(Device::Delay) {
            t = t.max(self.delay.tail(frames_per_beat));
        }
        let short = (self.auto_filter.s.on && chain.has(Device::AutoFilter))
            || (self.chorus.s.on && chain.has(Device::Chorus))
            || (self.phaser.s.on && chain.has(Device::Phaser));
        if short {
            t = t.max(SAMPLE_RATE as u64 / 5);
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / FS).sin())
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn db(x: f32) -> f32 {
        20.0 * x.log10()
    }

    /// Runs a stereo processor over a mono sine in blocks of 128; the steady part's RMS.
    fn through(freq: f32, mut f: impl FnMut(&mut [f32], &mut [f32])) -> f32 {
        let x = sine(freq, 0.5, 48_000);
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            f(a, b);
        }
        rms(&l[24_000..]) / rms(&x[24_000..])
    }

    #[test]
    fn lfo_shapes_span_minus_one_to_one() {
        for shape in Shape::ALL {
            for i in 0..100 {
                let v = shape.at(i as f32 / 100.0, 0.3);
                assert!((-1.0..=1.0).contains(&v), "{shape:?}");
            }
        }
        assert!(Shape::Sine.at(0.25, 0.0) > 0.999);
        assert_eq!(Shape::Triangle.at(0.5, 0.0), 1.0);
        assert_eq!(Shape::SawUp.at(0.0, 0.0), -1.0);
        assert_eq!(Shape::Square.at(0.75, 0.0), -1.0);
        assert_eq!(Shape::Random.at(0.4, 0.3), 0.3);
        assert_eq!(Shape::from_index(5), Shape::Random);
        assert_eq!(Shape::from_index(99), Shape::Sine);
    }

    #[test]
    fn a_synced_lfo_follows_the_tempo_and_the_song_position() {
        // At 120 bpm a beat is 24000 frames: a 1-beat LFO turns once in 24000 frames, a 1/16
        // (a quarter beat) four times as fast.
        let fpb = 24_000.0;
        assert!((lfo_step(true, 0.0, 1.0, fpb) * 24_000.0 - 1.0).abs() < 1e-12);
        assert!((lfo_step(true, 0.0, 0.25, fpb) * 6_000.0 - 1.0).abs() < 1e-12);
        assert!((lfo_step(false, 2.0, 1.0, fpb) * 24_000.0 - 1.0).abs() < 1e-12);
        // Wherever playback starts, it is where the song says: two beats and a half into a 2-beat
        // cycle is a quarter of the way round.
        assert!((synced_phase(2.5, 2.0) - 0.25).abs() < 1e-12);
        assert!((synced_phase(-0.5, 2.0) - 0.75).abs() < 1e-12);
        let mut lfo = Lfo::default();
        lfo.begin(
            true,
            2.0,
            &Clock {
                playing: true,
                quarters: 2.5,
                frames_per_beat: fpb,
            },
        );
        let v = lfo.tick(Shape::SawUp, 0.25, 0.0);
        assert!((v[0] - -0.5).abs() < 1e-5, "{v:?}");
        assert!(
            v[1].abs() < 1e-5,
            "the right channel a quarter cycle on: {v:?}"
        );
        // Stopped, it runs free from where it was.
        lfo.begin(true, 2.0, &Clock::STOPPED);
        assert!((lfo.tick(Shape::SawUp, 0.0, 0.0)[0] - -0.5).abs() < 1e-5);
    }

    #[test]
    fn random_holds_a_level_for_a_cycle() {
        let mut lfo = Lfo::default();
        let mut seen = Vec::new();
        for _ in 0..40 {
            seen.push(lfo.tick(Shape::Random, 0.0, 0.1)[0]);
        }
        // Ten steps a cycle: the level changes only on the cycle's turn.
        let changes = seen.windows(2).filter(|w| w[0] != w[1]).count();
        assert!((3..=4).contains(&changes), "{changes}");
    }

    #[test]
    fn the_filter_is_3_db_down_at_its_cutoff_and_its_slopes_are_right() {
        // Resonance 0.3 is Q 0.70: each response is -3 dB (or the band-pass 0 dB) at the cutoff.
        let k = svf_k(0.3);
        assert!((1.0 / k - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01);
        let run = |kind: FilterKind, freq: f32| {
            let c = SvfCoefs::new(svf_g(1000.0), k);
            let mut f = Svf::default();
            let x = sine(freq, 0.5, 48_000);
            let y: Vec<f32> = x.iter().map(|v| f.tick(&c, kind, *v)).collect();
            db(rms(&y[24_000..]) / rms(&x[24_000..]))
        };
        for kind in [FilterKind::LowPass, FilterKind::HighPass] {
            let at = run(kind, 1000.0);
            assert!((at - -3.0).abs() < 0.2, "{kind:?} at the cutoff: {at} dB");
        }
        assert!(run(FilterKind::BandPass, 1000.0).abs() < 0.2);
        assert!(run(FilterKind::Notch, 1000.0) < -40.0);
        // 12 dB an octave beyond.
        assert!(run(FilterKind::LowPass, 4000.0) < -22.0);
        assert!(run(FilterKind::HighPass, 250.0) < -22.0);
        assert!(run(FilterKind::LowPass, 100.0).abs() < 0.1);
        // And the curve the page draws agrees.
        let m = filter_magnitude(FilterKind::LowPass, 1000.0, 0.3, 1000.0);
        assert!((db(m) - -3.0).abs() < 0.2);
        assert!(filter_magnitude(FilterKind::Notch, 1000.0, 0.3, 1000.0) < 1e-6);
    }

    #[test]
    fn resonance_peaks_at_the_cutoff() {
        let c = SvfCoefs::new(svf_g(1000.0), svf_k(0.9));
        let mut f = Svf::default();
        let x = sine(1000.0, 0.1, 48_000);
        let y: Vec<f32> = x
            .iter()
            .map(|v| f.tick(&c, FilterKind::LowPass, *v))
            .collect();
        let gain = db(rms(&y[24_000..]) / rms(&x[24_000..]));
        // Q = 1 / (2 - 1.96 * 0.9) = 4.3: about +12.7 dB.
        assert!((gain - 12.7).abs() < 0.5, "{gain}");
    }

    #[test]
    fn the_auto_filter_cuts_glides_and_sweeps() {
        let mut f = AutoFilter::default();
        f.set(&AutoFilterSettings {
            on: true,
            cutoff: 500.0,
            ..Default::default()
        });
        let clock = Clock::STOPPED;
        assert!(through(100.0, |l, r| f.process(l, r, &clock)) > 0.95);
        assert!(through(4000.0, |l, r| f.process(l, r, &clock)) < 0.03);
        // Half dry: a cut sound comes back at half its level.
        f.set(&AutoFilterSettings {
            on: true,
            cutoff: 500.0,
            mix: 0.5,
            ..Default::default()
        });
        let half = through(8000.0, |l, r| f.process(l, r, &clock));
        assert!((half - 0.5).abs() < 0.02, "{half}");
        // A full LFO on a 4 kHz sine opens and closes the filter: its level swings.
        f.set(&AutoFilterSettings {
            on: true,
            cutoff: 1000.0,
            lfo_amount: 1.0,
            lfo_rate: 4.0,
            ..Default::default()
        });
        let x = sine(4000.0, 0.5, 48_000);
        let (mut l, mut r) = (x.clone(), x);
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            f.process(a, b, &clock);
        }
        let windows: Vec<f32> = l.chunks(1200).map(rms).collect();
        let (lo, hi) = windows
            .iter()
            .fold((f32::MAX, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(hi > 0.3 && lo < 0.05, "swing {lo}..{hi}");
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
    }

    #[test]
    fn the_envelope_opens_the_filter_with_the_sound() {
        let mut f = AutoFilter::default();
        f.set(&AutoFilterSettings {
            on: true,
            cutoff: 300.0,
            env_amount: 1.0,
            ..Default::default()
        });
        // Loud, the follower opens it about four octaves: 3 kHz gets through.
        let loud = through(3000.0, |l, r| f.process(l, r, &Clock::STOPPED));
        let mut g = AutoFilter::default();
        g.set(&AutoFilterSettings {
            on: true,
            cutoff: 300.0,
            ..Default::default()
        });
        let shut = through(3000.0, |l, r| g.process(l, r, &Clock::STOPPED));
        assert!(loud > 4.0 * shut, "{loud} vs {shut}");
        assert_eq!(env_share(1.0), 1.0);
        assert_eq!(env_share(0.0), 0.0);
    }

    #[test]
    fn drive_bounds_the_level() {
        assert!((soft_clip(0.01) - 0.01).abs() < 1e-4);
        assert_eq!(soft_clip(10.0), 1.0);
        assert_eq!(soft_clip(-10.0), -1.0);
        let mut f = AutoFilter::default();
        f.set(&AutoFilterSettings {
            on: true,
            cutoff: 20_000.0,
            drive_db: 24.0,
            ..Default::default()
        });
        let x = sine(200.0, 0.9, 4800);
        let (mut l, mut r) = (x.clone(), x);
        f.process(&mut l, &mut r, &Clock::STOPPED);
        assert!(peak(&l) < 1.1);
    }

    #[test]
    fn the_chorus_keeps_its_level_and_moves_the_sound() {
        let mut c = Chorus::default();
        c.set(&ChorusSettings {
            on: true,
            mix: 1.0,
            ..Default::default()
        });
        // All wet: a delayed copy of a low tone, at about its level.
        let level = through(220.0, |l, r| c.process(l, r));
        assert!((level - 1.0).abs() < 0.05, "{level}");
        // Half wet, ensemble and feedback: finite, bounded.
        c.set(&ChorusSettings {
            on: true,
            ensemble: true,
            feedback: 0.9,
            depth: 1.0,
            rate: 5.0,
            mix: 0.5,
            vibrato: false,
        });
        let x = sine(3000.0, 0.5, 48_000);
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            c.process(a, b);
        }
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        assert!(peak(&l) < 3.0);
        // The two sides differ: the voices are out of phase.
        assert!(l.iter().zip(&r).any(|(a, b)| (a - b).abs() > 0.01));
        // Its delays stay inside the line.
        assert!(chorus_delay(1.0, 1.0) < (CHORUS_LEN - 2) as f32);
        assert!(chorus_delay(1.0, -1.0) >= 1.0);
    }

    #[test]
    fn vibrato_moves_the_pitch_alike_on_both_sides() {
        let mut c = Chorus::default();
        c.set(&ChorusSettings {
            on: true,
            mix: 1.0,
            vibrato: true,
            depth: 1.0,
            rate: 4.0,
            feedback: 0.9,
            ..Default::default()
        });
        let x = sine(440.0, 0.5, 48_000);
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            c.process(a, b);
        }
        // In step, and no feedback build-up: it is the input, delayed by a wavering amount.
        assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(peak(&l) < 0.55);
        assert!(l
            .iter()
            .zip(&x)
            .skip(4800)
            .any(|(a, b)| (a - b).abs() > 0.1));
        assert_eq!(
            Effect::from_floats(Device::Chorus, &[1.0, 0.0, 1.0, 0.5, 0.0, 1.0, 1.0]),
            Some(Effect::Chorus(ChorusSettings {
                on: true,
                rate: 1.0,
                mix: 1.0,
                vibrato: true,
                ..Default::default()
            }))
        );
    }

    #[test]
    fn the_flanger_combs_and_the_doubler_delays() {
        // Flanger, no sweep, 1 ms, all wet: a notch at 500 Hz (half a cycle late), a peak at 1 kHz.
        let mut p = Phaser::default();
        p.set(&PhaserSettings {
            on: true,
            mode: PhaserMode::Flanger,
            time_ms: 1.0,
            depth: 0.0,
            feedback: 0.0,
            mix: 1.0,
            ..Default::default()
        });
        let clock = Clock::STOPPED;
        let notch = through(500.0, |l, r| p.process(l, r, &clock));
        let peak_ = through(1000.0, |l, r| p.process(l, r, &clock));
        assert!(notch < 0.1 && peak_ > 0.9, "{notch} {peak_}");
        // Doubler: a delayed copy at its level, the two sides differing as it sweeps.
        let mut p = Phaser::default();
        p.set(&PhaserSettings {
            on: true,
            mode: PhaserMode::Doubler,
            time_ms: 20.0,
            mix: 1.0,
            depth: 1.0,
            rate: 2.0,
            ..Default::default()
        });
        let level = through(220.0, |l, r| p.process(l, r, &clock));
        assert!((level - 1.0).abs() < 0.1, "{level}");
        let f = flanger_delay(PhaserMode::Flanger, 40.0, 1.0, 1.0);
        assert!(f < (CHORUS_LEN - 2) as f32);
        assert_eq!(
            Effect::from_floats(
                Device::Phaser,
                &[1.0, 4.0, 800.0, 0.5, 0.0, 4.0, 0.6, 0.3, 0.5, 2.0, 15.0]
            ),
            Some(Effect::Phaser(PhaserSettings {
                on: true,
                mode: PhaserMode::Doubler,
                time_ms: 15.0,
                ..Default::default()
            }))
        );
    }

    #[test]
    fn the_phaser_cuts_notches_that_move() {
        // An allpass passes every frequency at its level.
        let a = allpass_coef(1000.0);
        let (mut z, mut out) = (0.0f32, Vec::new());
        for v in sine(3000.0, 0.5, 9600) {
            let y = a * v + z;
            z = v - a * y;
            out.push(y);
        }
        assert!((rms(&out[4800..]) / (0.5 / 2f32.sqrt()) - 1.0).abs() < 0.01);
        // Two poles, half wet, no sweep: a notch where the chain turns 180°, at the centre.
        let mut p = Phaser::default();
        p.set(&PhaserSettings {
            on: true,
            poles: 2,
            freq: 1000.0,
            depth: 0.0,
            feedback: 0.0,
            mix: 0.5,
            ..Default::default()
        });
        let clock = Clock::STOPPED;
        let notch = through(1000.0, |l, r| p.process(l, r, &clock));
        assert!(notch < 0.05, "{notch}");
        assert!(through(100.0, |l, r| p.process(l, r, &clock)) > 0.9);
        // Swept, with heavy feedback, every pole count stays finite.
        for poles in [2, 6, 12] {
            p.set(&PhaserSettings {
                on: true,
                poles,
                feedback: 0.95,
                depth: 1.0,
                rate: 3.0,
                ..Default::default()
            });
            let x = sine(500.0, 0.5, 9600);
            let (mut l, mut r) = (x.clone(), x);
            for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
                p.process(a, b, &clock);
            }
            assert!(l.iter().all(|v| v.is_finite()) && peak(&l) < 20.0);
        }
    }

    #[test]
    fn crossovers_add_up_flat() {
        // An impulse through the three bands, summed: flat in level at every frequency.
        let mut xo = Crossover::default();
        xo.set(200.0, 2500.0, true);
        let n = 8192;
        let mut sum = vec![0.0f32; n];
        let mut bands = [[[0.0f32; CHUNK]; 2]; 3];
        for c in 0..n / CHUNK {
            let mut x = [0.0f32; CHUNK];
            if c == 0 {
                x[0] = 1.0;
            }
            xo.split(&x, &x, &mut bands);
            for i in 0..CHUNK {
                sum[c * CHUNK + i] = bands[0][0][i] + bands[1][0][i] + bands[2][0][i];
            }
        }
        for f in [30.0, 100.0, 200.0, 700.0, 2500.0, 6000.0, 15_000.0] {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, v) in sum.iter().enumerate() {
                let w = std::f64::consts::TAU * f * i as f64 / FS as f64;
                re += *v as f64 * w.cos();
                im -= *v as f64 * w.sin();
            }
            let mag = (re * re + im * im).sqrt();
            assert!(
                (20.0 * mag.log10()).abs() < 0.05,
                "{f} Hz: {} dB",
                20.0 * mag.log10()
            );
        }
        // Each band is where it should be: -6 dB at its crossover (Linkwitz-Riley).
        let lp = Coefs::low_pass(200.0).magnitude(200.0);
        assert!((db(lp * lp) - -6.02).abs() < 0.05);
        assert_eq!(crossovers(5000.0, 100.0), (2000.0, 3000.0));
    }

    #[test]
    fn the_static_curve_turns_down_above_and_up_below() {
        assert_eq!(band_gain_db(-30.0, -18.0, 4.0, -40.0, 1.0), 0.0);
        assert!((band_gain_db(-6.0, -18.0, 4.0, -40.0, 1.0) - -9.0).abs() < 1e-5);
        assert!((band_gain_db(-50.0, -18.0, 4.0, -40.0, 2.0) - 5.0).abs() < 1e-5);
        // Lifts are capped, and fade out near silence.
        assert_eq!(band_gain_db(-60.0, 0.0, 1.0, -10.0, 100.0), LIFT_MAX);
        assert_eq!(band_gain_db(-90.0, 0.0, 1.0, -10.0, 100.0), 0.0);
    }

    #[test]
    fn multiband_at_unity_is_transparent_in_level_and_compresses_per_band() {
        let mut m = Multiband::default();
        let mut s = MultibandSettings {
            on: true,
            ..Default::default()
        };
        for b in &mut s.bands {
            b.ratio = 1.0;
        }
        m.set(&s);
        for f in [60.0, 1000.0, 8000.0] {
            let g = through(f, |l, r| m.process(l, r));
            assert!((db(g)).abs() < 0.1, "{f} Hz: {} dB", db(g));
        }
        // The high band hard at 10:1 from -30 dB: a loud high tone comes down, a low one doesn't.
        s.bands[2].above = -30.0;
        s.bands[2].ratio = 10.0;
        m.set(&s);
        let high = through(8000.0, |l, r| m.process(l, r));
        let low = through(60.0, |l, r| m.process(l, r));
        assert!(db(high) < -12.0, "{}", db(high));
        assert!(db(low).abs() < 0.2, "{}", db(low));
        // Lifting from below brings a quiet mid tone up.
        s.bands[1].below = -20.0;
        s.bands[1].below_ratio = 2.0;
        m.set(&s);
        let x = sine(1000.0, 0.01, 48_000); // -40 dBFS peak
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            m.process(a, b);
        }
        let lift = db(rms(&l[24_000..]) / rms(&x[24_000..]));
        assert!((8.0..12.0).contains(&lift), "{lift}");
        assert!(m.moves[1] > 8.0);
    }

    #[test]
    fn nothing_goes_denormal_in_silence() {
        let clock = Clock::STOPPED;
        let mut f = AutoFilter::default();
        f.set(&AutoFilterSettings {
            on: true,
            resonance: 0.9,
            ..Default::default()
        });
        let mut p = Phaser::default();
        p.set(&PhaserSettings {
            on: true,
            feedback: 0.9,
            ..Default::default()
        });
        let mut c = Chorus::default();
        c.set(&ChorusSettings {
            on: true,
            feedback: 0.9,
            ..Default::default()
        });
        let mut m = Multiband::default();
        m.set(&MultibandSettings {
            on: true,
            ..Default::default()
        });
        // A burst, then a long silence.
        let mut l = sine(500.0, 0.5, 128);
        let mut r = l.clone();
        for block in 0..3000 {
            if block > 0 {
                l.fill(0.0);
                r.fill(0.0);
            }
            f.process(&mut l, &mut r, &clock);
            p.process(&mut l, &mut r, &clock);
            c.process(&mut l, &mut r);
            m.process(&mut l, &mut r);
        }
        let ok = |x: f32| x == 0.0 || x.is_normal();
        let bad: Vec<f32> = l.iter().chain(&r).copied().filter(|v| !ok(*v)).collect();
        assert!(
            bad.is_empty(),
            "{:?} {:?}",
            &bad[..bad.len().min(4)],
            (f.svf, p.z, c.last)
        );
        assert!(f.svf.iter().all(|s| ok(s.ic1) && ok(s.ic2)));
        assert!(p.z.iter().flatten().all(|z| ok(*z)));
        assert!(c.last.iter().all(|z| ok(*z)));
    }

    #[test]
    fn reverb_and_delay_inserts_pass_dry_until_their_memory_arrives() {
        let clock = Clock::STOPPED;
        let mut r = ReverbFx::default();
        r.set(&ReverbFxSettings {
            on: true,
            mix: 0.5,
            ..Default::default()
        });
        let x = sine(440.0, 0.5, 256);
        let (mut l, mut rr) = (x.clone(), x.clone());
        r.process(&mut l, &mut rr);
        assert_eq!(l, x);
        assert_eq!(r.tail(), 0);
        let Memory::Reverb(mem) = Memory::reverb() else {
            unreachable!()
        };
        assert!(r.give(mem).is_none());
        assert!(r.tail() > 0);
        // An impulse: the dry half at once, the reverb later.
        let mut l = vec![0.0f32; 9600];
        l[0] = 1.0;
        let mut rr = l.clone();
        for (a, b) in l.chunks_mut(128).zip(rr.chunks_mut(128)) {
            r.process(a, b);
        }
        assert!((l[0] - 0.5).abs() < 1e-6);
        assert!(peak(&l[2000..]) > 0.0005);

        // A synced delay at 120 bpm, 1/4: the echo lands a beat (24000 frames) later.
        let mut d = DelayFx::default();
        d.set(&DelayFxSettings {
            on: true,
            beats: 1.0,
            feedback: 0.0,
            ping_pong: false,
            mix: 1.0,
            tone: 20_000.0,
            ..Default::default()
        });
        let Memory::Delay(mem) = Memory::delay() else {
            unreachable!()
        };
        d.give(mem);
        let mut l = vec![0.0f32; 30_000];
        l[0] = 1.0;
        let mut rr = l.clone();
        for (a, b) in l.chunks_mut(128).zip(rr.chunks_mut(128)) {
            d.process(a, b, &clock);
        }
        let at = l
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        assert!((at as i64 - 24_000).abs() <= 1, "{at}");
        assert!(d.tail(24_000.0) >= 24_000);
        assert_eq!(delay_frames(false, 1.0, 250.0, 24_000.0), 12_000.0);
    }

    #[test]
    fn a_returns_reverb_and_delay_sound_as_the_fixed_returns_did() {
        // Older songs' return A ran fx.rs's reverb and B its delay, all wet, at their defaults:
        // the devices a return starts with give the very same samples.
        let clock = Clock::STOPPED;
        let mut e = Effects::send();
        let (mut reverb, mut delay) = (fx::Reverb::new(), fx::Delay::new());
        reverb.set(&fx::ReverbSettings::default());
        delay.set(&fx::DelaySettings::default());
        let x = sine(330.0, 0.5, 4096);
        let (mut l, mut r) = (x.clone(), x.clone());
        let (mut l2, mut r2) = (x.clone(), x.clone());
        for i in (0..x.len()).step_by(128) {
            let j = i + 128;
            e.run(Device::Reverb, &mut l[i..j], &mut r[i..j], &clock);
            e.run(Device::Delay, &mut l[i..j], &mut r[i..j], &clock);
            reverb.process(&mut l2[i..j], &mut r2[i..j]);
            delay.process(&mut l2[i..j], &mut r2[i..j], clock.frames_per_beat);
        }
        assert_eq!((l, r), (l2, r2));
    }

    #[test]
    fn floats_make_each_device() {
        let v: Vec<f32> = (0..EFFECT_FLOATS).map(|i| i as f32).collect();
        for d in [
            Device::AutoFilter,
            Device::Chorus,
            Device::Phaser,
            Device::Reverb,
            Device::Delay,
            Device::Multiband,
        ] {
            let e = Effect::from_floats(d, &v).unwrap();
            assert_eq!(e.device(), d);
            assert!(!e.on()); // v[0] is 0
        }
        assert!(Effect::from_floats(Device::Eq, &v).is_none());
        assert!(Effect::from_floats(Device::Multiband, &v[..10]).is_none());
        let Some(Effect::Multiband(m)) = Effect::from_floats(Device::Multiband, &v) else {
            panic!()
        };
        assert_eq!(m.bands[2].gain_db, 25.0);
        assert_eq!(m.output_db, 4.0);
    }
}
