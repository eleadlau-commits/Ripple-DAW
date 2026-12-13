//! Bus Compressor: a clean feed-forward compressor for gluing a mix or a group together, of
//! Ripple's own design (no particular console's centre section is modelled). Stepped controls,
//! as on hardware: ratio 2, 4 or 10; attack 0.1 to 30 ms; release 0.1 to 1.2 s or Auto, a
//! program-dependent release that lets a single hit go quickly but holds back after sustained
//! compression so the mix does not pump. A high pass on the detector keeps the low end from
//! driving it, makeup gain brings the level back, and a dry/wet mix gives parallel
//! compression in one device.
//!
//! Sources (published; no code copied):
//! * the soft-knee static curve and the smoothing in the dB domain: D. Giannoulis,
//!   M. Massberg and J. D. Reiss, "Digital dynamic range compressor design: a tutorial and
//!   analysis", JAES 60(6), 2012;
//! * Auto release as two release paths, fast and slow, the deeper one ruling: the same paper's
//!   §3.4 ("smooth, program-dependent release") and J. D. Reiss and A. P. McPherson, *Audio
//!   Effects*, ch. 6;
//! * the detector's high pass is R. Bristow-Johnson's cookbook Butterworth high pass.
//!
//! Nothing is allocated.

use ripple_device_sdk::{Check, Field, Manifest, Saved, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, fast_db, fast_gain, gain_reduction, Coefs};
use ripple_dsp::smooth::coef_ms_at;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/bus-comp.js` has the same). Never
/// change it.
pub const CODE: u16 = 126;
pub const FLOATS: usize = BUS_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/busComp.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 126,
    key: "busComp",
    name: "Bus Compressor",
    role: crate::chain::Role::Audio,
    about: "A clean compressor for gluing a mix or a group together. Ratio is 2, 4 or 10, attack 0.1 to 30 ms, and release 0.1 to 1.2 s or Auto. A high pass keeps the low end from pumping it, and Dry/Wet blends in the uncompressed sound.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("threshold", "Bus threshold", -40.0, 0.0, -10.0, "dB")
            .param("Bus threshold"),
        Field::choice("ratio", "Ratio", &["2", "4", "10"], 0).saved(Saved::NumericChoice),
        Field::choice("attack", "Attack", &["0.1", "0.3", "1", "3", "10", "30"], 3).saved(Saved::NumericChoice),
        Field::choice("release", "Release", &["0.1", "0.3", "0.6", "1.2", "auto"], 4).saved(Saved::NumericChoice),
        Field::linear("makeup", "Bus makeup", 0.0, 24.0, 0.0, "dB")
            .param("Bus makeup"),
        Field::log("scHpf", "Bus SC high pass", 20.0, 500.0, 20.0, "Hz")
            .param("Bus SC high pass"),
        Field::linear("mix", "Bus dry/wet", 0.0, 1.0, 1.0, "%")
            .param("Bus dry/wet"),
    ],
    presets: &[
        ("Mix Glue", &[("threshold", Value::Num(-18.0)), ("ratio", Value::Num(2.0)), ("attack", Value::Num(10.0)), ("release", Value::Name("auto")), ("makeup", Value::Num(2.0))]),
        ("Drum Bus Snap", &[("threshold", Value::Num(-22.0)), ("ratio", Value::Num(4.0)), ("attack", Value::Num(3.0)), ("release", Value::Num(0.1)), ("makeup", Value::Num(4.0)), ("scHpf", Value::Num(90.0))]),
        ("Gentle Master", &[("threshold", Value::Num(-12.0)), ("ratio", Value::Num(2.0)), ("attack", Value::Num(30.0)), ("release", Value::Name("auto")), ("makeup", Value::Num(1.0)), ("scHpf", Value::Num(60.0))]),
        ("Pumping", &[("threshold", Value::Num(-30.0)), ("ratio", Value::Num(10.0)), ("attack", Value::Num(0.1)), ("release", Value::Num(0.3)), ("makeup", Value::Num(8.0))]),
        ("Parallel Squash", &[("threshold", Value::Num(-35.0)), ("ratio", Value::Num(10.0)), ("attack", Value::Num(1.0)), ("release", Value::Num(0.1)), ("makeup", Value::Num(10.0)), ("mix", Value::Num(0.35))]),
    ],
    check: Check {
        card: "bus-comp",
        heard: &[("threshold", Value::Num(-40.0)), ("ratio", Value::Num(10.0)), ("attack", Value::Num(0.1))],
    },
    round_trip: Some(|v| BusSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "busComp", FLOATS, Role::Audio, |m| {
    Box::new(BusUnit(BusComp::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Bus Compressor (4:1, auto release, detector high pass)", || {
    BusSettings {
        threshold_db: -24.0,
        ratio: 1,
        release: AUTO,
        sc_hpf: 120.0,
        makeup_db: 4.0,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct BusUnit(BusComp);

impl Unit for BusUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&BusSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn reduction(&self) -> f32 {
        self.0.reduction
    }
}

// ---- Settings ----

pub const BUS_FLOATS: usize = 8;
pub const RATIOS: [f32; 3] = [2.0, 4.0, 10.0];
pub const ATTACKS_MS: [f32; 6] = [0.1, 0.3, 1.0, 3.0, 10.0, 30.0];
/// The releases, ms; the last step ([`AUTO`]) is Auto.
pub const RELEASES_MS: [f32; 4] = [100.0, 300.0, 600.0, 1200.0];
pub const AUTO: usize = RELEASES_MS.len();

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BusSettings {
    pub on: bool,
    /// -40..0 dB.
    pub threshold_db: f32,
    /// Indices into [`RATIOS`], [`ATTACKS_MS`], and [`RELEASES_MS`] or [`AUTO`].
    pub ratio: usize,
    pub attack: usize,
    pub release: usize,
    /// 0..24 dB.
    pub makeup_db: f32,
    /// The detector's high pass, Hz (20..500; 20 is off).
    pub sc_hpf: f32,
    /// Dry 0 .. wet 1.
    pub mix: f32,
}

impl Default for BusSettings {
    fn default() -> Self {
        Self {
            on: true,
            threshold_db: -10.0,
            ratio: 0,
            attack: 3,
            release: AUTO,
            makeup_db: 0.0,
            sc_hpf: 20.0,
            mix: 1.0,
        }
    }
}

impl BusSettings {
    /// on, threshold, ratio, attack, release (indices), makeup, detector high pass, mix.
    pub fn to_floats(&self) -> [f32; BUS_FLOATS] {
        [
            self.on as u32 as f32,
            self.threshold_db,
            self.ratio as f32,
            self.attack as f32,
            self.release as f32,
            self.makeup_db,
            self.sc_hpf,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let pick = |i: usize, n: usize| (at(i).round().max(0.0) as usize).min(n - 1);
        Self {
            on: at(0) >= 0.5,
            threshold_db: at(1).clamp(-40.0, 0.0),
            ratio: pick(2, RATIOS.len()),
            attack: pick(3, ATTACKS_MS.len()),
            release: pick(4, RELEASES_MS.len() + 1),
            makeup_db: at(5).clamp(0.0, 24.0),
            sc_hpf: at(6).clamp(20.0, 500.0),
            mix: at(7).clamp(0.0, 1.0),
        }
    }
}

// ---- Pure arithmetic ----

/// The gain change, dB, for a detected level (a 6 dB soft knee).
pub fn bus_curve(x_db: f32, threshold: f32, ratio: usize) -> f32 {
    gain_reduction(x_db, threshold, RATIOS[ratio.min(RATIOS.len() - 1)], 6.0)
}

/// Auto release: the fast path (150 ms) and the slow one (attacking over 0.4 s, releasing over
/// 2 s), the deeper ruling, so one hit recovers quickly and a long stretch slowly. One step of
/// both toward `target` (dB); returns the gain change in use.
#[inline]
pub fn auto_release(paths: &mut [f32; 2], target: f32, att: f32, coefs: &[f32; 3]) -> f32 {
    let [fast_rel, slow_att, slow_rel] = *coefs;
    let [f, s] = paths;
    *f = target + if target < *f { att } else { fast_rel } * (*f - target);
    *s = target + if target < *s { slow_att } else { slow_rel } * (*s - target);
    f.min(*s)
}

// ---- The DSP ----

#[derive(Debug, Clone)]
pub struct BusComp {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: BusSettings,
    makeup: f32,
    att: f32,
    rel: f32,
    auto: [f32; 3],
    hp: Coefs,
    z: [[f32; 2]; 2],
    /// The gain change in use (and the Auto paths), dB.
    env: f32,
    paths: [f32; 2],
    pub reduction: f32,
}

impl Default for BusComp {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: Default::default(),
            makeup: Default::default(),
            att: Default::default(),
            rel: Default::default(),
            auto: Default::default(),
            hp: Coefs::IDENTITY,
            z: Default::default(),
            env: Default::default(),
            paths: Default::default(),
            reduction: Default::default(),
        }
    }
}

impl BusComp {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    pub fn set(&mut self, s: &BusSettings) {
        self.s = *s;
        self.makeup = db_to_gain(s.makeup_db);
        let fs = self.fs;
        self.att = coef_ms_at(ATTACKS_MS[s.attack], fs);
        self.rel = coef_ms_at(RELEASES_MS[s.release.min(RELEASES_MS.len() - 1)], fs);
        self.auto = [
            coef_ms_at(150.0, fs),
            coef_ms_at(400.0, fs),
            coef_ms_at(2000.0, fs),
        ];
        self.hp = if s.sc_hpf > 20.5 {
            Coefs::high_pass_at(s.sc_hpf, fs as f64)
        } else {
            Coefs::IDENTITY
        };
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            (self.env, self.paths, self.reduction) = (0.0, [0.0; 2], 0.0);
            return;
        }
        let s = self.s;
        let (att, rel, auto, c, makeup) = (self.att, self.rel, self.auto, self.hp, self.makeup);
        let mut deepest = 0.0f32;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mut det = 0.0f32;
            for (x, z) in [*l, *r].into_iter().zip(self.z.iter_mut()) {
                let y = c.b0 * x + z[0];
                z[0] = c.b1 * x - c.a1 * y + z[1];
                z[1] = c.b2 * x - c.a2 * y;
                det = det.max(y.abs());
            }
            let target = bus_curve(fast_db(det), s.threshold_db, s.ratio);
            self.env = if s.release == AUTO {
                auto_release(&mut self.paths, target, att, &auto)
            } else {
                target + if target < self.env { att } else { rel } * (self.env - target)
            };
            deepest = deepest.min(self.env);
            let g = fast_gain(self.env) * makeup;
            *l += s.mix * (*l * g - *l);
            *r += s.mix * (*r * g - *r);
        }
        for v in self.z.iter_mut().flatten() {
            if !v.is_finite() || v.abs() < 1e-20 {
                *v = 0.0;
            }
        }
        if !self.env.is_finite() {
            (self.env, self.paths) = (0.0, [0.0; 2]);
        }
        self.reduction = deepest;
    }
}

#[cfg(test)]
use crate::fx::coef_ms;

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = crate::SAMPLE_RATE as f32;

    fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect()
    }

    fn run(s: BusSettings, x: &[f32]) -> (Vec<f32>, BusComp) {
        let mut c = BusComp::default();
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
        let s = BusSettings {
            ratio: 2,
            attack: 0,
            release: 1,
            sc_hpf: 150.0,
            ..Default::default()
        };
        assert_eq!(BusSettings::from_floats(&s.to_floats()), s);
        let w = BusSettings::from_floats(&[1.0, 9.0, 7.0, -2.0, 99.0, f32::NAN, 1.0]);
        assert_eq!((w.threshold_db, w.ratio, w.attack, w.release), (0.0, 2, 0, AUTO));
        assert_eq!(w.sc_hpf, 20.0);
        assert!(bus_curve(0.0, -20.0, 2) < bus_curve(0.0, -20.0, 0));
    }

    #[test]
    fn it_compresses_over_the_threshold_by_its_ratio() {
        let x = sine(440.0, 0.5, 48_000);
        let (y, c) = run(
            BusSettings {
                threshold_db: -30.0,
                ratio: 1,
                release: 1,
                ..Default::default()
            },
            &x,
        );
        assert!(c.reduction < -10.0);
        // A peak near -6 dB, 24 dB over: about 18 dB down at 4:1, give or take the ripple.
        let down = crate::fx::gain_to_db(rms(&y[24_000..]) / rms(&x[24_000..]));
        assert!((down + 18.0).abs() < 3.0, "{down}");
        let (dry, _) = run(
            BusSettings {
                threshold_db: -30.0,
                mix: 0.0,
                ..Default::default()
            },
            &x,
        );
        assert_eq!(dry, x);
    }

    #[test]
    fn the_detectors_high_pass_lets_the_lows_through() {
        let x = sine(50.0, 0.5, 48_000);
        let s = BusSettings {
            threshold_db: -20.0,
            ratio: 2,
            ..Default::default()
        };
        let (plain, _) = run(s, &x);
        let (filtered, _) = run(BusSettings { sc_hpf: 300.0, ..s }, &x);
        assert!(rms(&filtered[24_000..]) > 2.0 * rms(&plain[24_000..]));
    }

    #[test]
    fn auto_release_lets_a_hit_go_fast_and_a_long_push_slowly() {
        let mut p = [0.0f32; 2];
        let coefs = [coef_ms(150.0), coef_ms(400.0), coef_ms(2000.0)];
        let att = coef_ms(1.0);
        // A short burst of -10 dB, then nothing: back near 0 within half a second.
        for _ in 0..480 {
            auto_release(&mut p, -10.0, att, &coefs);
        }
        let mut g = 0.0;
        for _ in 0..24_000 {
            g = auto_release(&mut p, 0.0, att, &coefs);
        }
        assert!(g > -1.0, "{g}");
        // Two seconds of it: still held after half a second.
        let mut p = [0.0f32; 2];
        for _ in 0..96_000 {
            auto_release(&mut p, -10.0, att, &coefs);
        }
        for _ in 0..24_000 {
            g = auto_release(&mut p, 0.0, att, &coefs);
        }
        assert!(g < -4.0, "{g}");
    }
}
