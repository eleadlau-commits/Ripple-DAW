//! Spectral Blur: smears a band of the spectrum over time into a reverb-like cloud. Inside the
//! band (Freq 1 to Freq 2) each bin's power is averaged and let go slowly (Halo: from 50 ms to 20 s),
//! and played back with a fresh random phase every hop, so what was a note becomes a wash at
//! its own pitches; the left and right get different phases, so the cloud is wide. Residual
//! keeps some of the band's original sound; outside the band the sound passes as it was.
//! Freeze holds the cloud as it is and stops taking in sound. Wet Gain and Dry/Wet follow.
//!
//! It runs on the spectral devices' short-time transform ([`crate::spectral::Stft`]: 2048-point
//! frames, hop 512, Hann windows, weighted overlap-add), [`N`] frames late, which it reports as
//! its latency. Random phases come from a table of unit rotors indexed by a hash, so a hop costs
//! no sine or cosine.
//!
//! Sources (published; no code copied): the controls follow the "Spectral Blur" section of
//! Ableton's public Live 12 manual (Creative Extensions); spectral smearing by averaging the
//! magnitudes and randomising the phases is the "spectral blur"/"phase randomisation" of
//! T. Wishart, *Audible Design*, 1994, and Zölzer (ed.), *DAFX*, 2nd ed., ch. 7 ("robotization
//! and whisperization").
//!
//! Its frames are made with the device; nothing is allocated after.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx::db_to_gain;
use crate::instrument::InstrumentInfo;
use crate::spectral::{bin_hz_at, Spectra, Stft, BINS, HOP, N};

