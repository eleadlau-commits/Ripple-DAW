//! Drum Synth's M25 models: the rest of Live 13's nine sound types (rimshot and FX join kick,
//! snare, hi-hat, clap, tom, percussion and cymbal) and the kinds of model its public release
//! notes and preset names point at (a vintage kick, an acoustic and a modal snare, a digital
//! hat and cymbal, a crackle, a scraped guiro, bouncing marbles, a bongo, a timpani, a simple
//! drum, an FM tone, liquid drips, a metallic bar, a laser zap and a noise sweep). Nothing is
//! taken from Ableton beyond those public names; the arithmetic is Ripple's own, from published
//! physics:
//!
//! * struck bodies are sums of exponentially decaying sinusoids, one a mode (J. O. Smith,
//!   *Physical Audio Signal Processing*, W3K 2010, "Modal Representation"), each run as a
//!   rotating phasor so a mode's pitch can glide without a click;
//! * the membrane's mode ratios are the ideal circular membrane's Bessel zeros (P. M. Morse,
//!   *Vibration and Sound*, 1948); the kettle drum's are the air-loaded ratios N. H. Fletcher
//!   and T. D. Rossing give (*The Physics of Musical Instruments*, 2nd ed. 1998, §18.2: about
//!   1 : 1.50 : 1.98 : 2.44 : 2.89); the free bar's are Euler-Bernoulli's ((2n+1)/3)² series
//!   (same book, §2.15);
//! * the snare's wires are driven by the head's motion (Rossing, "Acoustics of percussion
//!   instruments", 1992: the wires slap the lower head as it moves), so their noise follows
//!   the shell's level;
//! * the drip is K. van den Doel's bubble ("Physically-based models for liquid sounds", ACM
//!   TAP 2(4), 2005): a damped sine whose pitch rises as the bubble nears the surface;
//! * the bouncing marbles' taps fall geometrically in time and level with the coefficient of
//!   restitution (any mechanics text: each bounce's flight is e times the last);
//! * the digital hat is the 808's six-square metallic noise through a sample-and-hold and a
//!   quantizer (the early sampled drum machines' low rates and word lengths).
//!
//! Every engine is a fixed-size `Copy` struct; nothing allocates.

use super::{
    decay_per_frame_at, flush, sine, soft_clip, tan_fast, uniform, DrumKind, DrumParams,
    OnePole, Svf,
};
#[cfg(test)]
use super::FS;
use crate::fx2::Noise;
use std::f32::consts::TAU;

/// Whether one of this file's engines plays `kind`'s `model`.
pub fn handles(kind: DrumKind, model: u8) -> bool {
    matches!(
        (kind, model),
        (DrumKind::Kick, 3)
            | (DrumKind::Snare, 3..=4)
            | (DrumKind::Rim, 1)
            | (DrumKind::HiHat, 3..=4)
            | (DrumKind::Clap, 2..=3)
            | (DrumKind::Cymbal, 3)
            | (DrumKind::Perc, 7..=9)
            | (DrumKind::Fx, _)
    )
}

/// One hit of one of this file's engines.
#[derive(Debug, Clone, Copy)]
pub enum More {
    VintageKick(VintageKick),
    AcousticSnare(AcousticSnare),
    Struck(Struck),
    Digital(Digital),
    Spark(Spark),
    Scrape(Scrape),
    Bounce(Bounce),
    SimpleDrum(SimpleDrum),
    FmTone(FmTone),
    Liquid(Liquid),
    Laser(Laser),
    NoiseSweep(NoiseSweep),
}

impl More {
    /// A new hit of `kind`'s `model` (one [`handles`] takes), `accent` 0..1.
    pub fn start(kind: DrumKind, model: u8, accent: f32, noise: &mut Noise, fs: f32) -> More {
        let level = 0.4 + 0.6 * accent;
        match (kind, model) {
            (DrumKind::Kick, _) => More::VintageKick(VintageKick::new(level)),
            (DrumKind::Snare, 3) => More::AcousticSnare(AcousticSnare::new(level, fs)),
            (DrumKind::Snare, _) => More::Struck(Struck::new(Body::Snare, level)),
            (DrumKind::Rim, _) => More::Struck(Struck::new(Body::Rim, level)),
            (DrumKind::HiHat, 3) => More::Digital(Digital::new(level, false)),
            (DrumKind::Cymbal, _) => More::Digital(Digital::new(level, true)),
            (DrumKind::HiHat, _) => More::Spark(Spark::new(level)),
            (DrumKind::Clap, 2) => More::Scrape(Scrape::new(level)),
            (DrumKind::Clap, _) => More::Bounce(Bounce::new(level)),
            (DrumKind::Perc, 7) => More::Struck(Struck::new(Body::Bongo, level)),
            (DrumKind::Perc, 8) => More::Struck(Struck::new(Body::Timpani, level)),
            (DrumKind::Perc, _) => More::SimpleDrum(SimpleDrum::new(level)),
            (DrumKind::Fx, 1) => More::Liquid(Liquid::new(level, noise, fs)),
            (DrumKind::Fx, 2) => More::Struck(Struck::new(Body::Metal, level)),
            (DrumKind::Fx, 3) => More::Laser(Laser::new(level)),
            (DrumKind::Fx, 4) => More::NoiseSweep(NoiseSweep::new(level)),
            _ => More::FmTone(FmTone::new(level)),
        }
    }

