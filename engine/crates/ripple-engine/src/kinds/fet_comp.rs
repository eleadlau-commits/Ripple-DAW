//! FET Compressor: a fast, aggressive peak compressor of the field-effect-transistor kind, of
//! Ripple's own design (no particular unit is modelled). There is no threshold: the input gain
//! drives the sound into a fixed one, the output gain sets the level after. Attack runs from
//! 20 µs to 0.8 ms and release from 50 ms to 1.1 s, and the release slows the longer the
//! compressor has been working (program-dependent), so sustained material does not pump.
//! Ratios are 4, 8, 12 and 20, and Crush: a very steep curve that overshoots (pulls loud
//! peaks below the threshold) for the bright, breathing sound of an over-driven gain cell. The
//! gain cell adds a little odd-harmonic colour as it turns down, and a dry/wet mix blends the
//! untouched sound back in (parallel compression).
//!
//! Sources (published; no code copied):
//! * the static curve with a soft knee and the attack/release smoothing in the dB domain:
//!   D. Giannoulis, M. Massberg and J. D. Reiss, "Digital dynamic range compressor design: a
//!   tutorial and analysis", JAES 60(6), 2012;
//! * program-dependent release: J. D. Reiss and A. P. McPherson, *Audio Effects: Theory,
//!   Implementation and Application*, CRC Press 2014, ch. 6;
//! * the gain cell's colour is a small cubic soft clip (U. Zölzer (ed.), *DAFX*, 2nd ed.,
//!   ch. 4).
//!
//! Nothing is allocated.

