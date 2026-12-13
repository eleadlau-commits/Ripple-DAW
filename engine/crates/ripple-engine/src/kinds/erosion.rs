//! Erosion: a short delay whose length a sine or band of noise moves: phase modulation, which
//! spreads every partial into sidebands (J. O. Smith, *Physical Audio Signal Processing*, CCRMA
//! 2010, "Variable delay lines" and "Vibrato simulation"; no code copied).

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::{FilterKind, Svf, SvfCoefs};
use crate::fx2::{frames_at, Noise};
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::interp::ring_for;
use ripple_dsp::svf::svf_g_at;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 79;
/// How many numbers its settings take.
pub const FLOATS: usize = EROSION_N;
pub const EROSION_N: usize = 5;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/erosion.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 79,
    key: "erosion",
    name: "Erosion",
    role: Role::Audio,
    about: "Roughens the sound with a very short delay that noise or a sine moves, spreading each tone into hissy or ringing sidebands. Frequency and Width set where, Amount how much.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("mode", "Mode", &["noise", "sine", "wide"], 0),
        Field::log("freq", "Frequency", 800.0, 18000.0, 6000.0, "Hz")
            .param("Erosion frequency"),
        Field::linear("width", "Width", 0.01, 1.0, 0.5, "")
            .param("Erosion width"),
        Field::linear("amount", "Amount", 0.0, 1.0, 0.3, "")
            .param("Erosion amount"),
    ],
    presets: &[
        ("Digital Grit", &[("mode", Value::Name("noise")), ("freq", Value::Num(9000.0)), ("width", Value::Num(0.3)), ("amount", Value::Num(0.4))]),
        ("Ring Fizz", &[("mode", Value::Name("sine")), ("freq", Value::Num(3200.0)), ("amount", Value::Num(0.5))]),
        ("Wide Hiss", &[("mode", Value::Name("wide")), ("freq", Value::Num(12000.0)), ("width", Value::Num(0.8)), ("amount", Value::Num(0.25))]),
    ],
    round_trip: Some(|v| {
        ErosionSettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "erosion", FLOATS, Role::Audio, |m| {
    Box::new(ErosionUnit(Erosion::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

/// What moves Erosion's delay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ErosionMode {
    #[default]
    Noise,
    Sine,
    /// Noise of its own in each channel.
    WideNoise,
}

impl ErosionMode {
    pub const ALL: [ErosionMode; 3] = [
        ErosionMode::Noise,
        ErosionMode::Sine,
        ErosionMode::WideNoise,
    ];
    pub fn from_index(i: u32) -> Self {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ErosionSettings {
    pub on: bool,
    pub mode: ErosionMode,
    /// The sine's frequency, or the noise band's centre, Hz (800..18000).
    pub freq: f32,
    /// The noise band's width, 0.01..1 (narrow to wide).
    pub width: f32,
    /// How far it moves the delay, 0..1.
    pub amount: f32,
}

impl Default for ErosionSettings {
    fn default() -> Self {
        Self {
            on: false,
            mode: ErosionMode::Noise,
            freq: 6000.0,
            width: 0.5,
            amount: 0.3,
        }
    }
}

impl ErosionSettings {
    /// on, mode (noise sine wide), frequency (Hz), width, amount.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < EROSION_N {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            mode: ErosionMode::from_index(v[1].max(0.0) as u32),
            freq: v[2].clamp(800.0, 18_000.0),
            width: v[3].clamp(0.01, 1.0),
            amount: v[4].clamp(0.0, 1.0),
        })
    }

    pub fn to_floats(&self) -> [f32; EROSION_N] {
        [
            self.on as u32 as f32,
            self.mode as u32 as f32,
            self.freq,
            self.width,
            self.amount,
        ]
    }
}

/// Erosion's delay line (a power of two) and its resting delay, frames at the standard rate.
const ERODE_LINE: usize = 16;
const ERODE_BASE: f32 = 4.0;

#[derive(Debug, Clone)]
pub struct Erosion {
    /// The sample rate, Hz (from the device's context), and the resting delay at it (frames).
    fs: f32,
    base: f32,
    s: ErosionSettings,
    line: [Vec<f32>; 2],
    at: usize,
    phase: f32,
    step: f32,
    band: [Svf; 2],
    coefs: SvfCoefs,
    noise: [Noise; 2],
}

impl Default for Erosion {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Erosion {
    /// An Erosion for sample rate `fs` (the same resting delay and depth in time; allocates).
    pub fn at_rate(fs: f32) -> Self {
        let base = frames_at(ERODE_BASE as usize, fs).max(2);
        let len = ring_for(ERODE_LINE, fs).max((2 * base + 2).next_power_of_two());
        let mut e = Self {
            fs,
            base: base as f32,
            s: ErosionSettings::default(),
            line: [vec![0.0; len], vec![0.0; len]],
            at: 0,
            phase: 0.0,
            step: 0.0,
            band: [Svf::default(); 2],
            coefs: SvfCoefs::new(svf_g_at(6000.0, fs), 1.0),
            noise: [Noise(0x1357_9bdf), Noise(0x2468_ace1)],
        };
        e.set(&ErosionSettings::default());
        e
    }

    pub fn set(&mut self, s: &ErosionSettings) {
        self.s = *s;
        self.step = s.freq / self.fs;
        // Narrow (Q about 30) to wide (Q 0.5).
        self.coefs = SvfCoefs::new(svf_g_at(s.freq, self.fs), 0.033 + 1.967 * s.width);
    }

    /// Frames it holds the sound back by.
    pub fn latency(&self) -> usize {
        self.base as usize
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        // The depth in frames either side of the resting delay; noise through a narrow band
        // is quieter, so it is lifted to match.
        let base = self.base;
        let depth = s.amount * (base - 1.0);
        let lift = 2.0 / (0.15 + s.width).sqrt();
        let len = self.line[0].len();
        let mask = len - 1;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (ml, mr) = match s.mode {
                ErosionMode::Sine => {
                    let m = (std::f32::consts::TAU * self.phase).sin();
                    self.phase += self.step;
                    if self.phase >= 1.0 {
                        self.phase -= 1.0;
                    }
                    (m, m)
                }
                ErosionMode::Noise => {
                    let n = self.noise[0].sample();
                    let m = (self.band[0].tick(&self.coefs, FilterKind::BandPass, n) * lift)
                        .clamp(-1.0, 1.0);
                    (m, m)
                }
                ErosionMode::WideNoise => {
                    let a = self.noise[0].sample();
                    let b = self.noise[1].sample();
                    (
                        (self.band[0].tick(&self.coefs, FilterKind::BandPass, a) * lift)
                            .clamp(-1.0, 1.0),
                        (self.band[1].tick(&self.coefs, FilterKind::BandPass, b) * lift)
                            .clamp(-1.0, 1.0),
                    )
                }
            };
            self.line[0][self.at] = *l;
            self.line[1][self.at] = *r;
            for (c, (out, m)) in [(&mut *l, ml), (&mut *r, mr)].into_iter().enumerate() {
                let d = base + depth * m;
                let i = d.floor();
                let t = d - i;
                let a = self.line[c][(self.at + len - i as usize) & mask];
                let b = self.line[c][(self.at + len - i as usize - 1) & mask];
                *out = a + (b - a) * t;
            }
            self.at = (self.at + 1) & mask;
        }
        for b in &mut self.band {
            b.flush();
        }
    }
}

#[derive(Default)]
pub struct ErosionUnit(Erosion);

impl Unit for ErosionUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = ErosionSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn latency(&self) -> usize {
        if self.0.on() {
            self.0.latency()
        } else {
            0
        }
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
    fn erosion_spreads_a_sine_into_sidebands() {
        for mode in ErosionMode::ALL {
            let mut e = Erosion::default();
            e.set(&ErosionSettings {
                on: true,
                mode,
                freq: 3000.0,
                width: 0.3,
                amount: 1.0,
            });
            let mut l = sine(1000.0, 0.5, 48_000);
            let mut r = l.clone();
            e.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 1.0));
            let main = level_at(&l[4800..], 1000.0);
            assert!(main > 0.05, "{mode:?}: the tone stays");
            if mode == ErosionMode::Sine {
                // Sidebands at 1000 ± 3000: 4 kHz.
                assert!(level_at(&l[4800..], 4000.0) > 0.02 * main, "{mode:?}");
            }
        }
        // Wide noise differs per channel.
        let mut e = Erosion::default();
        e.set(&ErosionSettings {
            on: true,
            mode: ErosionMode::WideNoise,
            amount: 1.0,
            ..Default::default()
        });
        let mut l = sine(1000.0, 0.5, 9600);
        let mut r = l.clone();
        e.process(&mut l, &mut r);
        assert!(l.iter().zip(&r).any(|(a, b)| (a - b).abs() > 1e-3));
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let e = ErosionSettings {
            on: true,
            mode: ErosionMode::Sine,
            ..Default::default()
        };
        assert_eq!(ErosionSettings::from_floats(&e.to_floats()), Some(e));
    }
}