    pub fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        match self {
            More::VintageKick(k) => k.render(p, out, fs),
            More::AcousticSnare(k) => k.render(p, noise, out, fs),
            More::Struck(k) => k.render(p, noise, out, fs),
            More::Digital(k) => k.render(p, noise, out, fs),
            More::Spark(k) => k.render(p, noise, out, fs),
            More::Scrape(k) => k.render(p, noise, out, fs),
            More::Bounce(k) => k.render(p, noise, out, fs),
            More::SimpleDrum(k) => k.render(p, noise, out, fs),
            More::FmTone(k) => k.render(p, out, fs),
            More::Liquid(k) => k.render(p, out, fs),
            More::Laser(k) => k.render(p, out, fs),
            More::NoiseSweep(k) => k.render(p, noise, out, fs),
        }
    }
}

// ---- A mode: a decaying sinusoid as a rotating phasor ----

/// One mode of a struck body: a phasor turned by `f` cycles a frame and shrunk to fall 60 dB
/// in its T60 each turn; its imaginary part is the sound. A strike adds to it; retuning keeps
/// its phase and level, so a glide is smooth.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ring {
    re: f32,
    im: f32,
    cr: f32,
    ci: f32,
}

impl Ring {
    /// Its pitch (cycles a frame) and T60 (seconds). Above 0.45 it is silenced (no aliasing).
    #[cfg(test)]
    #[inline]
    pub fn set(&mut self, f: f32, t60: f32) {
        self.set_at(f, t60, FS)
    }

    /// [`Ring::set`] at the sample rate `fs`.
    #[inline]
    pub fn set_at(&mut self, f: f32, t60: f32, fs: f32) {
        if !(f > 0.0 && f < 0.45) {
            self.cr = 0.0;
            self.ci = 0.0;
            return;
        }
        let r = decay_per_frame_at(t60, fs);
        let w = TAU * f;
        self.cr = r * w.cos();
        self.ci = r * w.sin();
    }

    /// Strikes it: its level jumps by `amp` (the sound starts at zero phase, so no click).
    #[inline]
    pub fn strike(&mut self, amp: f32) {
        self.re += amp;
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        let re = self.re * self.cr - self.im * self.ci;
        let im = self.re * self.ci + self.im * self.cr;
        self.re = re;
        self.im = im;
        im
    }

    fn tidy(&mut self) {
        flush(&mut [&mut self.re, &mut self.im]);
    }
}

/// Modes of an ideal circular membrane over its fundamental (Bessel zeros j01, j11, j21, j02,
/// j31, j12, j41, j22 over j01).
pub const MEMBRANE8: [f32; 8] = [1.0, 1.594, 2.136, 2.296, 2.653, 2.918, 3.156, 3.501];
/// A kettle drum's air-loaded modes (Fletcher and Rossing §18.2), the (1,1) mode as 1; the
/// last is the low (0,1) "thump" that dies at once.
pub const TIMPANI8: [f32; 8] = [1.0, 1.5, 1.98, 2.44, 2.89, 3.33, 3.75, 0.86];
/// A free bar's modes over its first: ((2n+1)/3)² for n = 1.. (Euler-Bernoulli), over 9/4.
pub fn bar_ratio(k: usize) -> f32 {
    let b = |n: usize| ((2 * n + 1) as f32 / 2.0).powi(2);
    b(k + 1) / b(1)
}

/// A level that falls with the mode number `k` the softer the strike (`hard` 0..1): a hard
/// stick excites the upper modes, a soft mallet mostly the first.
#[inline]
pub fn strike_level(k: usize, hard: f32) -> f32 {
    ((k + 1) as f32).powf(-2.5 * (1.0 - hard.clamp(0.0, 1.0)))
}

