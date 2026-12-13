//! Overdrive: a pedal-style distortion. The input goes through a band pass first (its centre
//! and width in octaves), so only the part of the sound that is meant to break up is driven;
//! then a diode-like soft clipper, a little asymmetric so it has some even harmonics; then a
//! tone control (a low pass from dark to open). Dynamics brings back the input's own rise and
//! fall that the clipping flattens (0: squashed flat as a pedal does at full drive; 1: the
//! output follows the input's level). Output and Dry/Wet follow.
//!
//! Sources (published; no code copied): the controls follow the "Overdrive" section of
//! Ableton's public Live 12 manual; the clipper is the static curve of a diode-pair clipper as
//! D. T. Yeh, J. S. Abel and J. O. Smith, "Simplified, physically-informed models of distortion
//! and overdrive guitar effects pedals", DAFx-07, sec. 3, approximate it (tanh, with an offset
//! for asymmetry); the filters are the state-variable filter of A. Simper ("Linear trapezoidal
//! integrated state variable filter", Cytomic 2013, [`crate::effects::Svf`]).
//!
//! Nothing is allocated.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::devices::fast_tanh;
use crate::effects::{svf_k, FilterKind, Svf, SvfCoefs};
use ripple_dsp::svf::svf_g_at;
use crate::fx::db_to_gain;
use crate::fx2::flush;
use ripple_dsp::smooth::one_pole_at;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/overdrive.js` has the same). Never
/// change it.
pub const CODE: u16 = 68;
pub const FLOATS: usize = OVERDRIVE_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/overdrive.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 68,
    key: "overdrive",
    name: "Overdrive",
    role: crate::chain::Role::Audio,
    about: "A pedal-style distortion. A band pass picks the part of the sound that breaks up (Freq and Width), and Drive pushes it into a soft clipper. Tone opens or darkens it, and Dynamics brings back the rise and fall of what you played.",
    fields: &[
        Field::flag("on", "On", true),
        Field::log("freq", "Freq", 50.0, 20000.0, 1000.0, "Hz")
            .param("Overdrive freq"),
        Field::linear("width", "Width", 0.5, 9.0, 6.0, "")
            .param("Overdrive width"),
        Field::linear("drive", "Drive", 0.0, 1.0, 0.5, "%")
            .param("Overdrive drive"),
        Field::linear("tone", "Tone", 0.0, 1.0, 0.5, "%")
            .param("Overdrive tone"),
        Field::linear("dynamics", "Dynamics", 0.0, 1.0, 0.5, "%")
            .param("Overdrive dynamics"),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, ""),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 1.0, "%")
            .param("Overdrive dry/wet"),
    ],
    presets: &[
        ("Screamer", &[("freq", Value::Num(900.0)), ("width", Value::Num(3.0)), ("drive", Value::Num(0.6)), ("tone", Value::Num(0.55)), ("dynamics", Value::Num(0.3))]),
        ("Bass Grit", &[("freq", Value::Num(300.0)), ("width", Value::Num(5.0)), ("drive", Value::Num(0.4)), ("tone", Value::Num(0.35)), ("mix", Value::Num(0.6))]),
        ("Fuzzy Lead", &[("drive", Value::Num(1.0)), ("dynamics", Value::Num(0.0)), ("tone", Value::Num(0.7)), ("output", Value::Num(-6.0))]),
        ("Edge of Breakup", &[("drive", Value::Num(0.25)), ("dynamics", Value::Num(0.9))]),
        ("Telephone Crunch", &[("freq", Value::Num(1800.0)), ("width", Value::Num(1.0)), ("drive", Value::Num(0.7))]),
    ],
    check: Check {
        card: "overdrive",
        heard: &[("drive", Value::Num(1.0)), ("output", Value::Num(-24.0))],
    },
    round_trip: Some(|v| OverdriveSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "overdrive", FLOATS, Role::Audio, |m| {
    Box::new(OverdriveUnit(Overdrive::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Overdrive (full drive, dynamics)", || {
    OverdriveSettings {
        drive: 1.0,
        dynamics: 0.6,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct OverdriveUnit(Overdrive);

impl Unit for OverdriveUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&OverdriveSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.s.on {
            2400
        } else {
            0
        }
    }
}

// ---- Settings ----

pub const OVERDRIVE_FLOATS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverdriveSettings {
    pub on: bool,
    /// The band pass's centre, Hz (50..20000).
    pub freq: f32,
    /// Its width, octaves (0.5..9).
    pub width: f32,
    /// 0..1 (0 to +46 dB into the clipper).
    pub drive: f32,
    /// 0 (dark) .. 1 (open).
    pub tone: f32,
    /// 0..1: how much of the input's own dynamics comes back.
    pub dynamics: f32,
    pub output_db: f32,
    pub mix: f32,
}

impl Default for OverdriveSettings {
    fn default() -> Self {
        Self {
            on: true,
            freq: 1000.0,
            width: 6.0,
            drive: 0.5,
            tone: 0.5,
            dynamics: 0.5,
            output_db: 0.0,
            mix: 1.0,
        }
    }
}

impl OverdriveSettings {
    /// on, freq (Hz), width (octaves), drive, tone, dynamics, output (dB), mix.
    pub fn to_floats(&self) -> [f32; OVERDRIVE_FLOATS] {
        [
            self.on as u32 as f32,
            self.freq,
            self.width,
            self.drive,
            self.tone,
            self.dynamics,
            self.output_db,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            freq: at(1).clamp(50.0, 20_000.0),
            width: at(2).clamp(0.5, 9.0),
            drive: at(3).clamp(0.0, 1.0),
            tone: at(4).clamp(0.0, 1.0),
            dynamics: at(5).clamp(0.0, 1.0),
            output_db: at(6).clamp(-36.0, 12.0),
            mix: at(7).clamp(0.0, 1.0),
        }
    }
}

// ---- Pure arithmetic ----

/// The band pass's edges, Hz: `width` octaves around `freq`, held inside the audible range.
pub fn band_edges(freq: f32, width: f32) -> (f32, f32) {
    let half = (0.5 * width).exp2();
    ((freq / half).clamp(20.0, 18_000.0), (freq * half).clamp(40.0, 20_000.0))
}

/// The gain into the clipper for a drive of 0..1 (0 to +46 dB).
pub fn drive_gain(drive: f32) -> f32 {
    db_to_gain(46.0 * drive.clamp(0.0, 1.0))
}

/// The level the make-up is matched at: a peak in the band of 0.3 (about -10 dBFS), where a
/// mix's parts sit.
pub const MAKEUP_REF: f32 = 0.3;

/// The make-up gain after the clipper for a drive of 0..1: what brings a peak of
/// [`MAKEUP_REF`] back out at its own level, so Output 0 dB is about as loud as the dry sound at
/// any drive (M22 referee bug 4: dividing by the square root of the drive's gain left the
/// default 8.5 dB down). About 1 at drive 0; the clipped top's at full drive.
pub fn makeup_gain(drive: f32) -> f32 {
    MAKEUP_REF / clip(drive_gain(drive) * MAKEUP_REF)
}

/// The tone's low pass, Hz: 800 Hz dark to 18 kHz open, evenly in octaves.
pub fn tone_hz(tone: f32) -> f32 {
    800.0 * (22.5f32).powf(tone.clamp(0.0, 1.0))
}

/// The clipper: a diode pair's soft knee, a little asymmetric (its offset taken away, so
/// silence stays silent).
#[inline]
pub fn clip(x: f32) -> f32 {
    const OFF: f32 = 0.12;
    fast_tanh(x + OFF) - fast_tanh(OFF)
}

// ---- The DSP ----

#[derive(Debug, Clone)]
pub struct Overdrive {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: OverdriveSettings,
    hp: SvfCoefs,
    lp: SvfCoefs,
    tone: SvfCoefs,
    f: [[Svf; 3]; 2],
    drive: f32,
    out: f32,
    /// Followers of the level before and after the clipper (for Dynamics).
    env_in: f32,
    env_out: f32,
    env: f32,
    dc: [[f32; 2]; 2],
}

impl Default for Overdrive {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Overdrive {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let id = SvfCoefs::new(svf_g_at(1000.0, fs), 1.4);
        let mut o = Self {
            fs,
            s: OverdriveSettings::default(),
            hp: id,
            lp: id,
            tone: id,
            f: [[Svf::default(); 3]; 2],
            drive: 1.0,
            out: 1.0,
            env_in: 0.0,
            env_out: 0.0,
            env: one_pole_at(20.0, fs),
            dc: [[0.0; 2]; 2],
        };
        o.set(&OverdriveSettings::default());
        o
    }

    pub fn set(&mut self, s: &OverdriveSettings) {
        self.s = *s;
        let (lo, hi) = band_edges(s.freq, s.width);
        let k = svf_k(0.3);
        let fs = self.fs;
        self.hp = SvfCoefs::new(svf_g_at(lo, fs), k);
        self.lp = SvfCoefs::new(svf_g_at(hi, fs), k);
        self.tone = SvfCoefs::new(svf_g_at(tone_hz(s.tone), fs), k);
        self.drive = drive_gain(s.drive);
        // What the drive adds is made up for (level-matched; makeup_gain).
        self.out = db_to_gain(s.output_db) * makeup_gain(s.drive);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let a = self.env;
        // The DC blocker after the clipper (about 5 Hz).
        let dc_pole = ripple_dsp::smooth::rescale_pole(0.9993, self.fs);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mut y = [0.0f32; 2];
            for (c, v) in [*l, *r].into_iter().enumerate() {
                let f = &mut self.f[c];
                let high = f[0].tick(&self.hp, FilterKind::HighPass, v);
                let band = f[1].tick(&self.lp, FilterKind::LowPass, high);
                y[c] = clip(band * self.drive);
            }
            // Dynamics: the input's level against the clipped level, brought back in part.
            let lin = 0.5 * (l.abs() + r.abs());
            let lout = 0.5 * (y[0].abs() + y[1].abs()) * self.out;
            self.env_in += a * (lin - self.env_in);
            self.env_out += a * (lout - self.env_out);
            let back = if s.dynamics > 0.0 && self.env_out > 1e-6 {
                ((self.env_in / self.env_out).clamp(0.05, 4.0)).powf(s.dynamics)
            } else {
                1.0
            };
            for (c, v) in [&mut *l, &mut *r].into_iter().enumerate() {
                let dry = *v;
                // DC blocker: the clipper's asymmetry leaves an offset.
                let [x1, y1] = &mut self.dc[c];
                let o = y[c] - *x1 + dc_pole * *y1;
                *x1 = y[c];
                *y1 = o;
                let wet = self.f[c][2].tick(&self.tone, FilterKind::LowPass, o) * self.out * back;
                *v = dry + s.mix * (wet - dry);
            }
        }
        flush(&mut self.env_in);
        flush(&mut self.env_out);
        for v in self.dc.iter_mut().flatten() {
            flush(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = crate::SAMPLE_RATE as f32;

    fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect()
    }

    fn level_at(x: &[f32], f: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let p = std::f64::consts::TAU * f as f64 * i as f64 / FS as f64;
            re += v as f64 * p.cos();
            im += v as f64 * p.sin();
        }
        ((re * re + im * im).sqrt() / x.len() as f64) as f32
    }

    fn run(s: OverdriveSettings, x: &[f32]) -> Vec<f32> {
        let mut o = Overdrive::default();
        o.set(&s);
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            o.process(a, b);
        }
        assert!(l.iter().all(|v| v.is_finite()));
        l
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = OverdriveSettings {
            freq: 400.0,
            drive: 0.8,
            ..Default::default()
        };
        assert_eq!(OverdriveSettings::from_floats(&s.to_floats()), s);
        let w = OverdriveSettings::from_floats(&[1.0, 1e6, 0.0, 9.0, f32::NAN]);
        assert_eq!((w.freq, w.width, w.drive, w.tone), (20_000.0, 0.5, 1.0, 0.0));
        let (lo, hi) = band_edges(1000.0, 2.0);
        assert!((lo - 500.0).abs() < 0.1 && (hi - 2000.0).abs() < 0.1);
        assert!((tone_hz(1.0) - 18_000.0).abs() < 1.0);
        assert_eq!(clip(0.0), 0.0);
    }

    #[test]
    fn drive_adds_harmonics_and_the_band_shapes_what_breaks_up() {
        let x = sine(300.0, 0.3, 24_000);
        let h3 = |s| level_at(&run(s, &x)[6000..], 900.0);
        let soft = OverdriveSettings { drive: 0.0, tone: 1.0, ..Default::default() };
        let hard = OverdriveSettings { drive: 1.0, tone: 1.0, ..Default::default() };
        let (a, b) = (h3(hard), h3(soft));
        assert!(a > 4.0 * b.max(1e-6), "{a} {b}");
        // A narrow band far above the tone lets little of it through (Dynamics, which brings
        // the input's level back, off).
        let flat = OverdriveSettings { dynamics: 0.0, ..hard };
        let narrow = OverdriveSettings { freq: 6000.0, width: 0.5, ..flat };
        assert!(level_at(&run(narrow, &x)[6000..], 300.0) < 0.3 * level_at(&run(flat, &x)[6000..], 300.0));
        // Dry is dry.
        let dry = run(OverdriveSettings { mix: 0.0, ..hard }, &x);
        assert!(dry.iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    /// A C3-G3-C4-E4 chord of bright tones (a saw's first eight partials), peaking at `peak`.
    fn chord(peak: f32, n: usize) -> Vec<f32> {
        let mut x: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / FS;
                [130.81f32, 196.0, 261.63, 329.63]
                    .iter()
                    .map(|f| (1..=8).map(|h| (std::f32::consts::TAU * f * h as f32 * t).sin() / h as f32).sum::<f32>())
                    .sum()
            })
            .collect();
        let m = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        x.iter_mut().for_each(|v| *v *= peak / m);
        x
    }

    #[test]
    fn output_0_db_is_about_as_loud_as_the_dry_sound_at_any_drive() {
        // M22 referee bug 4: the default came out 8.5 dB down. A loud chord (peak 0.69, as a
        // synth's at its defaults) comes out within 1.5 dB of its own loudness at every drive.
        let rms = |a: &[f32]| (a.iter().map(|v| v * v).sum::<f32>() / a.len() as f32).sqrt();
        let x = chord(0.69, 48_000);
        for drive in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let y = run(OverdriveSettings { drive, ..Default::default() }, &x);
            let db = 20.0 * (rms(&y[12_000..]) / rms(&x[12_000..])).log10();
            assert!(db.abs() < 1.5, "drive {drive}: {db:.1} dB");
        }
        // Clean, the make-up is about none; driven, about the clipped top's.
        assert!((makeup_gain(0.0) - 1.0).abs() < 0.1, "{}", makeup_gain(0.0));
        assert!(makeup_gain(1.0) < makeup_gain(0.5) && makeup_gain(0.5) < makeup_gain(0.0));
        assert!((makeup_gain(1.0) * clip(1e3) - MAKEUP_REF).abs() < 0.01);
    }

    #[test]
    fn dynamics_brings_back_the_input_s_rise_and_fall() {
        // A quiet half then a loud half: with dynamics 1 the output's levels differ much more.
        let mut x = sine(300.0, 0.05, 24_000);
        x.extend(sine(300.0, 0.5, 24_000));
        let ratio = |d: f32| {
            let y = run(OverdriveSettings { drive: 1.0, dynamics: d, ..Default::default() }, &x);
            let rms = |a: &[f32]| (a.iter().map(|v| v * v).sum::<f32>() / a.len() as f32).sqrt();
            rms(&y[36_000..]) / rms(&y[12_000..24_000])
        };
        assert!(ratio(1.0) > 3.0 * ratio(0.0), "{} {}", ratio(1.0), ratio(0.0));
    }
}