/// Its code: saved by the page in songs (`core/devices/spectral-blur.js` has the same). Never
/// change it.
pub const CODE: u16 = 71;
pub const FLOATS: usize = BLUR_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/spectralBlur.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 71,
    key: "spectralBlur",
    name: "Spectral Blur",
    role: crate::chain::Role::Audio,
    about: "Smears a band of the spectrum, from Freq 1 to Freq 2, over time into a reverb-like cloud at the sound’s own pitches. Halo sets how long it holds, from 50 ms to 20 s. Residual keeps some of the band’s own sound, and Freeze holds the cloud.",
    fields: &[
        Field::flag("on", "On", true),
        Field::log("low", "Freq 1", 20.0, 20000.0, 200.0, "Hz")
            .param("Spectral Blur freq 1"),
        Field::log("high", "Freq 2", 200.0, 20000.0, 8000.0, "Hz")
            .param("Spectral Blur freq 2")
            .param_range(20.0, 20000.0),
        Field::linear("halo", "Halo", 0.0, 1.0, 0.5, "%")
            .param("Spectral Blur halo"),
        Field::linear("residual", "Residual", 0.0, 1.0, 0.0, "%")
            .param("Spectral Blur residual"),
        Field::linear("wet", "Wet", -24.0, 12.0, 0.0, ""),
        Field::flag("freeze", "Freeze", false),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 0.5, "%")
            .param("Spectral Blur dry/wet"),
    ],
    presets: &[
        ("Shimmer Wash", &[("low", Value::Num(1500.0)), ("high", Value::Num(16000.0)), ("halo", Value::Num(0.7)), ("mix", Value::Num(0.4))]),
        ("Endless Pad", &[("halo", Value::Num(0.95)), ("mix", Value::Num(0.6))]),
        ("Low Smear", &[("low", Value::Num(40.0)), ("high", Value::Num(400.0)), ("halo", Value::Num(0.6)), ("residual", Value::Num(0.5))]),
        ("Vocal Halo", &[("low", Value::Num(300.0)), ("high", Value::Num(6000.0)), ("halo", Value::Num(0.45)), ("mix", Value::Num(0.3))]),
    ],
    check: Check {
        card: "spectral-blur",
        heard: &[("mix", Value::Num(1.0)), ("wet", Value::Num(-24.0))],
    },
    round_trip: Some(|v| BlurSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "spectralBlur", FLOATS, Role::Audio, |m| {
    Box::new(SpectralBlurUnit(SpectralBlur::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Spectral Blur (200 Hz to 8 kHz, long halo)", || {
    BlurSettings {
        halo: 0.8,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub struct SpectralBlurUnit(SpectralBlur);

impl Unit for SpectralBlurUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&BlurSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn latency(&self) -> usize {
        if self.0.s.on {
            N
        } else {
            0
        }
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        let s = &self.0.s;
        if !s.on {
            0
        } else if s.freeze {
            self.0.fs as u64 * 60
        } else {
            // 60 dB down: about 7 time constants.
            N as u64 + (7.0 * halo_seconds(s.halo) * self.0.fs) as u64
        }
    }
}

// ---- Settings ----

pub const BLUR_FLOATS: usize = 8;
/// The overlap-add of random-phase frames adds in power, not in amplitude: this makes a steady
/// sound come out about as loud as it went in (measured: `steady_sound_keeps_its_level`).
const POWER: f32 = 1.55;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlurSettings {
    pub on: bool,
    /// The band, Hz.
    pub low: f32,
    pub high: f32,
    /// 0..1: how long the blur holds (50 ms .. 20 s).
    pub halo: f32,
    /// 0..1: how much of the band's own sound stays.
    pub residual: f32,
    pub wet_db: f32,
    pub freeze: bool,
    pub mix: f32,
}

impl Default for BlurSettings {
    fn default() -> Self {
        Self {
            on: true,
            low: 200.0,
            high: 8000.0,
            halo: 0.5,
            residual: 0.0,
            wet_db: 0.0,
            freeze: false,
            mix: 0.5,
        }
    }
}

impl BlurSettings {
    /// on, low (Hz), high (Hz), halo, residual, wet gain (dB), freeze, mix.
    pub fn to_floats(&self) -> [f32; BLUR_FLOATS] {
        [
            self.on as u32 as f32,
            self.low,
            self.high,
            self.halo,
            self.residual,
            self.wet_db,
            self.freeze as u32 as f32,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let low = at(1).clamp(20.0, 20_000.0);
        Self {
            on: at(0) >= 0.5,
            low,
            high: at(2).clamp(low, 20_000.0),
            halo: at(3).clamp(0.0, 1.0),
            residual: at(4).clamp(0.0, 1.0),
            wet_db: at(5).clamp(-24.0, 12.0),
            freeze: at(6) >= 0.5,
            mix: at(7).clamp(0.0, 1.0),
        }
    }
}

// ---- Pure arithmetic ----

/// The blur's time constant, seconds (50 ms at 0 to 20 s at 1, evenly in octaves).
pub fn halo_seconds(halo: f32) -> f32 {
    0.05 * 400.0f32.powf(halo.clamp(0.0, 1.0))
}

/// How much of a bin's held level stays from one hop to the next.
pub fn hold_per_hop(halo: f32, fs: f32) -> f32 {
    (-(HOP as f32) / (halo_seconds(halo) * fs)).exp()
}

/// The bins of the band, `low..=high` Hz (at least one).
pub fn band_bins(low: f32, high: f32) -> (usize, usize) {
    band_bins_at(low, high, crate::SAMPLE_RATE as f32)
}

/// [`band_bins`] at sample rate `fs`.
pub fn band_bins_at(low: f32, high: f32, fs: f32) -> (usize, usize) {
    let k = |hz: f32| ((hz / bin_hz_at(1, fs)).round() as usize).clamp(1, BINS - 1);
    let (a, b) = (k(low), k(high));
    (a, b.max(a))
}

/// A hash of (bin, hop, channel) to 0..256: which rotor of the table a bin takes.
#[inline]
fn pick(k: usize, hop: u32, c: usize) -> usize {
    let mut x = (k as u32).wrapping_mul(0x9e37_79b9) ^ hop.wrapping_mul(0x85eb_ca6b) ^ (c as u32 * 0x27d4_eb2d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    (x & 255) as usize
}

// ---- The DSP ----

struct BlurMemory {
    stft: Stft,
    spec: Spectra,
    /// Each bin's held power, per channel.
    held: [Box<[f32]>; 2],
    rotors: Box<[[f32; 2]]>,
    dry: Box<[[f32; 2]]>,
}

pub struct SpectralBlur {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: BlurSettings,
    m: Box<BlurMemory>,
    hop: u32,
}

impl SpectralBlur {
    /// Makes its frames at the standard rate (allocates: control side).
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// Makes its frames for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let z = || vec![0.0f32; BINS].into_boxed_slice();
        Self {
            fs,
            s: BlurSettings::default(),
            m: Box::new(BlurMemory {
                stft: Stft::default(),
                spec: Spectra::default(),
                held: [z(), z()],
                rotors: (0..256)
                    .map(|i| {
                        let a = std::f32::consts::TAU * i as f32 / 256.0;
                        [a.cos(), a.sin()]
                    })
                    .collect(),
                dry: vec![[0.0; 2]; 4096].into_boxed_slice(),
            }),
            hop: 0,
        }
    }

    pub fn set(&mut self, s: &BlurSettings) {
        if s.on && !self.s.on {
            for h in &mut self.m.held {
                h.fill(0.0);
            }
        }
        self.s = *s;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        // The held power fades with the halo (its level with the square root of that).
        let keep = if s.freeze { 1.0 } else { hold_per_hop(s.halo, self.fs).powi(2) };
        let take = if s.freeze { 0.0 } else { 1.0 - keep };
        let (lo, hi) = band_bins_at(s.low, s.high, self.fs);
        let wet_gain = db_to_gain(s.wet_db);
        let n = left.len().min(right.len());
        let mut done = 0;
        while done < n {
            let len = (n - done).min(self.m.dry.len());
            let (l, r) = (&mut left[done..done + len], &mut right[done..done + len]);
            let BlurMemory { stft, spec, held, rotors, dry } = &mut *self.m;
            let hop = &mut self.hop;
            stft.run(l, r, &mut dry[..len], spec, |sp, _| {
                *hop = hop.wrapping_add(1);
                for c in 0..2 {
                    let (re, im, h) = (&mut sp.re[c], &mut sp.im[c], &mut held[c]);
                    for k in lo..=hi {
                        let (a, b) = (re[k], im[k]);
                        h[k] = keep * h[k] + take * (a * a + b * b);
                        let [cr, ci] = rotors[pick(k, *hop, c)];
                        let m = h[k].sqrt() * POWER;
                        re[k] = s.residual * a + m * cr;
                        im[k] = s.residual * b + m * ci;
                    }
                    for v in h[lo..=hi].iter_mut() {
                        if !v.is_finite() || *v < 1e-24 {
                            *v = 0.0;
                        }
                    }
                }
            });
            for i in 0..len {
                l[i] = dry[i][0] + s.mix * (l[i] * wet_gain - dry[i][0]);
                r[i] = dry[i][1] + s.mix * (r[i] * wet_gain - dry[i][1]);
            }
            done += len;
        }
    }
}

impl Default for SpectralBlur {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(b: &mut SpectralBlur, x: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, c) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            b.process(a, c);
        }
        assert!(l.iter().all(|v| v.is_finite()));
        l
    }

    fn rms(a: &[f32]) -> f32 {
        (a.iter().map(|v| v * v).sum::<f32>() / a.len() as f32).sqrt()
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = BlurSettings { low: 500.0, high: 900.0, freeze: true, ..Default::default() };
        assert_eq!(BlurSettings::from_floats(&s.to_floats()), s);
        let w = BlurSettings::from_floats(&[1.0, 3000.0, 100.0, 7.0]);
        assert_eq!((w.low, w.high, w.halo), (3000.0, 3000.0, 1.0));
        assert!((halo_seconds(1.0) - 20.0).abs() < 1e-3);
        let (a, b) = band_bins(200.0, 8000.0);
        assert!(a < b && b < BINS);
    }

    #[test]
    fn steady_sound_keeps_its_level_and_a_hit_rings_on() {
        let mut b = SpectralBlur::new();
        b.set(&BlurSettings { mix: 1.0, halo: 0.3, low: 20.0, high: 20_000.0, ..Default::default() });
        let mut n = crate::fx2::Noise(3);
        let x: Vec<f32> = (0..96_000).map(|_| 0.3 * n.sample()).collect();
        let y = run(&mut b, &x);
        let ratio = rms(&y[48_000..]) / rms(&x[48_000..]);
        assert!((0.7..1.4).contains(&ratio), "{ratio}");
        // A short burst, then silence: still sounding 0.3 s on.
        let mut b = SpectralBlur::new();
        b.set(&BlurSettings { mix: 1.0, halo: 0.6, ..Default::default() });
        let mut x = vec![0.0f32; 48_000];
        for (i, v) in x[..2400].iter_mut().enumerate() {
            *v = 0.5 * (i as f32 * 0.1).sin();
        }
        let y = run(&mut b, &x);
        assert!(rms(&y[N + 14_400..N + 19_200]) > 0.01);
        assert_eq!(SpectralBlurUnit(SpectralBlur::new()).latency(), N);
    }

    #[test]
    fn freeze_holds_the_cloud() {
        let mut b = SpectralBlur::new();
        let s = BlurSettings { mix: 1.0, halo: 0.2, ..Default::default() };
        b.set(&s);
        let x: Vec<f32> = (0..24_000).map(|i| 0.4 * (i as f32 * 0.06).sin()).collect();
        run(&mut b, &x);
        b.set(&BlurSettings { freeze: true, ..s });
        let y = run(&mut b, &vec![0.0; 96_000]);
        assert!(rms(&y[90_000..]) > 0.05, "{}", rms(&y[90_000..]));
    }
}