// ---- Kick: vintage ----

/// The vintage kick (the early preset drum machines'): a bridged-T resonator rung by a short
/// pulse (as a decaying sine at the pitch, bent down a little at the start by `b`), the pulse
/// itself under it for thump (`a` its length, 0.3 to 3 ms), low passed where the tone sets it.
#[derive(Debug, Clone, Copy, Default)]
pub struct VintageKick {
    body: Ring,
    level: f32,
    t: u32,
    sweep: f32,
    lp: OnePole,
}

impl VintageKick {
    fn new(level: f32) -> Self {
        VintageKick {
            level,
            sweep: 1.0,
            ..Default::default()
        }
    }

    fn render(&mut self, p: &DrumParams, out: &mut [f32], fs: f32) {
        let f = p.f0 * (0.5 * p.b * self.sweep).exp2();
        self.body.set_at(f, 0.08 + 1.2 * p.decay * p.decay, fs);
        self.lp
            .set_g(tan_fast((200.0 * 25f32.powf(p.tone) / fs).min(0.45)));
        let width = ((0.0003 + 0.0027 * p.a) * fs).max(2.0);
        if self.t == 0 {
            self.body.strike(self.level);
        }
        for o in out.iter_mut() {
            let t = self.t as f32;
            self.t = self.t.saturating_add(1);
            let pulse = if t < width {
                (std::f32::consts::PI * t / width).sin() * self.level
            } else {
                0.0
            };
            let y = self.body.tick() + 0.35 * pulse;
            *o = soft_clip(1.4 * self.lp.lp(y));
        }
        self.sweep *= decay_per_frame_at(0.02, fs).powi(out.len() as i32);
        self.body.tidy();
        flush(&mut [&mut self.sweep]);
    }
}

// ---- Snare: acoustic ----

/// The acoustic snare: a shell (eight membrane modes struck at once; `c` the upper modes'
/// ring) and its wires, noise high passed where the tone sets it whose level follows the
/// shell's motion. `a`: how loud the wires are, `b`: their tension (tighter is shorter and
/// brighter).
#[derive(Debug, Clone, Copy, Default)]
pub struct AcousticSnare {
    shell: [Ring; 8],
    level: f32,
    struck: bool,
    wires: f32,
    follow: f32,
    hp: Svf,
    click: u32,
}

impl AcousticSnare {
    fn new(level: f32, fs: f32) -> Self {
        AcousticSnare {
            level,
            click: (0.0008 * fs) as u32,
            ..Default::default()
        }
    }

    fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let t60 = 0.06 + 0.35 * p.decay * p.decay;
        for (k, m) in self.shell.iter_mut().enumerate() {
            m.set_at(p.f0 * MEMBRANE8[k], t60 / (1.0 + k as f32 * (1.0 - p.c)), fs);
        }
        if !self.struck {
            self.struck = true;
            for (k, m) in self.shell.iter_mut().enumerate() {
                m.strike(self.level * strike_level(k, 0.4 + 0.6 * p.c) * 0.5);
            }
            self.wires = self.level;
        }
        let bright = 1500.0 * 4f32.powf(p.tone) * (0.8 + 0.6 * p.b);
        self.hp.set_g_q(tan_fast((bright / fs).min(0.45)), 0.7);
        let wire_d = decay_per_frame_at((0.08 + 0.5 * p.decay) * (1.3 - p.b), fs);
        let follow_d = decay_per_frame_at(0.01, fs);
        for o in out.iter_mut() {
            let mut shell = 0.0;
            for m in self.shell.iter_mut() {
                shell += m.tick();
            }
            self.follow = (self.follow * follow_d).max(shell.abs());
            let drive = self.wires.max(2.0 * self.follow);
            let mut n = noise.sample();
            if self.click > 0 {
                self.click -= 1;
                n *= 2.0;
            }
            let wires = self.hp.hp(n) * drive * p.a;
            self.wires *= wire_d;
            *o = 0.8 * shell + wires;
        }
        for m in self.shell.iter_mut() {
            m.tidy();
        }
        self.hp.tidy();
        flush(&mut [&mut self.wires, &mut self.follow]);
    }
}

// ---- Struck bodies: modal snare, rim, bongo, timpani, metal bar ----

