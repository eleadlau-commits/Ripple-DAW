//! Color Limiter: a loud, coloured limiter. Gain drives the sound into a saturating stage
//! (Saturation: how much of a soft clipper is mixed in; Color: tilts what gets driven, dark
//! below 0 and bright above, the tilt taken back after so only the distortion is coloured),
//! then a look-ahead peak limiter holds every sample under the Ceiling. Release sets how fast
//! it lets go.
//!
//! The limiter: each sample's needed gain (ceiling over its peak), the least of them over the
//! look-ahead window (a running minimum with a monotonic queue), let go of at the release rate,
//! and then averaged over the same window; the output is the input a window late times that
//! gain. A box average of a window's minimum never rises above any value in the window, so the
//! gain has fully come down by the time each peak comes out: no sample passes the ceiling.
//!
//! Sources (published; no code copied): the controls follow the "Color Limiter" section of
//! Ableton's public Live 12 manual (Creative Extensions); the running minimum is D. Lemire,
//! "Streaming maximum-minimum filter using no more than three comparisons per element", Nordic
//! Journal of Computing 13(4), 2006; the smoothed look-ahead gain is the technique of e.g.
//! S. Flaherty's and U. Zölzer's descriptions (*DAFX*, 2nd ed., ch. 4, "limiter").
//!
//! Everything is made with the device; nothing is allocated after.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::devices::fast_tanh;
use crate::fx::{db_to_gain, gain_to_db};
use crate::fx2::flush;
use ripple_dsp::smooth::one_pole_at;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/color-limiter.js` has the same). Never
/// change it.
pub const CODE: u16 = 75;
pub const FLOATS: usize = COLOR_LIMITER_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/colorLimiter.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 75,
    key: "colorLimiter",
    name: "Color Limiter",
    role: crate::chain::Role::Audio,
    about: "A look-ahead limiter with character. Gain pushes the sound into the Ceiling, Saturation rounds the peaks before the limiter catches them, and Color picks which end of the spectrum breaks up first.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("gain", "Gain", 0.0, 24.0, 0.0, "dB")
            .param("Color Limiter gain"),
        Field::linear("ceiling", "Ceiling", -24.0, 0.0, -0.3, "dB")
            .param("Color Limiter ceiling"),
        Field::log("release", "Release", 1.0, 1000.0, 80.0, "ms")
            .param("Color Limiter release"),
        Field::int("lookahead", "Lookahead", 0.0, 2.0, 1.0),
        Field::linear("saturation", "Saturation", 0.0, 1.0, 0.3, "%")
            .param("Color Limiter saturation"),
        Field::linear("color", "Color", -1.0, 1.0, 0.0, "")
            .param("Color Limiter color"),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 1.0, "%")
            .param("Color Limiter dry/wet"),
    ],
    presets: &[
        ("Loud and Warm", &[("gain", Value::Num(6.0)), ("saturation", Value::Num(0.5)), ("color", Value::Num(-0.3))]),
        ("Bright Squash", &[("gain", Value::Num(10.0)), ("saturation", Value::Num(0.7)), ("color", Value::Num(0.5)), ("release", Value::Num(40.0))]),
        ("Clean Ceiling", &[("gain", Value::Num(3.0)), ("saturation", Value::Num(0.0)), ("lookahead", Value::Num(2.0))]),
        ("Drum Smash", &[("gain", Value::Num(14.0)), ("release", Value::Num(20.0)), ("saturation", Value::Num(0.6)), ("mix", Value::Num(0.6))]),
    ],
    check: Check {
        card: "color-limiter",
        heard: &[("ceiling", Value::Num(-24.0))],
    },
    round_trip: Some(|v| ColorLimiterSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "colorLimiter", FLOATS, Role::Audio, |m| {
    Box::new(ColorLimiterUnit(ColorLimiter::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Color Limiter (+12 dB, saturated, bright)", || {
    ColorLimiterSettings {
        gain_db: 12.0,
        saturation: 0.6,
        color: 0.5,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub struct ColorLimiterUnit(ColorLimiter);

impl Unit for ColorLimiterUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&ColorLimiterSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn latency(&self) -> usize {
        if self.0.s.on {
            self.0.window
        } else {
            0
        }
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.s.on {
            self.0.window as u64 + 4800
        } else {
            0
        }
    }
    fn reduction(&self) -> f32 {
        if self.0.s.on {
            gain_to_db(self.0.gain.max(1e-6)).min(0.0)
        } else {
            0.0
        }
    }
}

// ---- Settings ----

pub const COLOR_LIMITER_FLOATS: usize = 8;
/// The look-ahead choices, ms.
pub const LOOKAHEADS: [f32; 3] = [1.5, 3.0, 6.0];
/// The longest window, frames at the standard rate.
pub const MOST: usize = 288;

/// The longest window, frames at sample rate `fs` ([`MOST`] at 48 kHz).
pub fn most_frames(fs: f32) -> usize {
    ((LOOKAHEADS[2] * 0.001 * fs) as usize).max(1)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorLimiterSettings {
    pub on: bool,
    /// Into the saturator and limiter, dB (0..24).
    pub gain_db: f32,
    /// The highest a sample may reach, dB (-24..0).
    pub ceiling_db: f32,
    /// ms (1..1000).
    pub release_ms: f32,
    /// Index into [`LOOKAHEADS`].
    pub lookahead: u32,
    /// 0..1.
    pub saturation: f32,
    /// -1 (dark) .. 1 (bright).
    pub color: f32,
    pub mix: f32,
}

impl Default for ColorLimiterSettings {
    fn default() -> Self {
        Self {
            on: true,
            gain_db: 0.0,
            ceiling_db: -0.3,
            release_ms: 100.0,
            lookahead: 1,
            saturation: 0.2,
            color: 0.0,
            mix: 1.0,
        }
    }
}

impl ColorLimiterSettings {
    /// on, gain (dB), ceiling (dB), release (ms), look-ahead (1.5 3 6 ms), saturation, color,
    /// mix.
    pub fn to_floats(&self) -> [f32; COLOR_LIMITER_FLOATS] {
        [
            self.on as u32 as f32,
            self.gain_db,
            self.ceiling_db,
            self.release_ms,
            self.lookahead as f32,
            self.saturation,
            self.color,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            gain_db: at(1).clamp(0.0, 24.0),
            ceiling_db: at(2).clamp(-24.0, 0.0),
            release_ms: at(3).clamp(1.0, 1000.0),
            lookahead: at(4).round().clamp(0.0, 2.0) as u32,
            saturation: at(5).clamp(0.0, 1.0),
            color: at(6).clamp(-1.0, 1.0),
            mix: at(7).clamp(0.0, 1.0),
        }
    }
}

// ---- Pure arithmetic ----

/// The look-ahead window, frames.
pub fn window_frames(lookahead: u32) -> usize {
    window_frames_at(lookahead, crate::SAMPLE_RATE as f32)
}

/// The look-ahead window, frames at sample rate `fs`.
pub fn window_frames_at(lookahead: u32, fs: f32) -> usize {
    ((LOOKAHEADS[lookahead.min(2) as usize] * 0.001 * fs) as usize).clamp(1, most_frames(fs))
}

/// The saturator: `sat` of a soft clipper (scaled so small signals pass at unity) mixed in.
#[inline]
pub fn saturate(x: f32, sat: f32) -> f32 {
    x + sat * (fast_tanh(x) - x)
}

/// The colour's tilt either side of 1 kHz: the weights of the lows and highs before the
/// saturator (±9 dB at the ends); after it they are undone.
pub fn tilt(color: f32) -> (f32, f32) {
    let c = color.clamp(-1.0, 1.0);
    (db_to_gain(-9.0 * c), db_to_gain(9.0 * c))
}

/// A one-pole release's step per frame for `ms`.
fn release_coef(ms: f32, fs: f32) -> f32 {
    one_pole_at(1000.0 / (std::f32::consts::TAU * ms.max(0.1)), fs)
}

// ---- The DSP ----

pub struct ColorLimiter {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ColorLimiterSettings,
    window: usize,
    /// The delay line (stereo, interleaved per frame) and the gains for the box average.
    line: Box<[[f32; 2]]>,
    /// The input as it came, a window late too (for Dry/Wet).
    raw: Box<[[f32; 2]]>,
    gains: Box<[f32]>,
    /// The running minimum's queue: (frame, needed gain), oldest first, in a ring.
    queue: Box<[(u64, f32)]>,
    head: usize,
    len: usize,
    at: u64,
    pos: usize,
    /// The released gain, the box average's sum (renewed every window), and the gain now.
    held: f32,
    sum: f64,
    gain: f32,
    lows: [[f32; 2]; 2],
    split: f32,
    pre: (f32, f32),
    drive: f32,
    ceiling: f32,
    release: f32,
}

impl ColorLimiter {
    /// Makes its buffers at the standard rate (allocates: control side).
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// Makes its buffers for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let most = most_frames(fs);
        let mut c = Self {
            fs,
            s: ColorLimiterSettings::default(),
            window: 0,
            line: vec![[0.0; 2]; most].into_boxed_slice(),
            raw: vec![[0.0; 2]; most].into_boxed_slice(),
            gains: vec![1.0; most].into_boxed_slice(),
            queue: vec![(0, 1.0); most + 1].into_boxed_slice(),
            head: 0,
            len: 0,
            at: 0,
            pos: 0,
            held: 1.0,
            sum: 0.0,
            gain: 1.0,
            lows: [[0.0; 2]; 2],
            split: one_pole_at(1000.0, fs),
            pre: (1.0, 1.0),
            drive: 1.0,
            ceiling: 1.0,
            release: 0.0,
        };
        c.set(&ColorLimiterSettings::default());
        c
    }

    fn reset(&mut self, window: usize) {
        self.window = window;
        self.line.fill([0.0; 2]);
        self.raw.fill([0.0; 2]);
        self.gains.fill(1.0);
        self.head = 0;
        self.len = 0;
        self.pos = 0;
        self.held = 1.0;
        self.sum = window as f64;
        self.gain = 1.0;
    }

    pub fn set(&mut self, s: &ColorLimiterSettings) {
        let w = window_frames_at(s.lookahead, self.fs);
        if w != self.window || (s.on && !self.s.on) {
            self.reset(w);
        }
        self.s = *s;
        self.pre = tilt(s.color);
        self.drive = db_to_gain(s.gain_db);
        self.ceiling = db_to_gain(s.ceiling_db);
        self.release = release_coef(s.release_ms, self.fs);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let w = self.window;
        let cap = self.queue.len();
        let (lo, hi) = self.pre;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            // Colour, drive, saturate, uncolour.
            let mut y = [0.0f32; 2];
            for (c, v) in [*l, *r].into_iter().enumerate() {
                let x = v * self.drive;
                let low = &mut self.lows[c][0];
                *low += self.split * (x - *low);
                let tilted = lo * *low + hi * (x - *low);
                let sat = saturate(tilted, s.saturation);
                let back = &mut self.lows[c][1];
                *back += self.split * (sat - *back);
                y[c] = *back / lo + (sat - *back) / hi;
            }
            let peak = y[0].abs().max(y[1].abs());
            let need = if peak > self.ceiling { self.ceiling / peak } else { 1.0 };
            // The running minimum over the last `w` frames.
            while self.len > 0 && self.queue[(self.head + self.len - 1) % cap].1 >= need {
                self.len -= 1;
            }
            self.queue[(self.head + self.len) % cap] = (self.at, need);
            self.len += 1;
            if self.queue[self.head].0 + w as u64 <= self.at {
                self.head = (self.head + 1) % cap;
                self.len -= 1;
            }
            let min = self.queue[self.head].1;
            self.at += 1;
            // Let go at the release rate; come down at once (the average makes it smooth).
            self.held = if min < self.held {
                min
            } else {
                self.held + self.release * (min - self.held)
            };
            // The box average over the window.
            let p = self.pos;
            self.sum += (self.held - self.gains[p]) as f64;
            self.gains[p] = self.held;
            let dry = self.line[p];
            self.line[p] = [y[0], y[1]];
            let was = self.raw[p];
            self.raw[p] = [*l, *r];
            self.pos = if p + 1 >= w {
                // Renewed once a window, so rounding never builds up.
                self.sum = self.gains[..w].iter().map(|&g| g as f64).sum();
                0
            } else {
                p + 1
            };
            self.gain = (self.sum / w as f64) as f32;
            // A window late: the delayed sample at the averaged gain, never over the ceiling.
            let g = self.gain;
            let out = [
                (dry[0] * g).clamp(-self.ceiling, self.ceiling),
                (dry[1] * g).clamp(-self.ceiling, self.ceiling),
            ];
            *l = was[0] + s.mix * (out[0] - was[0]);
            *r = was[1] + s.mix * (out[1] - was[1]);
        }
        for v in self.lows.iter_mut().flatten() {
            flush(v);
        }
    }
}

impl Default for ColorLimiter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: ColorLimiterSettings, x: &[f32]) -> (Vec<f32>, ColorLimiter) {
        let mut c = ColorLimiter::new();
        c.set(&s);
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(100).zip(r.chunks_mut(100)) {
            c.process(a, b);
        }
        assert!(l.iter().all(|v| v.is_finite()));
        (l, c)
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = ColorLimiterSettings { gain_db: 9.0, lookahead: 2, color: -0.5, ..Default::default() };
        assert_eq!(ColorLimiterSettings::from_floats(&s.to_floats()), s);
        let w = ColorLimiterSettings::from_floats(&[1.0, 99.0, 5.0, 0.0, 7.0]);
        assert_eq!((w.gain_db, w.ceiling_db, w.release_ms, w.lookahead), (24.0, 0.0, 1.0, 2));
        assert_eq!(window_frames(1), 144);
        assert_eq!(saturate(0.0, 1.0), 0.0);
    }

    #[test]
    fn nothing_passes_the_ceiling_and_quiet_sound_passes_late_and_clean() {
        // Bursts of a loud sine with silences: never above -6 dB after the gain.
        let mut x = vec![0.0f32; 48_000];
        for (i, v) in x.iter_mut().enumerate() {
            if (i / 4000) % 2 == 1 {
                *v = 0.9 * (i as f32 * 0.07).sin();
            }
        }
        let s = ColorLimiterSettings { gain_db: 18.0, ceiling_db: -6.0, saturation: 0.0, ..Default::default() };
        let (y, c) = run(s, &x);
        let top = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(top <= db_to_gain(-6.0) + 1e-5, "{top}");
        assert!(top > db_to_gain(-6.5), "it is loud: {top}");
        assert_eq!(c.window, 144);
        // Quiet and clean: the input a window late, unchanged.
        let q: Vec<f32> = (0..2000).map(|i| 0.1 * (i as f32 * 0.05).sin()).collect();
        let s = ColorLimiterSettings { saturation: 0.0, ..Default::default() };
        let (y, _) = run(s, &q);
        for i in 200..2000 {
            assert!((y[i] - q[i - 144]).abs() < 1e-4, "{i}");
        }
    }

    #[test]
    fn saturation_and_color_change_the_sound() {
        let x: Vec<f32> = (0..9600).map(|i| 0.5 * (i as f32 * 0.03).sin()).collect();
        let base = ColorLimiterSettings { gain_db: 12.0, saturation: 0.0, ceiling_db: 0.0, ..Default::default() };
        let (a, _) = run(base, &x);
        let (b, _) = run(ColorLimiterSettings { saturation: 1.0, ..base }, &x);
        let (c, _) = run(ColorLimiterSettings { saturation: 1.0, color: 1.0, ..base }, &x);
        let diff = |p: &[f32], q: &[f32]| p.iter().zip(q).skip(2000).map(|(u, v)| (u - v).abs()).sum::<f32>();
        assert!(diff(&a, &b) > 10.0);
        assert!(diff(&b, &c) > 1.0);
    }
}
