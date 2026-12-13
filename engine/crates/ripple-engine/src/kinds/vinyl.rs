//! Vinyl Distortion: the tracing error is even-order distortion in a band, the pinch effect
//! odd-order distortion in a band, opposite in each channel (the stylus pinched across the
//! groove), as described in J. G. Woodward, "Stereo playback distortion", JAES 1963, and in
//! record-playback literature generally; the crackle is a Poisson train of short clicks (no code
//! copied).

use ripple_device_sdk::{Field, Manifest, Saved, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::{FilterKind, Svf, SvfCoefs};
use crate::fx2::{flush, rescale_step, Noise};
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::smooth::rescale_pole;
use ripple_dsp::svf::svf_g_at;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 80;
/// How many numbers its settings take.
pub const FLOATS: usize = VINYL_N;
pub const VINYL_N: usize = 11;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/vinyl.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 80,
    key: "vinyl",
    name: "Vinyl Distortion",
    role: Role::Audio,
    about: "The faults of a record. Tracing adds warm distortion in one band, Pinch adds a stereo distortion that comes and goes, and Crackle adds dust and clicks at the density you set.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("traceDrive", "Vinyl tracing drive", 0.0, 1.0, 0.4, "")
            .param("Vinyl tracing drive"),
        Field::log("traceFreq", "Vinyl tracing frequency", 50.0, 18000.0, 4000.0, "Hz")
            .param("Vinyl tracing frequency"),
        Field::linear("traceWidth", "Trace width", 0.1, 4.0, 2.0, ""),
        Field::linear("pinchDrive", "Vinyl pinch drive", 0.0, 1.0, 0.0, "")
            .param("Vinyl pinch drive"),
        Field::log("pinchFreq", "Vinyl pinch frequency", 50.0, 18000.0, 2000.0, "Hz")
            .param("Vinyl pinch frequency"),
        Field::linear("pinchWidth", "Pinch width", 0.1, 4.0, 1.0, ""),
        Field::flag("pinchSoft", "Pinch soft", true).saved(Saved::Truthy),
        Field::flag("pinchStereo", "Pinch stereo", true).saved(Saved::Truthy),
        Field::linear("crackle", "Vinyl crackle", 0.0, 1.0, 0.2, "")
            .param("Vinyl crackle"),
        Field::linear("density", "Vinyl crackle density", 0.0, 1.0, 0.3, "")
            .param("Vinyl crackle density"),
    ],
    presets: &[
        ("Old Record", &[("traceDrive", Value::Num(0.5)), ("crackle", Value::Num(0.35)), ("density", Value::Num(0.4))]),
        ("Dusty Loop", &[("traceDrive", Value::Num(0.3)), ("pinchDrive", Value::Num(0.25)), ("crackle", Value::Num(0.5)), ("density", Value::Num(0.6))]),
        ("Pinched Mids", &[("traceDrive", Value::Num(0.0)), ("pinchDrive", Value::Num(0.6)), ("pinchFreq", Value::Num(1500.0)), ("crackle", Value::Num(0.0))]),
    ],
    round_trip: Some(|v| {
        VinylSettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "vinyl", FLOATS, Role::Audio, |m| {
    Box::new(VinylUnit(Vinyl::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VinylSettings {
    pub on: bool,
    /// Tracing error: drive 0..1, the band's centre (Hz) and width (octaves 0.1..4).
    pub trace_drive: f32,
    pub trace_freq: f32,
    pub trace_width: f32,
    /// Pinch: drive, centre, width; soft (round) or hard; stereo (opposite in each channel).
    pub pinch_drive: f32,
    pub pinch_freq: f32,
    pub pinch_width: f32,
    pub pinch_soft: bool,
    pub pinch_stereo: bool,
    /// Crackle: volume 0..1 and density 0..1 (clicks a second).
    pub crackle: f32,
    pub density: f32,
}

impl Default for VinylSettings {
    fn default() -> Self {
        Self {
            on: false,
            trace_drive: 0.4,
            trace_freq: 4000.0,
            trace_width: 2.0,
            pinch_drive: 0.0,
            pinch_freq: 2000.0,
            pinch_width: 1.0,
            pinch_soft: true,
            pinch_stereo: true,
            crackle: 0.2,
            density: 0.3,
        }
    }
}

impl VinylSettings {
    /// on, tracing drive, tracing freq (Hz), tracing width (oct), pinch drive, pinch freq (Hz),
    /// pinch width (oct), pinch soft, pinch stereo, crackle, density.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < VINYL_N {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            trace_drive: v[1].clamp(0.0, 1.0),
            trace_freq: v[2].clamp(50.0, 18_000.0),
            trace_width: v[3].clamp(0.1, 4.0),
            pinch_drive: v[4].clamp(0.0, 1.0),
            pinch_freq: v[5].clamp(50.0, 18_000.0),
            pinch_width: v[6].clamp(0.1, 4.0),
            pinch_soft: v[7] != 0.0,
            pinch_stereo: v[8] != 0.0,
            crackle: v[9].clamp(0.0, 1.0),
            density: v[10].clamp(0.0, 1.0),
        })
    }

    pub fn to_floats(&self) -> [f32; VINYL_N] {
        [
            self.on as u32 as f32,
            self.trace_drive,
            self.trace_freq,
            self.trace_width,
            self.pinch_drive,
            self.pinch_freq,
            self.pinch_width,
            self.pinch_soft as u32 as f32,
            self.pinch_stereo as u32 as f32,
            self.crackle,
            self.density,
        ]
    }
}

/// A band-pass's damping for a width in octaves (the SVF's `k` is 1/Q).
fn band_k(octaves: f32) -> f32 {
    let p = octaves.exp2();
    // Q from the band's edges at ±octaves/2.
    let q = p.sqrt() / (p - 1.0).max(1e-3);
    (1.0 / q).clamp(0.05, 4.0)
}

/// How many clicks a second the density 0..1 makes (a little to a lot).
pub fn crackle_rate(density: f32) -> f32 {
    0.5 + 60.0 * density.clamp(0.0, 1.0).powi(2)
}

#[derive(Debug, Clone)]
pub struct Vinyl {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: VinylSettings,
    trace: [Svf; 2],
    trace_c: SvfCoefs,
    pinch: [Svf; 2],
    pinch_c: SvfCoefs,
    /// DC blockers after the even-order tracing distortion: last in, last out.
    dc: [[f32; 2]; 2],
    noise: Noise,
    /// The click sounding: level (decaying), its pole, its tone state per channel.
    click: f32,
    click_pole: f32,
    click_lp: [f32; 2],
    /// Odds of a click starting on a frame.
    odds: f32,
}

impl Default for Vinyl {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Vinyl {
    /// A Vinyl Distortion for sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut v = Self {
            fs,
            s: VinylSettings::default(),
            trace: [Svf::default(); 2],
            trace_c: SvfCoefs::new(svf_g_at(4000.0, fs), 1.0),
            pinch: [Svf::default(); 2],
            pinch_c: SvfCoefs::new(svf_g_at(2000.0, fs), 1.0),
            dc: [[0.0; 2]; 2],
            noise: Noise(0x5bd1_e995),
            click: 0.0,
            click_pole: 0.0,
            click_lp: [0.0; 2],
            odds: 0.0,
        };
        v.set(&VinylSettings::default());
        v
    }

    pub fn set(&mut self, s: &VinylSettings) {
        let fs = self.fs;
        self.s = *s;
        self.trace_c = SvfCoefs::new(svf_g_at(s.trace_freq, fs), band_k(s.trace_width));
        self.pinch_c = SvfCoefs::new(svf_g_at(s.pinch_freq, fs), band_k(s.pinch_width));
        self.odds = crackle_rate(s.density) / fs;
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let td = 8.0 * s.trace_drive;
        let pd = 1.0 + 20.0 * s.pinch_drive;
        let crackle = 0.6 * s.crackle * s.crackle;
        let fs = self.fs;
        let r_dc = rescale_pole(0.995, fs);
        // The clicks' tone, a little duller on the right.
        let click_a = [0.0, 1.0].map(|c: f32| rescale_step(0.6 - 0.2 * c, fs));
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            // A click now and then: a random sign and size, dying in 0.2..2 ms.
            if crackle > 0.0 && self.noise.sample().abs() < self.odds {
                let size = 0.3 + 0.7 * self.noise.sample().abs();
                self.click = size * self.noise.sample().signum();
                self.click_pole = 1.0 - 1.0 / ((0.0002 + 0.0018 * self.noise.sample().abs()) * fs);
            }
            let ck = self.click * crackle;
            self.click *= self.click_pole;
            for (c, out) in [&mut *l, &mut *r].into_iter().enumerate() {
                let mut x = *out;
                if td > 0.0 {
                    // Even-order distortion of the band: what it adds is its square, less DC.
                    let b = self.trace[c].tick(&self.trace_c, FilterKind::BandPass, x);
                    let e = td * b * b;
                    let y = e - self.dc[c][0] + r_dc * self.dc[c][1];
                    self.dc[c] = [e, y];
                    x += y;
                }
                if s.pinch_drive > 0.0 {
                    let b = self.pinch[c].tick(&self.pinch_c, FilterKind::BandPass, x);
                    let shaped = if s.pinch_soft {
                        (pd * b).tanh() / pd.sqrt()
                    } else {
                        (pd * b).clamp(-1.0, 1.0) / pd.sqrt()
                    };
                    let d = shaped - b / pd.sqrt();
                    // Pinched across the groove: opposite in the two channels.
                    x += if s.pinch_stereo && c == 1 { -d } else { d };
                }
                // The clicks, a little duller on the right.
                self.click_lp[c] += click_a[c] * (ck - self.click_lp[c]);
                *out = x + self.click_lp[c];
            }
        }
        for f in self.trace.iter_mut().chain(self.pinch.iter_mut()) {
            f.flush();
        }
        for d in self.dc.iter_mut().flatten() {
            flush(d);
        }
        flush(&mut self.click);
        for c in &mut self.click_lp {
            flush(c);
        }
    }
}