/// Which body a [`Struck`] hit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Body {
    /// A modal snare: membrane modes (the tone: the stick's hardness), damped from the top
    /// by `b`, with band-passed noise (`a`, snappy).
    Snare,
    /// A stick on the rim: a few stiff wood-like modes and the shell's low ring (`a`), and a
    /// click (`b`).
    Rim,
    /// A bongo: membrane modes bent down from above (`a`) with a slap of noise (`b`).
    Bongo,
    /// A kettle drum: its air-loaded modes and a thump (the tone), a pedal glide over the ring
    /// (`a`: down below the middle, up above it) and the mallet's hardness (`b`).
    Timpani,
    /// A metal bar: modes from harmonic to the free bar's as `a` grows, a growl (`b`: a slow
    /// beat in its level), the tone the strike's hardness.
    Metal,
}

#[derive(Debug, Clone, Copy)]
pub struct Struck {
    body: Body,
    modes: [Ring; 8],
    level: f32,
    struck: bool,
    t: u32,
    burst: f32,
    glide: f32,
    phase: f32,
    band: Svf,
}

impl Struck {
    fn new(body: Body, level: f32) -> Self {
        Struck {
            body,
            modes: [Ring::default(); 8],
            level,
            struck: false,
            t: 0,
            burst: level,
            glide: 1.0,
            phase: 0.0,
            band: Svf::default(),
        }
    }

    /// Mode `k`'s ratio, T60 (seconds) and strike level for these settings.
    fn mode(&self, p: &DrumParams, k: usize) -> (f32, f32, f32) {
        let kf = k as f32;
        match self.body {
            Body::Snare => {
                let t60 = (0.05 + 0.45 * p.decay * p.decay) / (1.0 + 2.0 * p.b * kf);
                (MEMBRANE8[k], t60, strike_level(k, p.tone))
            }
            Body::Rim => {
                const RIM: [f32; 6] = [0.25, 1.0, 2.57, 4.1, 5.4, 6.9];
                let t60 = 0.015 + 0.25 * p.decay * p.decay;
                match k {
                    0 => (RIM[0], 3.0 * t60, 0.6 * p.a),
                    1..=5 => (RIM[k], t60 / (1.0 + 0.3 * kf), strike_level(k - 1, p.tone)),
                    _ => (0.0, t60, 0.0),
                }
            }
            Body::Bongo => {
                let t60 = (0.04 + 0.5 * p.decay * p.decay) / (1.0 + 0.5 * kf);
                (MEMBRANE8[k], t60, strike_level(k, 0.3 + 0.7 * p.tone))
            }
            Body::Timpani => {
                if k == 7 {
                    (TIMPANI8[7], 0.08, 0.8 * p.tone)
                } else {
                    let t60 = (0.3 + 3.5 * p.decay * p.decay) / (1.0 + 0.2 * kf);
                    (TIMPANI8[k], t60, strike_level(k, p.b))
                }
            }
            Body::Metal => {
                let r = ((k + 1) as f32).powf(1.0 - p.a) * bar_ratio(k).powf(p.a);
                let t60 = (0.1 + 3.0 * p.decay * p.decay) / (1.0 + 0.3 * kf);
                (r, t60, strike_level(k, p.tone))
            }
        }
    }

    fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        // The pitch now: a bongo's bend falls away, a timpani's pedal moves over its ring.
        let f0 = match self.body {
            Body::Bongo => p.f0 * (0.5 * p.a * self.glide).exp2(),
            Body::Timpani => {
                let ring = (0.3 + 3.5 * p.decay * p.decay) * fs;
                let k = (self.t as f32 / ring).min(1.0);
                p.f0 * ((p.a - 0.5) * 4.0 * k / 12.0).exp2()
            }
            _ => p.f0,
        };
        let mut levels = [0.0f32; 8];
        let mut sum = 0.0;
        for (k, l) in levels.iter_mut().enumerate() {
            let (r, t60, level) = self.mode(p, k);
            self.modes[k].set_at(f0 * r, t60, fs);
            *l = level;
            sum += level;
        }
        if !self.struck {
            self.struck = true;
            let norm = self.level / sum.max(0.5);
            for (m, l) in self.modes.iter_mut().zip(levels) {
                m.strike(l * norm);
            }
        }
        // The noise: the snare's snap, the rim's click, the bongo's slap.
        let (noise_level, burst_t, centre) = match self.body {
            Body::Snare => (0.6 * p.a, 0.04 + 0.3 * p.decay, 3000.0),
            Body::Rim => (0.8 * p.b, 0.004, 5000.0),
            Body::Bongo => (0.7 * p.b, 0.012, 2500.0),
            _ => (0.0, 0.01, 1000.0),
        };
        self.band.set_g_q(tan_fast((centre / fs).min(0.45)), 0.9);
        let burst_d = decay_per_frame_at(burst_t, fs);
        let growl = if self.body == Body::Metal { p.b } else { 0.0 };
        let growl_inc = (p.f0 * 0.11).min(0.45);
        for o in out.iter_mut() {
            let mut y = 0.0;
            for m in self.modes.iter_mut() {
                y += m.tick();
            }
            if noise_level > 0.0 {
                y += self.band.bp(noise.sample()) * self.burst * noise_level;
                self.burst *= burst_d;
            }
            if growl > 0.0 {
                self.phase = (self.phase + growl_inc).fract();
                y *= 1.0 - 0.9 * growl * (0.5 + 0.5 * sine(self.phase));
            }
            *o = y;
        }
        self.t = self.t.saturating_add(out.len() as u32);
        self.glide *= decay_per_frame_at(0.03, fs).powi(out.len() as i32);
        for m in self.modes.iter_mut() {
            m.tidy();
        }
        self.band.tidy();
        flush(&mut [&mut self.burst, &mut self.glide]);
    }
}