use ripple_device_sdk::{Check, Field, Manifest, Saved, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, fast_db, fast_gain, gain_reduction};
use ripple_dsp::smooth::coef_ms_at;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/fet-comp.js` has the same). Never
/// change it.
pub const CODE: u16 = 124;
pub const FLOATS: usize = FET_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/fetComp.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 124,
    key: "fetComp",
    name: "FET Compressor",
    role: crate::chain::Role::Audio,
    about: "A fast, aggressive peak compressor. Input drives into a fixed threshold, and Output sets the level. Attack goes from 20 µs to 0.8 ms and release follows the music. Ratios run from 4 to 20, and Crush gives a steep curve that overshoots.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("input", "FET input", -24.0, 36.0, 0.0, "dB")
            .param("FET input"),
        Field::linear("output", "FET output", -24.0, 24.0, 0.0, "dB")
            .param("FET output"),
        Field::linear("attack", "FET attack", 0.0, 1.0, 0.3, "%")
            .param("FET attack"),
        Field::linear("release", "FET release", 0.0, 1.0, 0.4, "%")
            .param("FET release"),
        Field::choice("ratio", "Ratio", &["4", "8", "12", "20", "crush"], 0).saved(Saved::TextChoice),
        Field::linear("mix", "FET dry/wet", 0.0, 1.0, 1.0, "%")
            .param("FET dry/wet"),
    ],
    presets: &[
        ("Vocal Grab", &[("input", Value::Num(14.0)), ("output", Value::Num(-6.0)), ("attack", Value::Num(0.4)), ("release", Value::Num(0.35)), ("ratio", Value::Name("4"))]),
        ("Bass Even", &[("input", Value::Num(16.0)), ("output", Value::Num(-8.0)), ("attack", Value::Num(0.6)), ("release", Value::Num(0.5)), ("ratio", Value::Name("8"))]),
        ("Drum Room Crush", &[("input", Value::Num(26.0)), ("output", Value::Num(-12.0)), ("attack", Value::Num(0.1)), ("release", Value::Num(0.15)), ("ratio", Value::Name("crush"))]),
        ("Parallel Drums", &[("input", Value::Num(24.0)), ("output", Value::Num(-6.0)), ("attack", Value::Num(0.2)), ("release", Value::Num(0.3)), ("ratio", Value::Name("crush")), ("mix", Value::Num(0.4))]),
        ("Peak Catcher", &[("input", Value::Num(8.0)), ("attack", Value::Num(0.0)), ("release", Value::Num(0.5)), ("ratio", Value::Name("20"))]),
    ],
    check: Check {
        card: "fet-comp",
        heard: &[("input", Value::Num(30.0)), ("ratio", Value::Name("20"))],
    },
    round_trip: Some(|v| FetSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "fetComp", FLOATS, Role::Audio, |m| {
    Box::new(FetUnit(FetComp::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("FET Compressor (+18 dB in, 8:1, fast)", || {
    FetSettings {
        input_db: 18.0,
        ratio: 1,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct FetUnit(FetComp);

impl Unit for FetUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&FetSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn reduction(&self) -> f32 {
        self.0.reduction
    }
}

// ---- Settings ----

pub const FET_FLOATS: usize = 7;
/// The fixed threshold, dB.
pub const THRESHOLD_DB: f32 = -18.0;
/// The ratios (the last, Crush, overshoots).
pub const RATIOS: [f32; 5] = [4.0, 8.0, 12.0, 20.0, 30.0];
pub const CRUSH: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FetSettings {
    pub on: bool,
    /// Into the gain cell (-24..36 dB) and after it (-24..24 dB).
    pub input_db: f32,
    pub output_db: f32,
    /// 0 (20 µs) .. 1 (0.8 ms), and 0 (50 ms) .. 1 (1.1 s): log scales.
    pub attack: f32,
    pub release: f32,
    /// Index into [`RATIOS`].
    pub ratio: usize,
    /// Dry 0 .. wet 1.
    pub mix: f32,
}

impl Default for FetSettings {
    fn default() -> Self {
        Self {
            on: true,
            input_db: 0.0,
            output_db: 0.0,
            attack: 0.3,
            release: 0.4,
            ratio: 0,
            mix: 1.0,
        }
    }
}

impl FetSettings {
    /// on, input, output, attack, release, ratio (index), mix.
    pub fn to_floats(&self) -> [f32; FET_FLOATS] {
        [
            self.on as u32 as f32,
            self.input_db,
            self.output_db,
            self.attack,
            self.release,
            self.ratio as f32,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            input_db: at(1).clamp(-24.0, 36.0),
            output_db: at(2).clamp(-24.0, 24.0),
            attack: at(3).clamp(0.0, 1.0),
            release: at(4).clamp(0.0, 1.0),
            ratio: (at(5).round().max(0.0) as usize).min(RATIOS.len() - 1),
            mix: at(6).clamp(0.0, 1.0),
        }
    }
}

// ---- Pure arithmetic ----

/// The attack time, ms, for 0..1.
pub fn attack_ms(a: f32) -> f32 {
    0.02 * 40f32.powf(a.clamp(0.0, 1.0))
}

/// The release time, ms, for 0..1.
pub fn release_ms(r: f32) -> f32 {
    50.0 * 22f32.powf(r.clamp(0.0, 1.0))
}

/// The gain change, dB, for a level `x_db` going into the cell: the soft-knee curve at the
/// fixed threshold; Crush goes past it, pulling loud peaks a fifth further down.
pub fn fet_curve(x_db: f32, ratio: usize) -> f32 {
    let r = RATIOS[ratio.min(RATIOS.len() - 1)];
    let gr = gain_reduction(x_db, THRESHOLD_DB, r, 4.0);
    if ratio == CRUSH {
        1.2 * gr
    } else {
        gr
    }
}

/// The gain cell's colour: a cubic soft clip whose amount grows with the reduction (dB, 0 or
/// below), at most a few percent.
#[inline]
pub fn fet_colour(y: f32, gr_db: f32) -> f32 {
    let k = 0.04 * (-gr_db / 12.0).clamp(0.0, 1.0);
    let y = y.clamp(-1.5, 1.5);
    y - k * y * y * y
}

// ---- The DSP ----

#[derive(Debug, Clone)]
pub struct FetComp {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: FetSettings,
    input: f32,
    output: f32,
    att: f32,
    rel: f32,
    /// The gain change in use, dB (0 or below), and how long it has been working (0..1).
    env: f32,
    busy: f32,
    busy_coef: f32,
    /// The deepest reduction in the last block, dB.
    pub reduction: f32,
}

impl Default for FetComp {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: Default::default(),
            input: Default::default(),
            output: Default::default(),
            att: Default::default(),
            rel: Default::default(),
            env: Default::default(),
            busy: Default::default(),
            busy_coef: Default::default(),
            reduction: Default::default(),
        }
    }
}

impl FetComp {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    pub fn set(&mut self, s: &FetSettings) {
        self.s = *s;
        self.input = db_to_gain(s.input_db);
        self.output = db_to_gain(s.output_db);
        self.att = coef_ms_at(attack_ms(s.attack), self.fs);
        self.rel = coef_ms_at(release_ms(s.release), self.fs);
        self.busy_coef = coef_ms_at(400.0, self.fs);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            self.env = 0.0;
            self.reduction = 0.0;
            return;
        }
        let (input, output, mix, ratio) = (self.input, self.output, self.s.mix, self.s.ratio);
        let (att, rel, bc) = (self.att, self.rel, self.busy_coef);
        let mut deepest = 0.0f32;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (xl, xr) = (*l * input, *r * input);
            let target = fet_curve(fast_db(xl.abs().max(xr.abs())), ratio);
            // Working longer slows the release (up to three times).
            self.busy = target_follow(self.busy, (target < -2.0) as u32 as f32, bc);
            let c = if target < self.env {
                att
            } else {
                1.0 - (1.0 - rel) / (1.0 + 2.0 * self.busy)
            };
            self.env = target + c * (self.env - target);
            deepest = deepest.min(self.env);
            let g = fast_gain(self.env);
            let wl = fet_colour(xl * g, self.env) * output;
            let wr = fet_colour(xr * g, self.env) * output;
            *l += mix * (wl - *l);
            *r += mix * (wr - *r);
        }
        if !self.env.is_finite() {
            self.env = 0.0;
        }
        self.reduction = deepest;
    }
}

/// One step of a one-pole follower toward `x` with pole `c`.
#[inline]
fn target_follow(y: f32, x: f32, c: f32) -> f32 {
    x + c * (y - x)
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = crate::SAMPLE_RATE as f32;

    fn sine(amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * 220.0 * i as f32 / FS).sin())
            .collect()
    }

    fn run(s: FetSettings, x: &[f32]) -> (Vec<f32>, FetComp) {
        let mut c = FetComp::default();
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
    fn settings_round_trip_and_hold_to_range() {
        let s = FetSettings {
            ratio: 3,
            mix: 0.5,
            input_db: 12.0,
            ..Default::default()
        };
        assert_eq!(FetSettings::from_floats(&s.to_floats()), s);
        let w = FetSettings::from_floats(&[1.0, 99.0, -99.0, 2.0, f32::NAN, 9.0]);
        assert_eq!((w.input_db, w.output_db, w.attack, w.release), (36.0, -24.0, 1.0, 0.0));
        assert_eq!(w.ratio, CRUSH);
        assert!((attack_ms(0.0) - 0.02).abs() < 1e-6 && (attack_ms(1.0) - 0.8).abs() < 1e-3);
        assert!((release_ms(1.0) - 1100.0).abs() < 1.0);
    }

    #[test]
    fn the_curve_steepens_with_the_ratio_and_crush_overshoots() {
        assert_eq!(fet_curve(-40.0, 0), 0.0);
        let over = |k| fet_curve(THRESHOLD_DB + 20.0, k) + 20.0;
        assert!(over(0) > over(1) && over(1) > over(2) && over(2) > over(3));
        assert!(over(CRUSH) < 0.0, "{}", over(CRUSH));
        assert_eq!(fet_colour(0.5, 0.0), 0.5);
    }

    #[test]
    fn driving_harder_compresses_and_the_meter_shows_it() {
        let x = sine(0.5, 48_000);
        let (quiet, c) = run(FetSettings::default(), &sine(0.01, 48_000));
        assert!(c.reduction > -0.5);
        assert!((rms(&quiet[24_000..]) / (0.01 / 2f32.sqrt()) - 1.0).abs() < 0.02);
        let (y, c) = run(
            FetSettings {
                input_db: 24.0,
                ratio: 3,
                ..Default::default()
            },
            &x,
        );
        assert!(c.reduction < -15.0, "{}", c.reduction);
        // +24 dB in, but the level comes out within a few dB of the threshold.
        let out = crate::fx::gain_to_db(rms(&y[24_000..]));
        assert!(out < THRESHOLD_DB + 6.0, "{out}");
        // Dry is the input.
        let (dry, _) = run(
            FetSettings {
                input_db: 24.0,
                mix: 0.0,
                ..Default::default()
            },
            &x,
        );
        assert_eq!(dry, x);
    }

    #[test]
    fn the_release_slows_after_long_compression() {
        // Loud for a while, then quiet: how far the gain has come back 60 ms on.
        let back = |loud: usize| {
            let mut x = sine(0.6, loud);
            x.extend(sine(0.02, 4800));
            let (y, _) = run(
                FetSettings {
                    input_db: 18.0,
                    release: 0.2,
                    ..Default::default()
                },
                &x,
            );
            rms(&y[loud + 2400..loud + 3000])
        };
        assert!(back(2400) > back(48_000) * 1.2, "{} {}", back(2400), back(48_000));
    }
}
