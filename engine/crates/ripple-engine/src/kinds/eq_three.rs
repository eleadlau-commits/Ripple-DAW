//! EQ Three: a DJ-style three-band EQ. The sound is split at two crossovers into low, mid and
//! high bands by Linkwitz-Riley filters (24 or 48 dB per octave); each band has a gain from
//! off (a kill) up to +6 dB and a switch, and the bands are summed again. With every gain at
//! 0 dB the sum is flat (an allpass: the low band goes through the high crossover's allpass so
//! it stays in phase with the other two).
//!
//! Sources (published; no code copied):
//! * the crossovers are Linkwitz-Riley: a Butterworth low pass or high pass applied twice
//!   (S. H. Linkwitz, "Active crossover networks for noncoincident drivers", JAES 24(1), 1976);
//!   fourth order (24 dB) is two second-order Butterworth sections, eighth order (48 dB) two
//!   fourth-order Butterworth filters (sections at Q 0.5412 and 1.3066);
//! * the allpass that keeps the low band in phase with the mid and high bands' sum is what the
//!   higher crossover's two halves sum to (D. Self, *The Design of Active Crossovers*, Focal
//!   Press 2011, ch. 4);
//! * each section is R. Bristow-Johnson's cookbook biquad ("Audio EQ Cookbook").
//!
//! Nothing is allocated: the sections and the bands' block buffers live in the device.