// ---- Hi-hat and cymbal: digital ----

/// The digital hat (and cymbal, `long`): the 808's six squares through a sample-and-hold at a
/// low rate (`b`: 40 kHz down to 6 kHz) and a quantizer (`a`: 12 bits down to 3), high passed
/// where the tone sets it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Digital {
    phase: [u32; 6],
    env: f32,
    long: bool,
    clock: f32,
    held: f32,
    hp: Svf,
}

impl Digital {
    fn new(level: f32, long: bool) -> Self {
        Digital {
            env: level,
            long,
            ..Default::default()
        }
    }

    fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        const RATIOS: [f32; 6] = [1.0, 1.304, 1.466, 1.787, 1.932, 2.536];
        let mut inc = [0u32; 6];
        for (k, i) in inc.iter_mut().enumerate() {
            *i = ((2.0 * p.f0 * RATIOS[k]).min(0.499) * 4_294_967_296.0) as u32;
        }
        let d = if self.long {
            decay_per_frame_at(0.2 + 3.8 * p.decay * p.decay, fs)
        } else {
            decay_per_frame_at(0.02 + 0.9 * p.decay * p.decay, fs)
        };
        let rate = 40_000.0 * (6.0f32 / 40.0).powf(p.b) / fs;
        let steps = (12.0 - 9.0 * p.a).exp2() * 0.5;
        self.hp.set_g_q(
            tan_fast((2500.0 * 4f32.powf(p.tone) / fs).min(0.45)),
            0.7,
        );
        for o in out.iter_mut() {
            let mut n = 0u32;
            for (ph, i) in self.phase.iter_mut().zip(inc.iter()) {
                *ph = ph.wrapping_add(*i);
                n += *ph >> 31;
            }
            let x = 0.33 * n as f32 - 1.0 + 0.3 * noise.sample();
            self.clock += rate;
            if self.clock >= 1.0 {
                self.clock -= 1.0;
                self.held = (x * self.env * steps).round() / steps;
            }
            *o = self.hp.hp(self.held);
            self.env *= d;
        }
        self.hp.tidy();
        flush(&mut [&mut self.env, &mut self.held]);
    }
}

// ---- Hi-hat: spark ----

/// The spark: a crackle of random clicks (`a`: 300 to 9,000 a second) of random sizes, rung
/// by a band pass the tone sets (2 to 8 kHz); `b`: grit (the raw clicks mixed in).
#[derive(Debug, Clone, Copy, Default)]
pub struct Spark {
    env: f32,
    band: Svf,
}

impl Spark {
    fn new(level: f32) -> Self {
        Spark {
            env: level,
            ..Default::default()
        }
    }

    fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let chance = 300.0 * 30f32.powf(p.a) / fs;
        let d = decay_per_frame_at(0.02 + 0.8 * p.decay * p.decay, fs);
        self.band.set_g_q(
            tan_fast((2000.0 * 4f32.powf(p.tone) / fs).min(0.45)),
            3.0,
        );
        for o in out.iter_mut() {
            let click = if uniform(noise) < chance {
                let s = noise.sample();
                s * s.abs() * 6.0
            } else {
                0.0
            };
            let rung = self.band.bp(click);
            *o = (rung + p.b * (click - rung)) * self.env;
            self.env *= d;
        }
        self.band.tidy();
        flush(&mut [&mut self.env]);
    }
}

// ---- Clap folder: scrape (guiro) and bounce (marbles) ----

