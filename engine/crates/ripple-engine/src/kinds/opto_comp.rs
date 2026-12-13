//! Opto Compressor: a smooth, program-dependent leveller of the optical kind, of Ripple's own
//! design (no particular unit is modelled). One Peak Reduction control sets how hard it works
//! and one Gain control makes up the level; Compress is gentle (about 3:1 over a wide knee),
//! Limit firm (about 12:1). Like a light-dependent resistor, its gain cell is slow to let go
//! and remembers: it releases quickly through the first part of the recovery and then slowly,
//! and the slow part lengthens (up to seconds) the longer and harder it has been working. The
//! detector hears the compressor's own output (feedback), with an optional lift of the upper
//! mids (Emphasis) so sibilant or bright sounds are held down sooner.
//!
//! M25 voices it as the tube compressor-limiter Live 13's release notes describe ("smooth and
//! warm"): the makeup goes through a tube stage that adds a little second harmonic, more as
//! the level rises (about 1% at -6 dBFS, 2.5% at full scale; a single-ended triode's even
//! distortion), with a DC blocker after it; its level and its gain are unchanged. The cell's 10 ms attack and its fast-then-slow,
//! remembering release were already that kind's.
//!
//! Sources (published; no code copied):
//! * feedback detection and the soft-knee static curve: D. Giannoulis, M. Massberg and
//!   J. D. Reiss, "Digital dynamic range compressor design: a tutorial and analysis", JAES
//!   60(6), 2012;
//! * the two-stage, history-dependent release of photoresistive cells: J. D. Reiss and
//!   A. P. McPherson, *Audio Effects: Theory, Implementation and Application*, CRC Press 2014,
//!   ch. 6; manufacturers' published LDR decay curves (resistance recovers fast, then slowly);
//! * the Emphasis shelf is R. Bristow-Johnson's cookbook high shelf;
//! * the tube stage's even harmonics: U. Zölzer (ed.), *DAFX*, 2nd ed., Wiley 2011, ch. 4
//!   ("tube simulation": a square term for the second harmonic).
//!
//! Nothing is allocated.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, fast_db, fast_gain, gain_reduction, Coefs};
use ripple_dsp::smooth::coef_ms_at;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/opto-comp.js` has the same). Never
/// change it.
pub const CODE: u16 = 125;
pub const FLOATS: usize = OPTO_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/optoComp.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 125,
    key: "optoComp",
    name: "Opto Compressor",
    role: crate::chain::Role::Audio,
    about: "A smooth, warm leveller of the optical tube kind, for vocals, bass and guitar. Peak Reduction sets how much it works and Gain makes up the level through a tube stage; Compress or Limit picks the curve. Its release is fast, then slow, and grows longer the longer it works. Emphasis makes it react more to the upper mids.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("reduction", "Opto peak reduction", 0.0, 100.0, 0.0, "")
            .param("Opto peak reduction"),
        Field::linear("gain", "Opto gain", 0.0, 40.0, 0.0, "dB")
            .param("Opto gain"),
        Field::flag("limit", "Limit", false),
        Field::linear("emphasis", "Opto emphasis", 0.0, 1.0, 0.0, "%")
            .param("Opto emphasis"),
        Field::linear("mix", "Opto dry/wet", 0.0, 1.0, 1.0, "%")
            .param("Opto dry/wet"),
    ],
    presets: &[
        ("Smooth Vocal", &[("reduction", Value::Num(55.0)), ("gain", Value::Num(8.0))]),
        ("Bass Leveller", &[("reduction", Value::Num(65.0)), ("gain", Value::Num(10.0))]),
        ("Guitar Sustain", &[("reduction", Value::Num(70.0)), ("gain", Value::Num(12.0))]),
        ("Clean Guitar Even", &[("reduction", Value::Num(40.0)), ("gain", Value::Num(5.0)), ("emphasis", Value::Num(0.3))]),
        ("Gentle Mix", &[("reduction", Value::Num(30.0)), ("gain", Value::Num(3.0)), ("mix", Value::Num(0.7))]),
        ("De-Essy Limit", &[("reduction", Value::Num(60.0)), ("gain", Value::Num(9.0)), ("limit", Value::Flag(true)), ("emphasis", Value::Num(0.8))]),
        ("Squeezed Room", &[("reduction", Value::Num(90.0)), ("gain", Value::Num(18.0)), ("limit", Value::Flag(true))]),
    ],
    check: Check {
        card: "opto-comp",
        heard: &[("reduction", Value::Num(100.0)), ("limit", Value::Flag(true))],
    },
    round_trip: Some(|v| OptoSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "optoComp", FLOATS, Role::Audio, |m| {
    Box::new(OptoUnit(OptoComp::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Opto Compressor (peak reduction 70, emphasis)", || {
    OptoSettings {
        reduction: 70.0,
        gain_db: 10.0,
        emphasis: 0.5,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct OptoUnit(OptoComp);

impl Unit for OptoUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&OptoSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn reduction(&self) -> f32 {
        self.0.reduction
    }
}

// ---- Settings ----

pub const OPTO_FLOATS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OptoSettings {
    pub on: bool,
    /// Peak Reduction, 0..100.
    pub reduction: f32,
    /// Makeup, 0..40 dB.
    pub gain_db: f32,
    /// Limit rather than compress.
    pub limit: bool,
    /// How much the detector hears the upper mids louder, 0..1.
    pub emphasis: f32,
    /// Dry 0 .. wet 1.
    pub mix: f32,
}

impl Default for OptoSettings {
    fn default() -> Self {
        Self {
            on: true,
            reduction: 0.0,
            gain_db: 0.0,
            limit: false,
            emphasis: 0.0,
            mix: 1.0,
        }
    }
}

impl OptoSettings {
    /// on, peak reduction, gain, limit, emphasis, mix.
    pub fn to_floats(&self) -> [f32; OPTO_FLOATS] {
        [
            self.on as u32 as f32,
            self.reduction,
            self.gain_db,
            self.limit as u32 as f32,
            self.emphasis,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            reduction: at(1).clamp(0.0, 100.0),
            gain_db: at(2).clamp(0.0, 40.0),
            limit: at(3) >= 0.5,
            emphasis: at(4).clamp(0.0, 1.0),
            mix: at(5).clamp(0.0, 1.0),
        }
    }
}

// ---- Pure arithmetic ----

/// The threshold, dB, for a Peak Reduction of 0..100 (0 hardly touches anything).
pub fn opto_threshold(reduction: f32) -> f32 {
    6.0 - 0.48 * reduction.clamp(0.0, 100.0)
}

/// The gain change, dB, for a detected level: gentle (3:1, a 12 dB knee) or limiting (12:1,
/// a 4 dB knee).
pub fn opto_curve(x_db: f32, threshold: f32, limit: bool) -> f32 {
    if limit {
        gain_reduction(x_db, threshold, 12.0, 4.0)
    } else {
        gain_reduction(x_db, threshold, 3.0, 12.0)
    }
}

/// The release's time constant, ms, for how far the cell still has to come back (`gap`, dB
/// above 0: the reduction in use less the one asked for) and its memory `charge` (0..1): fast
/// (60 ms) through the first part, then slow, 0.4 to 4 s as the charge grows.
pub fn opto_release_ms(gap: f32, charge: f32) -> f32 {
    if gap > 3.0 {
        60.0
    } else {
        400.0 + 3600.0 * charge.clamp(0.0, 1.0)
    }
}

/// How much square term the tube stage adds (the second harmonic over the first is half
/// this times the level).
const TUBE_EVEN: f32 = 0.05;

/// The tube makeup stage's curve before its DC blocker: the sound plus a little of its square
/// (its peaks held below 1 first, so loud ones add no more than full scale's).
#[inline]
pub fn opto_tube(x: f32) -> f32 {
    let c = crate::kinds::drum_synth::soft_clip(x);
    x + TUBE_EVEN * c * c
}

// ---- The DSP ----

/// The cell's attack, ms.
const ATTACK_MS: f32 = 10.0;

#[derive(Debug, Clone)]
pub struct OptoComp {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: OptoSettings,
    threshold: f32,
    gain: f32,
    att: f32,
    fast: f32,
    up: f32,
    down: f32,
    emph: Coefs,
    z: [f32; 2],
    /// The gain change in use, dB, and the cell's memory (0..1).
    env: f32,
    charge: f32,
    /// The last frame's gain (the detector hears the output).
    last: f32,
    pub reduction: f32,
    /// The DC blocker's last input and output, per channel.
    dc: [[f32; 2]; 2],
}

impl Default for OptoComp {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: Default::default(),
            threshold: Default::default(),
            gain: Default::default(),
            att: Default::default(),
            fast: Default::default(),
            up: Default::default(),
            down: Default::default(),
            emph: Coefs::IDENTITY,
            z: Default::default(),
            env: Default::default(),
            charge: Default::default(),
            last: Default::default(),
            reduction: Default::default(),
            dc: [[0.0; 2]; 2],
        }
    }
}

impl OptoComp {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    pub fn set(&mut self, s: &OptoSettings) {
        self.s = *s;
        self.threshold = opto_threshold(s.reduction);
        self.gain = db_to_gain(s.gain_db);
        let fs = self.fs;
        self.att = coef_ms_at(ATTACK_MS, fs);
        self.fast = coef_ms_at(opto_release_ms(6.0, 0.0), fs);
        self.up = coef_ms_at(1000.0, fs);
        self.down = coef_ms_at(5000.0, fs);
        self.emph = Coefs::high_shelf_at(2500.0, 12.0 * s.emphasis, fs as f64);
        if self.last == 0.0 {
            self.last = 1.0;
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        // The DC blocker after the drive (about 5 Hz).
        let dc_pole = ripple_dsp::smooth::dc_pole(self.fs);
        if !self.s.on {
            (self.env, self.charge, self.last, self.reduction) = (0.0, 0.0, 1.0, 0.0);
            self.dc = [[0.0; 2]; 2];
            return;
        }
        let (th, limit, mix, gain, att) = (
            self.threshold,
            self.s.limit,
            self.s.mix,
            self.gain,
            self.att,
        );
        let c = self.emph;
        // The memory charges over about a second of work and drains over five.
        let (up, down) = (self.up, self.down);
        // The release's two stages (the slow one as the memory stands at the block's start).
        let fast = self.fast;
        let slow = coef_ms_at(opto_release_ms(0.0, self.charge), self.fs);
        let mut deepest = 0.0f32;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            // The detector: the mid of the output so far, with its emphasis.
            let x = 0.5 * (*l + *r) * self.last;
            let z = &mut self.z;
            let e = c.b0 * x + z[0];
            z[0] = c.b1 * x - c.a1 * e + z[1];
            z[1] = c.b2 * x - c.a2 * e;
            let target = opto_curve(fast_db(e.abs()), th, limit);
            let coef = if target < self.env {
                att
            } else if target - self.env > 3.0 {
                fast
            } else {
                slow
            };
            self.env = target + coef * (self.env - target);
            let work = (-self.env / 12.0).clamp(0.0, 1.0);
            self.charge = if work > self.charge {
                work + up * (self.charge - work)
            } else {
                work + down * (self.charge - work)
            };
            deepest = deepest.min(self.env);
            let g = fast_gain(self.env);
            self.last = g;
            for (c, v) in [&mut *l, &mut *r].into_iter().enumerate() {
                let [x1, y1] = &mut self.dc[c];
                let y = opto_tube(*v * g * gain);
                let wet = y - *x1 + dc_pole * *y1;
                *x1 = y;
                *y1 = if wet.abs() < 1e-20 { 0.0 } else { wet };
                *v += mix * (wet - *v);
            }
        }
        for v in self.z.iter_mut() {
            if !v.is_finite() || v.abs() < 1e-20 {
                *v = 0.0;
            }
        }
        if !self.env.is_finite() {
            (self.env, self.last) = (0.0, 1.0);
        }
        self.reduction = deepest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = crate::SAMPLE_RATE as f32;

    fn sine(amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * 330.0 * i as f32 / FS).sin())
            .collect()
    }

    fn run(s: OptoSettings, x: &[f32]) -> (Vec<f32>, OptoComp) {
        let mut c = OptoComp::default();
        c.set(&s);
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            c.process(a, b);
        }
        (l, c)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn the_tube_stage_is_clean_when_quiet_and_warm_when_loud() {
        assert_eq!(opto_tube(0.0), 0.0);
        assert!((opto_tube(0.001) - 0.001).abs() < 1e-6);
        // Loud: the two sides differ (even harmonics), by a little.
        let d = opto_tube(0.9) + opto_tube(-0.9);
        assert!(d > 0.03 && d < 0.1, "{d}");
        // At rest (no reduction, no gain) a quiet sine passes at its level.
        let (y, _) = run(OptoSettings::default(), &sine(0.05, 48_000));
        assert!((rms(&y[24_000..]) / rms(&sine(0.05, 24_000)) - 1.0).abs() < 0.01);
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = OptoSettings {
            reduction: 55.0,
            limit: true,
            emphasis: 0.3,
            ..Default::default()
        };
        assert_eq!(OptoSettings::from_floats(&s.to_floats()), s);
        let w = OptoSettings::from_floats(&[1.0, 500.0, -3.0, 0.0, 9.0]);
        assert_eq!((w.reduction, w.gain_db, w.limit, w.emphasis), (100.0, 0.0, false, 1.0));
        assert!(opto_threshold(100.0) < opto_threshold(0.0) - 40.0);
        assert!(opto_curve(-10.0, -20.0, true) < opto_curve(-10.0, -20.0, false));
        assert_eq!(opto_release_ms(6.0, 1.0), 60.0);
        assert!(opto_release_ms(1.0, 1.0) > opto_release_ms(1.0, 0.0));
    }

    #[test]
    fn peak_reduction_levels_the_sound() {
        let x = sine(0.5, 96_000);
        let (y, _) = run(OptoSettings::default(), &x);
        assert!((rms(&y[48_000..]) / rms(&x[48_000..]) - 1.0).abs() < 0.02);
        let (y, c) = run(
            OptoSettings {
                reduction: 80.0,
                ..Default::default()
            },
            &x,
        );
        assert!(c.reduction < -8.0, "{}", c.reduction);
        assert!(rms(&y[48_000..]) < 0.4 * rms(&x[48_000..]));
        // Limit holds harder than Compress.
        let (lim, _) = run(
            OptoSettings {
                reduction: 80.0,
                limit: true,
                ..Default::default()
            },
            &x,
        );
        assert!(rms(&lim[48_000..]) < rms(&y[48_000..]));
        // The makeup brings it back up.
        let (up, _) = run(
            OptoSettings {
                reduction: 80.0,
                gain_db: 12.0,
                ..Default::default()
            },
            &x,
        );
        assert!(rms(&up[48_000..]) > 3.0 * rms(&y[48_000..]));
    }

    #[test]
    fn the_release_is_fast_then_slow_and_remembers() {
        // After loud material stops, the first part comes back within ~0.2 s; after a long
        // stretch of work the rest takes longer than after a short one.
        let after = |loud: usize| {
            let mut x = sine(0.7, loud);
            x.extend(sine(0.05, 96_000));
            let (y, _) = run(
                OptoSettings {
                    reduction: 90.0,
                    ..Default::default()
                },
                &x,
            );
            let at = |ms: usize| rms(&y[loud + ms * 48..loud + ms * 48 + 960]) / 0.05;
            (at(200), at(1000))
        };
        let (short_200, short_1000) = after(9600);
        let (long_200, long_1000) = after(192_000);
        assert!(short_1000 > short_200 * 0.99);
        assert!(long_1000 < short_1000, "{long_1000} {short_1000}");
        assert!(long_200 > 0.0);
    }
}