use ripple_device_sdk::{Check, Field, Manifest, Saved, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/eq-three.js` has the same). Never change
/// it.
pub const CODE: u16 = 88;
pub const FLOATS: usize = EQ_THREE_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/eqThree.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 88,
    key: "eqThree",
    name: "EQ Three",
    role: crate::chain::Role::Audio,
    about: "A DJ-style EQ with three bands: low, mid and high. Each band goes from fully off (a kill) to +6 dB and has its own switch. The crossovers set where the bands meet, at 24 or 48 dB per octave.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("low", "Low", -70.0, 6.0, 0.0, "dB")
            .param("EQ Three low"),
        Field::linear("mid", "Mid", -70.0, 6.0, 0.0, "dB")
            .param("EQ Three mid"),
        Field::linear("high", "High", -70.0, 6.0, 0.0, "dB")
            .param("EQ Three high"),
        Field::log("freqLow", "Low freq", 50.0, 5000.0, 250.0, "Hz")
            .param("EQ Three low freq"),
        Field::log("freqHigh", "High freq", 200.0, 18000.0, 2500.0, "Hz")
            .param("EQ Three high freq"),
        Field::flag("lowOn", "Low On", true),
        Field::flag("midOn", "Mid On", true),
        Field::flag("highOn", "High On", true),
        Field::choice("slope", "Slope", &["24", "48"], 0).saved(Saved::TextChoice),
    ],
    presets: &[
        ("Kill Lows", &[("low", Value::Num(-70.0)), ("slope", Value::Name("48"))]),
        ("Kill Mids", &[("mid", Value::Num(-70.0))]),
        ("Kill Highs", &[("high", Value::Num(-70.0))]),
        ("Bass Only", &[("mid", Value::Num(-70.0)), ("high", Value::Num(-70.0)), ("slope", Value::Name("48"))]),
        ("Warm Lift", &[("low", Value::Num(3.0)), ("high", Value::Num(-2.0))]),
    ],
    check: Check {
        card: "eq-three",
        heard: &[("low", Value::Num(-70.0)), ("mid", Value::Num(-70.0))],
    },
    round_trip: Some(|v| EqThreeSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "eqThree", FLOATS, Role::Audio, |m| {
    Box::new(EqThreeUnit(EqThree::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("EQ Three (48 dB, mids killed)", || {
    EqThreeSettings {
        slope48: true,
        mid_db: KILL_DB,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct EqThreeUnit(EqThree);

impl Unit for EqThreeUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&EqThreeSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

// ---- Settings ----

pub const EQ_THREE_FLOATS: usize = 10;
/// A gain at or below this is off (minus infinity).
pub const KILL_DB: f32 = -70.0;
/// The standard rate, for the curves the card and the tests draw.
const FS: f32 = crate::SAMPLE_RATE as f32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqThreeSettings {
    pub on: bool,
    /// Each band's gain, dB (KILL_DB..6; KILL_DB is off).
    pub low_db: f32,
    pub mid_db: f32,
    pub high_db: f32,
    /// The crossovers, Hz: low/mid (50..5000) and mid/high (200..18000).
    pub freq_low: f32,
    pub freq_high: f32,
    /// Each band's switch (off: killed).
    pub low_on: bool,
    pub mid_on: bool,
    pub high_on: bool,
    /// 48 dB per octave (else 24).
    pub slope48: bool,
}

impl Default for EqThreeSettings {
    fn default() -> Self {
        Self {
            on: true,
            low_db: 0.0,
            mid_db: 0.0,
            high_db: 0.0,
            freq_low: 250.0,
            freq_high: 2500.0,
            low_on: true,
            mid_on: true,
            high_on: true,
            slope48: false,
        }
    }
}

impl EqThreeSettings {
    /// on, low, mid, high (dB), low freq, high freq (Hz), low on, mid on, high on, 48 dB.
    pub fn to_floats(&self) -> [f32; EQ_THREE_FLOATS] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            self.low_db,
            self.mid_db,
            self.high_db,
            self.freq_low,
            self.freq_high,
            b(self.low_on),
            b(self.mid_on),
            b(self.high_on),
            b(self.slope48),
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let gain = |i: usize| at(i).clamp(KILL_DB, 6.0);
        Self {
            on: at(0) >= 0.5,
            low_db: gain(1),
            mid_db: gain(2),
            high_db: gain(3),
            freq_low: at(4).clamp(50.0, 5000.0),
            freq_high: at(5).clamp(200.0, 18_000.0),
            low_on: at(6) >= 0.5,
            mid_on: at(7) >= 0.5,
            high_on: at(8) >= 0.5,
            slope48: at(9) >= 0.5,
        }
    }
}

// ---- Pure arithmetic ----

/// A band's gain: 0 when killed or switched off.
pub fn band_gain(db: f32, on: bool) -> f32 {
    if !on || db <= KILL_DB {
        0.0
    } else {
        db_to_gain(db)
    }
}

/// The Q of each second-order section of a Butterworth filter of `order` (2 or 4).
pub fn butterworth_qs(order: usize) -> &'static [f32] {
    if order >= 4 {
        &[0.541_196_1, 1.306_563]
    } else {
        &[std::f32::consts::FRAC_1_SQRT_2]
    }
}

fn w(freq: f32, fs: f64) -> (f64, f64) {
    let f = (freq as f64).clamp(10.0, fs * 0.49);
    let w = std::f64::consts::TAU * f / fs;
    (w.cos(), w.sin())
}

fn norm(b: [f64; 3], a: [f64; 3]) -> Coefs {
    Coefs {
        b0: (b[0] / a[0]) as f32,
        b1: (b[1] / a[0]) as f32,
        b2: (b[2] / a[0]) as f32,
        a1: (a[1] / a[0]) as f32,
        a2: (a[2] / a[0]) as f32,
    }
}

/// A second-order low pass at `freq` with `q` (cookbook).
pub fn low_pass(freq: f32, q: f32) -> Coefs {
    low_pass_at(freq, q, FS as f64)
}

/// [`low_pass`] at sample rate `fs`.
pub fn low_pass_at(freq: f32, q: f32, fs: f64) -> Coefs {
    let (c, s) = w(freq, fs);
    let al = s / (2.0 * q as f64);
    norm(
        [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
        [1.0 + al, -2.0 * c, 1.0 - al],
    )
}

/// A second-order high pass at `freq` with `q` (cookbook).
pub fn high_pass(freq: f32, q: f32) -> Coefs {
    high_pass_at(freq, q, FS as f64)
}

/// [`high_pass`] at sample rate `fs`.
pub fn high_pass_at(freq: f32, q: f32, fs: f64) -> Coefs {
    let (c, s) = w(freq, fs);
    let al = s / (2.0 * q as f64);
    norm(
        [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
        [1.0 + al, -2.0 * c, 1.0 - al],
    )
}

/// A second-order allpass at `freq` with `q` (cookbook).
pub fn all_pass(freq: f32, q: f32) -> Coefs {
    all_pass_at(freq, q, FS as f64)
}

/// [`all_pass`] at sample rate `fs`.
pub fn all_pass_at(freq: f32, q: f32, fs: f64) -> Coefs {
    let (c, s) = w(freq, fs);
    let al = s / (2.0 * q as f64);
    norm(
        [1.0 - al, -2.0 * c, 1.0 + al],
        [1.0 + al, -2.0 * c, 1.0 - al],
    )
}

/// The three bands' responses at `freq` (each a complex number), for tests and the card: what
/// the low, mid and high bands pass with every gain at 0 dB.
pub fn bands_at(s: &EqThreeSettings, freq: f32) -> [(f64, f64); 3] {
    let order = if s.slope48 { 4 } else { 2 };
    let resp = |c: &Coefs| -> (f64, f64) {
        let wv = std::f64::consts::TAU * freq as f64 / FS as f64;
        let (c1, s1, c2, s2) = (wv.cos(), -wv.sin(), (2.0 * wv).cos(), -(2.0 * wv).sin());
        let nr = c.b0 as f64 + c.b1 as f64 * c1 + c.b2 as f64 * c2;
        let ni = c.b1 as f64 * s1 + c.b2 as f64 * s2;
        let dr = 1.0 + c.a1 as f64 * c1 + c.a2 as f64 * c2;
        let di = c.a1 as f64 * s1 + c.a2 as f64 * s2;
        let d = dr * dr + di * di;
        ((nr * dr + ni * di) / d, (ni * dr - nr * di) / d)
    };
    let mul = |a: (f64, f64), b: (f64, f64)| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    let (f1, f2) = crossovers(s);
    let mut low = (1.0, 0.0);
    let mut rest = (1.0, 0.0);
    let mut mid = (1.0, 0.0);
    let mut high = (1.0, 0.0);
    for &q in butterworth_qs(order) {
        for _ in 0..2 {
            low = mul(low, resp(&low_pass(f1, q)));
            rest = mul(rest, resp(&high_pass(f1, q)));
            mid = mul(mid, resp(&low_pass(f2, q)));
            high = mul(high, resp(&high_pass(f2, q)));
        }
        low = mul(low, resp(&all_pass(f2, q)));
    }
    [low, mul(rest, mid), mul(rest, high)]
}

/// The crossovers in use: the high one kept at least a little above the low one.
pub fn crossovers(s: &EqThreeSettings) -> (f32, f32) {
    (s.freq_low, s.freq_high.max(s.freq_low * 1.05))
}

// ---- The DSP ----

/// Sections of one band's filter: at most 2 Butterworth sections, each twice.
const MOST: usize = 4;
/// Frames run at a time (the bands' buffers live on the stack).
const CHUNK: usize = 64;

#[derive(Debug, Clone)]
pub struct EqThree {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: EqThreeSettings,
    /// The low band (low passes at the low crossover, then the high crossover's allpasses).
    low: [Biquad; MOST + 2],
    /// Above the low crossover.
    rest: [Biquad; MOST],
    /// The mid and high bands, from `rest`.
    mid: [Biquad; MOST],
    high: [Biquad; MOST],
    sections: usize,
    gains: [f32; 3],
    target: [f32; 3],
}

impl Default for EqThree {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: Default::default(),
            low: Default::default(),
            rest: Default::default(),
            mid: Default::default(),
            high: Default::default(),
            sections: Default::default(),
            gains: Default::default(),
            target: Default::default(),
        }
    }
}

impl EqThree {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    pub fn set(&mut self, s: &EqThreeSettings) {
        let order = if s.slope48 { 4 } else { 2 };
        let qs = butterworth_qs(order);
        let (f1, f2) = crossovers(s);
        let sections = 2 * qs.len();
        let fs = self.fs as f64;
        if sections != self.sections || s.slope48 != self.s.slope48 {
            // A new slope: the filters start afresh (it clicks once, as a switch may).
            *self = EqThree {
                fs: self.fs,
                gains: self.gains,
                ..Default::default()
            };
        }
        for (k, &q) in qs.iter().enumerate() {
            for j in 0..2 {
                let i = 2 * k + j;
                self.low[i].set(low_pass_at(f1, q, fs));
                self.rest[i].set(high_pass_at(f1, q, fs));
                self.mid[i].set(low_pass_at(f2, q, fs));
                self.high[i].set(high_pass_at(f2, q, fs));
            }
            self.low[sections + k].set(all_pass_at(f2, q, fs));
        }
        self.sections = sections;
        self.target = [
            band_gain(s.low_db, s.low_on),
            band_gain(s.mid_db, s.mid_on),
            band_gain(s.high_db, s.high_on),
        ];
        self.s = *s;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            self.gains = self.target;
            return;
        }
        let n = left.len().min(right.len());
        let ns = self.sections;
        let na = ns / 2;
        let (from, to) = (self.gains, self.target);
        let mut done = 0;
        while done < n {
            let m = (n - done).min(CHUNK);
            let (l, r) = (&mut left[done..done + m], &mut right[done..done + m]);
            let mut lo = [[0.0f32; CHUNK]; 2];
            let mut hi = [[0.0f32; CHUNK]; 2];
            let [lol, lor] = &mut lo;
            let [hil, hir] = &mut hi;
            let (lol, lor) = (&mut lol[..m], &mut lor[..m]);
            let (hil, hir) = (&mut hil[..m], &mut hir[..m]);
            lol.copy_from_slice(l);
            lor.copy_from_slice(r);
            Biquad::cascade(&mut self.low[..ns + na], lol, lor);
            // `l`, `r` become the part above the low crossover, then the mid band; `hi` the
            // high band.
            Biquad::cascade(&mut self.rest[..ns], l, r);
            hil.copy_from_slice(l);
            hir.copy_from_slice(r);
            Biquad::cascade(&mut self.mid[..ns], l, r);
            Biquad::cascade(&mut self.high[..ns], hil, hir);
            for i in 0..m {
                let t = (done + i + 1) as f32 / n as f32;
                let g = |b: usize| from[b] + (to[b] - from[b]) * t;
                let (gl, gm, gh) = (g(0), g(1), g(2));
                l[i] = gl * lol[i] + gm * l[i] + gh * hil[i];
                r[i] = gl * lor[i] + gm * r[i] + gh * hir[i];
            }
            done += m;
        }
        self.gains = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(s: EqThreeSettings, x: &[f32]) -> Vec<f32> {
        let mut e = EqThree::default();
        e.set(&s);
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(100).zip(r.chunks_mut(100)) {
            e.process(a, b);
        }
        assert!(l.iter().all(|v| v.is_finite()));
        l
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = EqThreeSettings {
            low_db: -12.0,
            slope48: true,
            mid_on: false,
            ..Default::default()
        };
        assert_eq!(EqThreeSettings::from_floats(&s.to_floats()), s);
        let w = EqThreeSettings::from_floats(&[1.0, -999.0, 99.0, f32::NAN, 1.0, 1e6]);
        assert_eq!(w.low_db, KILL_DB);
        assert_eq!(w.mid_db, 6.0);
        assert_eq!(w.high_db, 0.0);
        assert_eq!(w.freq_low, 50.0);
        assert_eq!(w.freq_high, 18_000.0);
        assert_eq!(band_gain(KILL_DB, true), 0.0);
        assert_eq!(band_gain(0.0, false), 0.0);
        assert!((band_gain(6.0, true) - 1.995).abs() < 0.01);
    }

    #[test]
    fn the_bands_sum_flat() {
        for slope48 in [false, true] {
            let s = EqThreeSettings {
                slope48,
                ..Default::default()
            };
            for f in [30.0, 100.0, 250.0, 700.0, 2500.0, 8000.0, 16_000.0] {
                let [a, b, c] = bands_at(&s, f);
                let sum = ((a.0 + b.0 + c.0).powi(2) + (a.1 + b.1 + c.1).powi(2)).sqrt();
                assert!((sum - 1.0).abs() < 1e-3, "{slope48} {f}: {sum}");
            }
        }
        // And in the time domain: a sine at each gain of 0 dB keeps its level.
        for f in [80.0, 1000.0, 9000.0] {
            let x = sine(f, 24_000);
            let y = run(EqThreeSettings::default(), &x);
            let g = rms(&y[8000..]) / rms(&x[8000..]);
            assert!((g - 1.0).abs() < 0.02, "{f} {g}");
        }
    }

    #[test]
    fn a_kill_takes_its_band_away() {
        for slope48 in [false, true] {
            let kill = |low_db, mid_db, high_db| EqThreeSettings {
                low_db,
                mid_db,
                high_db,
                slope48,
                ..Default::default()
            };
            let level = |s, f| {
                let x = sine(f, 24_000);
                crate::fx::gain_to_db(rms(&run(s, &x)[8000..]) / rms(&x[8000..]))
            };
            let deep = if slope48 { -40.0 } else { -25.0 };
            assert!(level(kill(KILL_DB, 0.0, 0.0), 60.0) < deep);
            assert!(level(kill(0.0, KILL_DB, 0.0), 790.0) < deep + 10.0);
            assert!(level(kill(0.0, 0.0, KILL_DB), 12_000.0) < deep);
            // The others stay.
            assert!(level(kill(KILL_DB, 0.0, 0.0), 8000.0).abs() < 0.5);
            assert!(level(kill(0.0, 0.0, 6.0), 12_000.0) > 5.5);
            // Switched off is the same as killed.
            let off = EqThreeSettings {
                low_on: false,
                slope48,
                ..Default::default()
            };
            assert!(level(off, 60.0) < deep);
        }
    }

    #[test]
    fn off_passes_the_sound_untouched() {
        let x = sine(440.0, 4800);
        let y = run(
            EqThreeSettings {
                on: false,
                low_db: KILL_DB,
                ..Default::default()
            },
            &x,
        );
        assert_eq!(x, y);
    }
}