/// The scrape (a guiro): a stick drawn over ridges, a train of short noise clicks (`a`: 20 to
/// 120 a second; `b`: slowing below the middle, speeding up above) over a gesture as long as
/// the decay sets, rung where the tone sets it; `c`: grit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Scrape {
    level: f32,
    t: u32,
    to_tick: f32,
    tick: f32,
    band: Svf,
}

impl Scrape {
    fn new(level: f32) -> Self {
        Scrape {
            level,
            ..Default::default()
        }
    }

    fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let gesture = (0.05 + 0.75 * p.decay) * fs;
        let rate = (20.0 + 100.0 * p.a) / fs;
        let tick_d = decay_per_frame_at(0.004, fs);
        self.band.set_g_q(
            tan_fast((800.0 * 8f32.powf(p.tone) / fs).min(0.45)),
            3.0 + 3.0 * (1.0 - p.c),
        );
        for o in out.iter_mut() {
            let k = self.t as f32 / gesture;
            self.t = self.t.saturating_add(1);
            let shape = if k < 1.0 {
                (std::f32::consts::PI * k).sin().sqrt()
            } else {
                0.0
            };
            // The rate drifts over the gesture: 0.5 keeps it steady.
            self.to_tick -= rate * (1.0 + 2.0 * (p.b - 0.5) * k).max(0.1);
            if self.to_tick <= 0.0 && k < 1.0 {
                self.to_tick += 1.0;
                self.tick = 1.0;
            }
            let n = noise.sample() * self.tick;
            self.tick *= tick_d;
            let rung = self.band.bp(n);
            *o = (rung + p.c * (n - rung)) * shape * self.level;
        }
        self.band.tidy();
        flush(&mut [&mut self.tick]);
    }
}

/// Bouncing marbles: taps whose gaps and levels fall by the restitution (`a`: 0.55 to 0.95)
/// from a first gap the decay sets, each ringing two hard modes at the pitch (scattered a
/// little each tap by `b`); the tone sets the upper mode's level.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bounce {
    modes: [Ring; 2],
    level: f32,
    gap: f32,
    to_tap: f32,
    taps: u32,
    scatter: [f32; 2],
}

impl Bounce {
    fn new(level: f32) -> Self {
        Bounce {
            level,
            ..Default::default()
        }
    }

    fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let e = 0.55 + 0.4 * p.a;
        for (k, m) in self.modes.iter_mut().enumerate() {
            let r = if k == 0 { 1.0 } else { 2.76 };
            m.set_at(p.f0 * r * (1.0 + self.scatter[k]), 0.05 + 0.1 * p.tone, fs);
        }
        for o in out.iter_mut() {
            if self.to_tap <= 0.0 && self.taps < 40 && self.level > 1e-3 {
                if self.taps == 0 {
                    self.gap = (0.05 + 0.35 * p.decay) * fs;
                } else {
                    self.gap *= e;
                    self.level *= e.sqrt();
                }
                self.taps += 1;
                self.to_tap = if self.gap < 0.002 * fs {
                    f32::MAX
                } else {
                    self.gap
                };
                for (k, s) in self.scatter.iter_mut().enumerate() {
                    *s = 0.15 * p.b * noise.sample() * if k == 0 { 1.0 } else { 0.5 };
                }
                self.modes[0].strike(self.level);
                self.modes[1].strike(self.level * (0.2 + 0.8 * p.tone));
            }
            self.to_tap -= 1.0;
            *o = self.modes[0].tick() + self.modes[1].tick();
        }
        for m in self.modes.iter_mut() {
            m.tidy();
        }
    }
}

// ---- Percussion: simple drum ----

/// The simple drum: a sine dropping from above (`a`: up to two octaves) with a burst of noise
/// at twice its pitch (`b`), driven by the tone.
#[derive(Debug, Clone, Copy, Default)]
pub struct SimpleDrum {
    phase: f32,
    amp: f32,
    pitch: f32,
    burst: f32,
    band: Svf,
}

impl SimpleDrum {
    fn new(level: f32) -> Self {
        SimpleDrum {
            amp: level,
            pitch: 1.0,
            burst: level,
            ..Default::default()
        }
    }

    fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let amp_d = decay_per_frame_at(0.05 + 1.0 * p.decay * p.decay, fs);
        let pitch_d = decay_per_frame_at(0.03, fs);
        let burst_d = decay_per_frame_at(0.02, fs);
        self.band
            .set_g_q(tan_fast((2.0 * p.f0).min(0.45)), 1.2);
        let drive = 1.0 + 4.0 * p.tone;
        for o in out.iter_mut() {
            let f = (p.f0 * (2.0 * p.a * self.pitch).exp2()).min(0.45);
            self.phase = (self.phase + f).fract();
            let s = sine(self.phase) * self.amp;
            let n = self.band.bp(noise.sample()) * self.burst * p.b;
            *o = soft_clip(drive * (s + n)) / drive.sqrt();
            self.amp *= amp_d;
            self.pitch *= pitch_d;
            self.burst *= burst_d;
        }
        self.band.tidy();
        flush(&mut [&mut self.amp, &mut self.pitch, &mut self.burst]);
    }
}