#[derive(Default)]
pub struct VinylUnit(Vinyl);

impl Unit for VinylUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = VinylSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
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

    /// The magnitude at `freq` (one DFT bin, Hann-windowed).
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
    fn vinyl_adds_harmonics_and_crackle() {
        let mut v = Vinyl::default();
        v.set(&VinylSettings {
            on: true,
            trace_drive: 1.0,
            trace_freq: 1000.0,
            crackle: 0.0,
            ..Default::default()
        });
        let mut l = sine(1000.0, 0.4, 48_000);
        let mut r = l.clone();
        v.process(&mut l, &mut r);
        // Tracing: even (second) harmonic.
        assert!(level_at(&l[4800..], 2000.0) > 0.01 * level_at(&l[4800..], 1000.0));
        // Pinch in stereo: what it adds is opposite in the channels.
        let mut v = Vinyl::default();
        v.set(&VinylSettings {
            on: true,
            trace_drive: 0.0,
            pinch_drive: 1.0,
            pinch_freq: 1000.0,
            crackle: 0.0,
            ..Default::default()
        });
        let x = sine(1000.0, 0.4, 24_000);
        let (mut l, mut r) = (x.clone(), x.clone());
        v.process(&mut l, &mut r);
        let dl: Vec<f32> = l.iter().zip(&x).map(|(a, b)| a - b).collect();
        let dr: Vec<f32> = r.iter().zip(&x).map(|(a, b)| a - b).collect();
        assert!(rms(&dl) > 1e-3);
        assert!(dl.iter().zip(&dr).all(|(a, b)| (a + b).abs() < 1e-5));
        // Crackle on silence.
        let mut v = Vinyl::default();
        v.set(&VinylSettings {
            on: true,
            crackle: 1.0,
            density: 1.0,
            ..Default::default()
        });
        let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
        v.process(&mut l, &mut r);
        assert!(peak(&l) > 0.05 && peak(&l) < 1.0);
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let v = VinylSettings {
            on: true,
            pinch_soft: false,
            ..Default::default()
        };
        assert_eq!(VinylSettings::from_floats(&v.to_floats()), Some(v));
    }
}
