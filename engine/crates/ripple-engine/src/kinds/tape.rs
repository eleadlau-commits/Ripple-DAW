//! Tape: tape saturation, ported from Airwindows "Tape" by Chris Johnson
//! (<https://github.com/airwindows/airwindows>, `plugins/LinuxVST/src/Tape/TapeProc.cpp`,
//! Copyright (c) 2018 Chris Johnson, MIT licence; see THIRD_PARTY.md for the licence text),
//! translated into Rust. What it does, in its author's terms:
//! * **UnBox**: the input is split into a "fringe" (what a sine/asin round trip through a very
//!   low, very narrow band pass leaves behind) and the rest; only the rest is driven (`slam`),
//!   so the drive does not boost the fringe;
//! * **Soften**: the highs (what a one-pole low pass leaves out) pull the drive back by
//!   1 - cos, more on louder highs, depending on their polarity;
//! * **Spiral**: the saturation curve sin(x |x|) / |x|, its input clipped at √(π/2);
//! * **Head bump**: a cubic-limited integrator through a resonant band pass around 50 Hz (at
//!   44.1 kHz; here scaled to 48 kHz), added back by `bump` and kept from ringing;
//! * **ADClip**: a soft knee into ±0.99 that blends with the last frame (the golden ratio's
//!   "softness"), then a hard limit.
//!
//! As in the original, the filters run in two interleaved sets that take alternate frames
//! (`flip`), and in double precision (the band passes are very narrow); the sines and arcsines
//! are taken in single precision ([`fast_sin`]), and both channels run side by side each frame.
//! Ripple adds an output gain and a dry/wet mix; the original's 32-bit dither and denormal noise
//! are left out (the engine runs in float and flushes denormals instead). Nothing is
//! allocated.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
#[cfg(test)]
use crate::SAMPLE_RATE;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs (`core/devices/tape.js` has the same). Never change
/// it.
pub const CODE: u16 = 93;
pub const FLOATS: usize = TAPE_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/tape.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 93,
    key: "tape",
    name: "Tape",
    role: crate::chain::Role::Audio,
    about: "Tape saturation, ported from Airwindows Tape. Slam drives the sound into a gentle tape curve with a low-end head bump and a soft clip at the top. Output sets the level and Dry/Wet blends in the clean sound.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("slam", "Slam", -12.0, 12.0, 0.0, "dB")
            .param("Tape slam"),
        Field::linear("bump", "Head bump", 0.0, 1.0, 0.5, "%")
            .param("Tape head bump"),
        Field::linear("output", "Output", -24.0, 12.0, 0.0, "dB")
            .param("Tape output"),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 1.0, "%")
            .param("Tape dry/wet"),
    ],
    presets: &[
        ("Gentle Glue", &[("slam", Value::Num(2.0)), ("bump", Value::Num(0.3))]),
        ("Slammed", &[("slam", Value::Num(9.0)), ("bump", Value::Num(0.6)), ("output", Value::Num(-4.0))]),
        ("Low Bump", &[("bump", Value::Num(1.0))]),
        ("Parallel Tape", &[("slam", Value::Num(8.0)), ("mix", Value::Num(0.5))]),
    ],
    check: Check {
        card: "tape",
        heard: &[("output", Value::Num(-12.0))],
    },
    round_trip: Some(|v| TapeSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

/// Its kind, with its row in the bench and the speed gate.
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "tape", FLOATS, Role::Audio, |m| {
    Box::new(TapeUnit(Tape::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Tape (slammed +6 dB, head bump)", || {
    TapeSettings {
        slam_db: 6.0,
        bump: 0.6,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// How the free chain runs it. Nothing here allocates, locks or blocks.
#[derive(Default)]
pub struct TapeUnit(Tape);

impl Unit for TapeUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&TapeSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        // The head bump rings a little.
        if self.0.settings().on {
            self.0.fs as u64 / 2
        } else {
            0
        }
    }
}

// ---- The DSP ----

/// How many numbers [`TapeSettings::from_floats`] reads.
pub const TAPE_FLOATS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapeSettings {
    pub on: bool,
    /// The drive into the tape, dB (-12..12; Airwindows' "Slam").
    pub slam_db: f32,
    /// The head bump's level, 0..1.
    pub bump: f32,
    /// dB after (-24..12); dry 0 .. wet 1.
    pub output_db: f32,
    pub mix: f32,
}

impl Default for TapeSettings {
    fn default() -> Self {
        Self {
            on: true,
            slam_db: 0.0,
            bump: 0.5,
            output_db: 0.0,
            mix: 1.0,
        }
    }
}

impl TapeSettings {
    /// on, slam (dB), bump, output (dB), mix.
    pub fn to_floats(&self) -> [f32; TAPE_FLOATS] {
        [
            if self.on { 1.0 } else { 0.0 },
            self.slam_db,
            self.bump,
            self.output_db,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> TapeSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        TapeSettings {
            on: at(0) >= 0.5,
            slam_db: at(1).clamp(-12.0, 12.0),
            bump: at(2).clamp(0.0, 1.0),
            output_db: at(3).clamp(-24.0, 12.0),
            mix: at(4).clamp(0.0, 1.0),
        }
    }
}

/// Airwindows' band pass (`biquad[0..6]`: frequency as a share of the rate, resonance, then
/// b0, b1 (always 0 here), b2, a1, a2), from the bilinear transform.
#[derive(Debug, Clone, Copy, Default)]
pub struct BandPass {
    b0: f64,
    a1: f64,
    a2: f64,
}

impl BandPass {
    pub fn new(freq: f64, q: f64) -> BandPass {
        let k = (std::f64::consts::PI * freq).tan();
        let norm = 1.0 / (1.0 + k / q + k * k);
        BandPass {
            b0: k / q * norm,
            a1: 2.0 * (k * k - 1.0) * norm,
            a2: (1.0 - k / q + k * k) * norm,
        }
    }

    /// One frame through the filter with state `z` (transposed direct form II, as the
    /// original's "interleaved biquad"); b2 = -b0.
    #[inline]
    pub fn run(&self, x: f64, z: &mut [f64; 2]) -> f64 {
        let y = x * self.b0 + z[0];
        z[0] = -(y * self.a1) + z[1];
        z[1] = -x * self.b0 - y * self.a2;
        y
    }
}

/// sin(x), in single precision: the original calls the double-precision library sine and arcsine
/// six times a frame per channel, the most of its cost; single precision (within 1e-6 here)
/// takes about a third less and is far below what the curves do to the sound.
#[inline]
pub fn fast_sin(x: f64) -> f64 {
    (x as f32).sin() as f64
}

/// asin(x) for x in -1..1, in single precision (see [`fast_sin`]).
#[inline]
pub fn fast_asin(x: f64) -> f64 {
    (x as f32).asin() as f64
}

/// The Spiral curve: sin(x |x|) / |x|, with x clipped at √(π/2) (where sin(x |x|) peaks).
#[inline]
pub fn spiral(x: f64) -> f64 {
    let x = x.clamp(-1.253_314_137_315_5, 1.253_314_137_315_5);
    let a = x.abs();
    if a == 0.0 {
        0.0
    } else {
        fast_sin(x * a) / a
    }
}

/// ADClip's soft knee: (input, last frame) to (output, the new last frame).
#[inline]
pub fn ad_clip(mut x: f64, mut last: f64) -> f64 {
    const S: f64 = 0.618_033_988_749_894_8;
    if last >= 0.99 {
        last = if x < 0.99 {
            0.99 * S + x * (1.0 - S)
        } else {
            0.99
        };
    }
    if last <= -0.99 {
        last = if x > -0.99 {
            -0.99 * S + x * (1.0 - S)
        } else {
            -0.99
        };
    }
    if x > 0.99 {
        x = if last < 0.99 {
            0.99 * S + last * (1.0 - S)
        } else {
            0.99
        };
    }
    if x < -0.99 {
        x = if last > -0.99 {
            -0.99 * S + last * (1.0 - S)
        } else {
            -0.99
        };
    }
    x.clamp(-0.99, 0.99)
}

/// One channel's state: per filter set (A and B, alternating), the mid roller, the head
/// bump's integrator and the two band passes' states; and ADClip's last frame.
#[derive(Debug, Clone, Copy, Default)]
struct Channel {
    roller: [f64; 2],
    bump: [f64; 2],
    bump_z: [[f64; 2]; 2],
    tone_z: [[f64; 2]; 2],
    last: f64,
}

#[derive(Debug, Clone)]
pub struct Tape {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: TapeSettings,
    input: f64,
    output: f32,
    bump_freq: f64,
    roll: f64,
    head: BandPass,
    tone: BandPass,
    ch: [Channel; 2],
    flip: bool,
}

impl Default for Tape {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Tape {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut t = Self {
            fs,
            s: TapeSettings::default(),
            input: 1.0,
            output: 1.0,
            bump_freq: 0.0,
            roll: 0.0,
            head: BandPass::default(),
            tone: BandPass::default(),
            ch: [Channel::default(); 2],
            flip: false,
        };
        t.set(&TapeSettings::default());
        t
    }

    pub fn set(&mut self, s: &TapeSettings) {
        self.s = *s;
        let scale = self.fs as f64 / 44_100.0;
        self.input = 10f64.powf(s.slam_db as f64 / 20.0);
        self.output = crate::fx::db_to_gain(s.output_db);
        self.bump_freq = 0.12 / scale;
        self.roll = (1.0 - 0.618_033_988_749_894_8) / scale;
        self.head = BandPass::new(0.0072 / scale, 0.0009);
        self.tone = BandPass::new(0.032 / scale, 0.0007);
    }

    pub fn settings(&self) -> &TapeSettings {
        &self.s
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let n = left.len().min(right.len());
        let p = Frame {
            input: self.input,
            roll: self.roll,
            bump_freq: self.bump_freq,
            bump_gain: self.s.bump as f64 * 0.1,
            head: self.head,
            tone: self.tone,
        };
        let mix = self.s.mix;
        let out = self.output;
        let mut flip = self.flip;
        let [cl, cr] = &mut self.ch;
        // Both channels each frame: their chains are independent, so the processor runs them
        // side by side (each is one long chain of sines through the frames).
        for (l, r) in left[..n].iter_mut().zip(right[..n].iter_mut()) {
            let k = usize::from(!flip);
            let (dl, dr) = (*l, *r);
            let wl = cl.frame(dl as f64, k, &p) as f32 * out;
            let wr = cr.frame(dr as f64, k, &p) as f32 * out;
            *l = dl + mix * (wl - dl);
            *r = dr + mix * (wr - dr);
            flip = !flip;
        }
        self.flip = flip;
        for st in self.ch.iter_mut() {
            for z in st
                .bump_z
                .iter_mut()
                .chain(st.tone_z.iter_mut())
                .flatten()
                .chain(st.roller.iter_mut())
                .chain(st.bump.iter_mut())
            {
                if !z.is_finite() || z.abs() < 1e-30 {
                    *z = 0.0;
                }
            }
        }
    }
}

/// What one frame of one channel needs of the settings.
struct Frame {
    input: f64,
    roll: f64,
    bump_freq: f64,
    bump_gain: f64,
    head: BandPass,
    tone: BandPass,
}

impl Channel {
    /// One frame through the tape, with filter set `k` (0 or 1, alternating frames).
    #[inline(always)]
    fn frame(&mut self, dry: f64, k: usize, p: &Frame) -> f64 {
        // The mid roller splits off the highs.
        self.roller[k] = self.roller[k] * (1.0 - p.roll) + dry * p.roll;
        let highs = dry - self.roller[k];
        // The head bump: a cubic-limited integrator through a resonant band pass.
        let mut b = self.bump[k] + dry * 0.05;
        b -= b * b * b * p.bump_freq;
        b = fast_sin(b);
        b = fast_asin(p.head.run(b, &mut self.bump_z[k]).clamp(-1.0, 1.0));
        // UnBox: what the round trip through the narrow band pass keeps is driven.
        let mut x = fast_sin(dry);
        x = fast_asin(p.tone.run(x, &mut self.tone_z[k]).clamp(-1.0, 1.0));
        let ground = dry - x;
        x *= p.input;
        // Soften: louder highs pull the drive back, by polarity (soften is 0 where highs is).
        let a = (highs.abs() * std::f64::consts::FRAC_PI_2).min(std::f64::consts::FRAC_PI_2);
        let soften = 1.0 - fast_sin(std::f64::consts::FRAC_PI_2 - a);
        x -= soften.copysign(highs);
        x = spiral(x);
        // Keep the head bump from ringing: towards 0 by `suppress` when past it.
        let suppress = (1.0 - x.abs()) * 0.00013;
        for bb in [&mut b, &mut self.bump[1 - k]] {
            let over = (bb.abs() > suppress) as u8 as f64;
            *bb -= over * suppress.copysign(*bb);
        }
        self.bump[k] = b;
        x += ground;
        x += (self.bump[0] + self.bump[1]) * p.bump_gain;
        x = ad_clip(x, self.last);
        self.last = x;
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = SAMPLE_RATE as f32;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / FS).sin())
            .collect()
    }

    fn run(s: TapeSettings, x: &[f32]) -> Vec<f32> {
        let mut t = Tape::default();
        t.set(&s);
        let mut l = x.to_vec();
        let mut r = x.to_vec();
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            t.process(bl, br);
        }
        assert_eq!(l, r);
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
    fn settings_round_trip_and_hold_to_range() {
        let s = TapeSettings {
            on: true,
            slam_db: 6.0,
            bump: 0.2,
            output_db: -3.0,
            mix: 0.7,
        };
        assert_eq!(TapeSettings::from_floats(&s.to_floats()), s);
        let w = TapeSettings::from_floats(&[0.0, 99.0, -1.0, f32::NAN]);
        assert!(!w.on);
        assert_eq!(
            (w.slam_db, w.bump, w.output_db, w.mix),
            (12.0, 0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn the_fast_sine_and_arcsine_are_close() {
        for i in -400..=400 {
            let x = i as f64 / 50.0;
            assert!((fast_sin(x) - x.sin()).abs() < 1e-5, "{x}");
        }
        for i in -100..=100 {
            let x = i as f64 / 100.0;
            assert!((fast_asin(x) - x.asin()).abs() < 1e-6, "{x}");
        }
    }

    #[test]
    fn the_curves_are_airwindows() {
        // Spiral is held past √(π/2) (where sin(x |x|) peaks) and near-linear for small signals.
        let top = 1.0 / 1.253_314_137_315_5;
        assert!((spiral(1.253_314_137_315_5) - top).abs() < 1e-5);
        assert!((spiral(5.0) - top).abs() < 1e-5);
        assert!((spiral(-5.0) + top).abs() < 1e-5);
        assert!((spiral(0.01) - 0.01).abs() < 1e-6);
        assert_eq!(spiral(0.0), 0.0);
        // ADClip never passes 0.99 and leaves quiet frames alone.
        assert_eq!(ad_clip(0.5, 0.4), 0.5);
        assert!(ad_clip(3.0, 0.5) <= 0.99);
        // A jump past it lands between the knee and the last frame; held there, it stays.
        assert!((ad_clip(3.0, 0.5) - (0.99 * 0.618_034 + 0.5 * 0.381_966)).abs() < 1e-5);
        assert_eq!(ad_clip(3.0, 0.99), 0.99);
        assert_eq!(ad_clip(-3.0, -0.99), -0.99);
    }

    #[test]
    fn quiet_sound_passes_nearly_unchanged_and_loud_sound_saturates() {
        let quiet = sine(1000.0, 0.05, 16_384);
        let y = run(
            TapeSettings {
                bump: 0.0,
                ..TapeSettings::default()
            },
            &quiet,
        );
        let g = level_at(&y[4096..], 1000.0) / level_at(&quiet[4096..], 1000.0);
        assert!((g - 1.0).abs() < 0.05, "{g}");
        let loud = sine(1000.0, 0.9, 16_384);
        let y = run(
            TapeSettings {
                slam_db: 12.0,
                bump: 0.0,
                ..TapeSettings::default()
            },
            &loud,
        );
        assert!(y.iter().all(|v| v.abs() <= 0.99 + 1e-6));
        // Odd harmonics from the Spiral curve.
        let h3 = level_at(&y[4096..], 3000.0) / level_at(&y[4096..], 1000.0);
        assert!(h3 > 0.01, "{h3}");
    }

    #[test]
    fn the_head_bump_lifts_the_lows() {
        let x = sine(55.0, 0.2, 48_000);
        let flat = run(
            TapeSettings {
                bump: 0.0,
                ..TapeSettings::default()
            },
            &x,
        );
        let bumped = run(
            TapeSettings {
                bump: 1.0,
                ..TapeSettings::default()
            },
            &x,
        );
        let (a, b) = (
            level_at(&flat[24_000..], 55.0),
            level_at(&bumped[24_000..], 55.0),
        );
        assert!(b > a * 1.05, "{a} {b}");
        assert!(bumped.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn mix_zero_is_the_dry_signal() {
        let x = sine(300.0, 0.8, 4800);
        let y = run(
            TapeSettings {
                slam_db: 12.0,
                mix: 0.0,
                ..TapeSettings::default()
            },
            &x,
        );
        assert_eq!(x, y);
        let y = run(
            TapeSettings {
                on: false,
                slam_db: 12.0,
                ..TapeSettings::default()
            },
            &x,
        );
        assert_eq!(x, y);
    }

    #[test]
    fn a_track_of_tape_runs_fast_enough() {
        let mut t = Tape::default();
        let mut l = sine(440.0, 0.7, 128);
        let mut r = l.clone();
        let start = std::time::Instant::now();
        for _ in 0..375 {
            t.process(&mut l, &mut r);
        }
        assert!(start.elapsed().as_secs_f64() < 1.0);
    }
}