// ---- FX ----

/// The FM tone: a sine phase-modulated by a second at a ratio (`a`: 0.5 to 8) and depth (`b`,
/// falling faster than the level; the tone scales it), with a vibrato (`c`) that comes in.
#[derive(Debug, Clone, Copy, Default)]
pub struct FmTone {
    phase: f32,
    mod_phase: f32,
    vib_phase: f32,
    amp: f32,
    index: f32,
    t: u32,
}

impl FmTone {
    fn new(level: f32) -> Self {
        FmTone {
            amp: level,
            index: 1.0,
            ..Default::default()
        }
    }

    fn render(&mut self, p: &DrumParams, out: &mut [f32], fs: f32) {
        let amp_d = decay_per_frame_at(0.05 + 2.5 * p.decay * p.decay, fs);
        let index_d = decay_per_frame_at(0.03 + 1.2 * p.decay * p.decay, fs);
        let ratio = 0.5 * 16f32.powf(p.a);
        let depth = 6.0 * p.b * (0.3 + 0.7 * p.tone);
        let vib_inc = 5.5 / fs;
        let onset = 0.15 * fs;
        for o in out.iter_mut() {
            let vib = p.c * (self.t as f32 / onset).min(1.0) * sine(self.vib_phase);
            self.t = self.t.saturating_add(1);
            let f = (p.f0 * (vib / 12.0).exp2()).min(0.45);
            let m = sine(self.mod_phase) * depth * self.index;
            *o = sine(self.phase + m / TAU) * self.amp;
            self.phase = (self.phase + f).fract();
            self.mod_phase = (self.mod_phase + (f * ratio).min(0.45)).fract();
            self.vib_phase = (self.vib_phase + vib_inc).fract();
            self.amp *= amp_d;
            self.index *= index_d;
        }
        flush(&mut [&mut self.amp, &mut self.index]);
    }
}

/// Liquid: van den Doel's bubbles, damped sines whose pitch rises as they go (`a`: how far),
/// the first at the pitch and up to four more (`b`) at random times and sizes, spread in
/// pitch by the tone.
#[derive(Debug, Clone, Copy, Default)]
pub struct Liquid {
    bubbles: [Bubble; 5],
    level: f32,
    started: bool,
    t: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Bubble {
    on: bool,
    at: u32,
    size: f32,
    phase: f32,
    amp: f32,
    age: f32,
}

impl Liquid {
    fn new(level: f32, noise: &mut Noise, fs: f32) -> Self {
        let mut l = Liquid {
            level,
            ..Default::default()
        };
        for (k, b) in l.bubbles.iter_mut().enumerate() {
            b.at = if k == 0 {
                0
            } else {
                (uniform(noise) * 0.25 * fs) as u32
            };
            // A bubble's pitch over the first's: a log-uniform spread, set with the tone.
            b.size = if k == 0 { 0.0 } else { noise.sample() };
        }
        l
    }

    fn render(&mut self, p: &DrumParams, out: &mut [f32], fs: f32) {
        let extra = (p.b * 4.0).round() as usize;
        if !self.started {
            self.started = true;
            for (k, b) in self.bubbles.iter_mut().enumerate() {
                b.on = k <= extra;
                b.amp = self.level * if k == 0 { 1.0 } else { 0.6 };
            }
        }
        let life = 0.01 + 0.3 * p.decay;
        let d = decay_per_frame_at(life, fs);
        let rise = (0.1 + 3.0 * p.a) / (life * fs);
        for o in out.iter_mut() {
            let mut y = 0.0;
            for b in self.bubbles.iter_mut().filter(|b| b.on) {
                if self.t < b.at {
                    continue;
                }
                let f0 = p.f0 * (b.size * 1.5 * p.tone).exp2();
                let f = (f0 * (1.0 + rise * b.age)).min(0.45);
                b.phase = (b.phase + f).fract();
                y += sine(b.phase) * b.amp;
                b.amp *= d;
                b.age += 1.0;
            }
            self.t = self.t.saturating_add(1);
            *o = y;
        }
        for b in self.bubbles.iter_mut() {
            flush(&mut [&mut b.amp]);
        }
    }
}

/// The laser: a sine swept down from up to six octaves above (`a`) at a speed (`b`), ring
/// modulated (`c`) by a second a fifth above it; the tone drives it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Laser {
    phase: [f32; 2],
    amp: f32,
    sweep: f32,
}

impl Laser {
    fn new(level: f32) -> Self {
        Laser {
            amp: level,
            sweep: 1.0,
            ..Default::default()
        }
    }

    fn render(&mut self, p: &DrumParams, out: &mut [f32], fs: f32) {
        let amp_d = decay_per_frame_at(0.05 + 1.0 * p.decay * p.decay, fs);
        let sweep_d = decay_per_frame_at(0.005 + 0.2 * p.b, fs);
        let reach = 6.0 * p.a;
        let drive = 1.0 + 3.0 * p.tone;
        for o in out.iter_mut() {
            let f = (p.f0 * (reach * self.sweep).exp2()).min(0.45);
            self.phase[0] = (self.phase[0] + f).fract();
            self.phase[1] = (self.phase[1] + (1.5 * f).min(0.45)).fract();
            let s = sine(self.phase[0]);
            let x = s + p.c * (s * sine(self.phase[1]) - s);
            *o = soft_clip(drive * x) / drive.sqrt() * self.amp;
            self.amp *= amp_d;
            self.sweep *= sweep_d;
        }
        flush(&mut [&mut self.amp, &mut self.sweep]);
    }
}

/// The noise sweep: noise through a band pass (`b`: its resonance) that moves over the hit
/// (`a`: down four octaves at 0, still at the middle, up four at 1); the tone mixes in the
/// noise above the band.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoiseSweep {
    amp: f32,
    t: u32,
    band: Svf,
}

impl NoiseSweep {
    fn new(level: f32) -> Self {
        NoiseSweep {
            amp: level,
            ..Default::default()
        }
    }

    fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let life = 0.1 + 2.9 * p.decay * p.decay;
        let k = (self.t as f32 / (life * fs)).min(1.0);
        let f = (p.f0 * ((p.a - 0.5) * 8.0 * k).exp2()).clamp(20.0 / fs, 0.45);
        let q = 1.0 + 15.0 * p.b;
        self.band.set_g_q(tan_fast(f), q);
        let attack = 0.005 * fs;
        let d = decay_per_frame_at(life, fs);
        for o in out.iter_mut() {
            let rise = (self.t as f32 / attack).min(1.0);
            self.t = self.t.saturating_add(1);
            let (_, bp, hp) = self.band.process(noise.sample());
            let x = bp / q.sqrt() + 0.5 * p.tone * hp;
            *o = x * self.amp * rise;
            self.amp *= d;
        }
        self.band.tidy();
        flush(&mut [&mut self.amp]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_decays_at_its_t60_and_sounds_at_its_pitch() {
        let mut r = Ring::default();
        r.set(100.0 / FS, 0.5);
        r.strike(1.0);
        let x: Vec<f32> = (0..48_000).map(|_| r.tick()).collect();
        let peak = |a: &[f32]| a.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        // 60 dB down after its T60 (half a second).
        let ratio = peak(&x[24_000..24_960]) / peak(&x[..960]);
        assert!((ratio.log10() * 20.0 + 60.0).abs() < 2.0, "{ratio}");
        let crossings = x[..24_000]
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        assert!((crossings as i32 - 50).abs() <= 1, "{crossings}");
        // Starts at zero phase: no click.
        assert!(x[0].abs() < 0.02);
        // Above 0.45 cycles a frame it is silent.
        let mut hi = Ring::default();
        hi.set(0.47, 1.0);
        hi.strike(1.0);
        assert_eq!(hi.tick(), 0.0);
    }

    #[test]
    fn the_free_bar_and_strike_levels() {
        assert!((bar_ratio(0) - 1.0).abs() < 1e-6);
        assert!((bar_ratio(1) - 2.778).abs() < 0.01);
        assert_eq!(strike_level(0, 0.0), 1.0);
        assert!(strike_level(4, 0.0) < 0.02);
        assert_eq!(strike_level(4, 1.0), 1.0);
    }

    #[test]
    fn handles_exactly_the_new_models() {
        let mine: Vec<_> = DrumKind::engines().filter(|&(k, m)| handles(k, m)).collect();
        assert_eq!(mine.len(), 17);
        assert!(!handles(DrumKind::Rim, 0));
        assert!(!handles(DrumKind::Kick, 2));
    }
}
