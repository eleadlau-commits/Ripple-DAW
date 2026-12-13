//! Spectral Resonator: makes the input ring at a pitch (on the short-time transform,
//! [`crate::spectral::Stft`]). The input's spectrum, shifted, is weighed by a comb of harmonic
//! peaks (`harmonics` partials of the pitch, stretched, tilted, up to four unison voices
//! detuned), and each bin's level holds on and decays (`decay`) when the input falls. Each bin
//! resynthesises at the frequency of the partial it belongs to (its phase turned by that
//! partial's rotor), so the resonance is a clean tone rather than the input's noise. The pitch
//! is a MIDI note number, which automation and MIDI mapping can move.
//!
//! The frame and hop are the same number of frames at any rate ([`N`], [`HOP`]); the comb's
//! partials, their rotors and the decay are worked out at the device's rate.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::spectral::{Spectra, Stft, BINS, HOP, N};
use crate::SAMPLE_RATE;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 28;
/// How many numbers its settings take.
pub const FLOATS: usize = SPECTRAL_RESONATOR_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/spectralResonator.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 28,
    key: "spectralResonator",
    name: "Spectral Resonator",
    role: Role::Audio,
    about: "Turns the sound into a chord of resonating harmonics at the pitch you set. Decay, Harmonics, Stretch and Shift shape the partials, and Unison detunes copies for width. Good for drones from drums or noise.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("pitch", "Pitch", 24.0, 108.0, 48.0, "st")
            .param("Spectral Resonator pitch"),
        Field::log("decay", "Decay", 10.0, 20000.0, 800.0, "ms")
            .param("Spectral Resonator decay"),
        Field::int("harmonics", "Harmonics", 1.0, 64.0, 24.0),
        Field::linear("stretch", "Stretch", -1.0, 1.0, 0.0, "")
            .param("Spectral Resonator stretch"),
        Field::linear("shift", "Shift", -24.0, 24.0, 0.0, "st")
            .param("Spectral Resonator shift"),
        Field::linear("tilt", "Tilt", -1.0, 1.0, -0.3, ""),
        Field::linear("sharpness", "Sharpness", 0.0, 1.0, 0.6, "%"),
        Field::int("unison", "Unison", 1.0, 4.0, 1.0),
        Field::linear("detune", "Detune", 0.0, 50.0, 12.0, "ct"),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "%")
            .param("Spectral Resonator dry/wet"),
    ],
    presets: &[
        ("Harmonic Drone", &[("pitch", Value::Num(36.0)), ("decay", Value::Num(4000.0)), ("harmonics", Value::Num(32.0)), ("mix", Value::Num(0.6))]),
        ("Bell Shimmer", &[("pitch", Value::Num(72.0)), ("stretch", Value::Num(0.6)), ("harmonics", Value::Num(16.0)), ("decay", Value::Num(2500.0))]),
        ("Unison Choir", &[("pitch", Value::Num(48.0)), ("unison", Value::Num(4.0)), ("detune", Value::Num(20.0)), ("tilt", Value::Num(-0.5))]),
        ("Metallic", &[("pitch", Value::Num(60.0)), ("stretch", Value::Num(-0.7)), ("sharpness", Value::Num(1.0))]),
    ],
    round_trip: Some(|v| {
        SpectralResonatorSettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(
    CODE,
    "spectralResonator",
    FLOATS,
    Role::Audio,
    |m| Box::new(SpectralResonatorUnit(Box::new(SpectralResonator::at_rate(m.sample_rate)))),
)
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Spectral Resonator: its frames made with it.
pub struct SpectralResonatorUnit(Box<SpectralResonator>);

/// A new Spectral Resonator at the standard rate (control side: allocates).
pub fn spectral_resonator_unit() -> Box<dyn Unit> {
    Box::new(SpectralResonatorUnit(Box::default()))
}

impl Unit for SpectralResonatorUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = SpectralResonatorSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        self.0.tail()
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
}

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

pub const SPECTRAL_RESONATOR_FLOATS: usize = 11;
/// Partials per voice, voices.
pub const PARTIALS: usize = 64;
pub const UNISON: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectralResonatorSettings {
    pub on: bool,
    /// The pitch, a MIDI note number (24..108, fractional).
    pub pitch: f32,
    /// How long a resonance rings once the input falls, ms.
    pub decay_ms: f32,
    /// Partials (1..64).
    pub harmonics: f32,
    /// -1..1: the partials squeezed (−) or stretched (+).
    pub stretch: f32,
    /// The input shifted before it resonates, semitones (-24..24).
    pub shift: f32,
    /// -1..1: the partials' levels falling (−) or rising (+).
    pub tilt: f32,
    /// 0..1: each partial's peak, wide to narrow.
    pub sharpness: f32,
    /// Voices (1..4) and their spread, cents (0..50).
    pub unison: f32,
    pub detune: f32,
    pub mix: f32,
}

impl Default for SpectralResonatorSettings {
    fn default() -> Self {
        Self {
            on: false,
            pitch: 48.0,
            decay_ms: 800.0,
            harmonics: 24.0,
            stretch: 0.0,
            shift: 0.0,
            tilt: -0.3,
            sharpness: 0.6,
            unison: 1.0,
            detune: 12.0,
            mix: 0.5,
        }
    }
}

impl SpectralResonatorSettings {
    /// on, pitch (MIDI note), decay (ms), harmonics, stretch, shift (st), tilt, sharpness,
    /// unison, detune (cents), mix.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < SPECTRAL_RESONATOR_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            pitch: v[1].clamp(24.0, 108.0),
            decay_ms: v[2].clamp(10.0, 20_000.0),
            harmonics: v[3].clamp(1.0, PARTIALS as f32).round(),
            stretch: v[4].clamp(-1.0, 1.0),
            shift: v[5].clamp(-24.0, 24.0),
            tilt: v[6].clamp(-1.0, 1.0),
            sharpness: v[7].clamp(0.0, 1.0),
            unison: v[8].clamp(1.0, UNISON as f32).round(),
            detune: v[9].clamp(0.0, 50.0),
            mix: v[10].clamp(0.0, 1.0),
        })
    }

    pub fn to_floats(&self) -> [f32; SPECTRAL_RESONATOR_FLOATS] {
        [
            self.on as u32 as f32,
            self.pitch,
            self.decay_ms,
            self.harmonics,
            self.stretch,
            self.shift,
            self.tilt,
            self.sharpness,
            self.unison,
            self.detune,
            self.mix,
        ]
    }
}

/// Partial `h` (1, 2, ...)'s frequency over the fundamental, stretched.
#[inline]
pub fn partial_ratio(h: usize, stretch: f32) -> f32 {
    (h as f32).powf(1.0 + 0.25 * stretch)
}

/// The buffers Spectral Resonator is made with.
struct ResonatorMemory {
    stft: Stft,
    spec: Spectra,
    /// Per bin: the comb's weight, and the rotor of the partial it belongs to.
    comb: Box<[f32]>,
    rot_re: Box<[f32]>,
    rot_im: Box<[f32]>,
    /// Per side and bin: the resonance's level and its turning unit phase.
    level: [Box<[f32]>; 2],
    ph_re: Box<[f32]>,
    ph_im: Box<[f32]>,
    /// The input's levels, shifted.
    mag: Box<[f32]>,
    dry: Box<[[f32; 2]]>,
}

impl Default for ResonatorMemory {
    fn default() -> Self {
        let b = || vec![0.0f32; BINS].into_boxed_slice();
        Self {
            stft: Stft::default(),
            spec: Spectra::default(),
            comb: b(),
            rot_re: b(),
            rot_im: b(),
            level: [b(), b()],
            ph_re: vec![1.0f32; BINS].into_boxed_slice(),
            ph_im: b(),
            mag: b(),
            dry: vec![[0.0; 2]; 4096].into_boxed_slice(),
        }
    }
}

pub struct SpectralResonator {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: SpectralResonatorSettings,
    m: Box<ResonatorMemory>,
    since: u32,
    /// The comb is out of date: made again at the next hop (where it is read), so a setting
    /// moved on every block (automation, a macro) costs one comb a hop, not one a block.
    stale: bool,
}

impl std::fmt::Debug for SpectralResonator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SpectralResonator({:?})", self.s)
    }
}

impl Default for SpectralResonator {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectralResonator {
    /// A new Spectral Resonator with its buffers, at the standard rate (allocates: control
    /// side).
    pub fn new() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }

    /// A new Spectral Resonator for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let mut m = Box::<ResonatorMemory>::default();
        let s = SpectralResonatorSettings::default();
        make_comb(&s, fs, &mut m.comb, &mut m.rot_re, &mut m.rot_im);
        Self {
            fs,
            s,
            m,
            since: 0,
            stale: false,
        }
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn latency(&self) -> usize {
        if self.s.on {
            N
        } else {
            0
        }
    }

    pub fn tail(&self) -> u64 {
        if self.s.on {
            (N as f32 + self.s.decay_ms * 0.001 * self.fs * 1.2) as u64
        } else {
            0
        }
    }

    pub fn set(&mut self, s: &SpectralResonatorSettings) {
        let comb_changed = (
            s.pitch,
            s.harmonics,
            s.stretch,
            s.tilt,
            s.sharpness,
            s.unison,
            s.detune,
        ) != (
            self.s.pitch,
            self.s.harmonics,
            self.s.stretch,
            self.s.tilt,
            self.s.sharpness,
            self.s.unison,
            self.s.detune,
        );
        self.s = *s;
        self.stale |= comb_changed;
    }
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let fs = self.fs;
        let g = (10f32).powf(-3.0 * HOP as f32 / (s.decay_ms * 0.001 * fs));
        let ratio = (s.shift / 12.0).exp2();
        let mut done = 0;
        let n = left.len().min(right.len());
        while done < n {
            let len = (n - done).min(self.m.dry.len());
            let (l, r) = (&mut left[done..done + len], &mut right[done..done + len]);
            let ResonatorMemory {
                stft,
                spec,
                comb,
                rot_re,
                rot_im,
                level,
                ph_re,
                ph_im,
                mag,
                dry,
            } = &mut *self.m;
            let since = &mut self.since;
            let stale = &mut self.stale;
            stft.run(l, r, &mut dry[..len], spec, |sp, _| {
                if *stale {
                    make_comb(&s, fs, comb, rot_re, rot_im);
                    *stale = false;
                }
                *since += 1;
                // The phases turn on a hop (shared by both sides); now and then set to unit.
                let renorm = (*since).is_multiple_of(64);
                for k in 0..BINS {
                    let (a, b) = (ph_re[k], ph_im[k]);
                    let (p, q) = (rot_re[k], rot_im[k]);
                    let (mut x, mut y) = (a * p - b * q, a * q + b * p);
                    if renorm {
                        let m = (x * x + y * y).sqrt().max(1e-12);
                        x /= m;
                        y /= m;
                    }
                    ph_re[k] = x;
                    ph_im[k] = y;
                }
                for c in 0..2 {
                    for k in 0..BINS {
                        mag[k] = (sp.re[c][k] * sp.re[c][k] + sp.im[c][k] * sp.im[c][k]).sqrt();
                    }
                    let lv = &mut level[c];
                    for k in 0..BINS {
                        // The shifted input's level here: what was at k / ratio.
                        let src = k as f32 / ratio;
                        let j = src as usize;
                        let e = if j + 1 < BINS {
                            let f = src - j as f32;
                            mag[j] + (mag[j + 1] - mag[j]) * f
                        } else {
                            0.0
                        };
                        let x = e * comb[k];
                        let held = lv[k] * g;
                        lv[k] = if x > held { x } else { held };
                        if lv[k] < 1e-12 {
                            lv[k] = 0.0;
                        }
                        sp.re[c][k] = lv[k] * ph_re[k];
                        sp.im[c][k] = lv[k] * ph_im[k];
                    }
                }
            });
            let (dry_g, wet) = (1.0 - s.mix, s.mix);
            for i in 0..len {
                l[i] = dry[i][0] * dry_g + l[i] * wet;
                r[i] = dry[i][1] * dry_g + r[i] * wet;
            }
            done += len;
        }
    }
}

/// Works out the Spectral Resonator's comb and each bin's rotor (the turn a hop of the partial
/// it belongs to; none for a bin no partial weighs), at sample rate `fs`. No allocation.
fn make_comb(
    s: &SpectralResonatorSettings,
    fs: f32,
    comb: &mut [f32],
    rot_re: &mut [f32],
    rot_im: &mut [f32],
) {
    // A bin no partial weighs keeps the rotor of a turn of 0.
    rot_re.fill(1.0);
    rot_im.fill(0.0);
    // Each bin keeps the partial whose peak weighs it most.
    let f0 = crate::fx2::note_hz(s.pitch);
    let bin_w = fs / N as f32;
    // The peak's half width in bins: 3 (wide) .. 0.6 (narrow).
    let width = 3.0 - 2.4 * s.sharpness;
    let voices = s.unison as usize;
    let mut best = [0.0f32; BINS];
    for v in 0..voices {
        let cents = if voices > 1 {
            s.detune * (2.0 * v as f32 / (voices - 1) as f32 - 1.0)
        } else {
            0.0
        };
        let fv = f0 * (cents / 1200.0).exp2();
        for h in 1..=s.harmonics as usize {
            let f = fv * partial_ratio(h, s.stretch);
            if f > 0.45 * fs {
                break;
            }
            let level = (h as f32).powf(1.5 * s.tilt) / (voices as f32).sqrt();
            // The partial's rotor, once for the bins it wins (the same numbers a bin's
            // own cos and sin of this turn give).
            let turn = std::f32::consts::TAU * f * HOP as f32 / fs;
            let (sin, cos) = (turn.sin(), turn.cos());
            let centre = f / bin_w;
            let lo = (centre - 3.0 * width).floor().max(1.0) as usize;
            let hi = ((centre + 3.0 * width).ceil() as usize).min(BINS - 1);
            for k in lo..=hi {
                let d = (k as f32 - centre) / width;
                let g = level * (-0.5 * d * d).exp();
                if g > best[k] {
                    best[k] = g;
                    rot_re[k] = cos;
                    rot_im[k] = sin;
                }
            }
        }
    }
    comb.copy_from_slice(&best[..comb.len()]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn noise(frames: usize, seed: u32) -> Vec<f32> {
        let mut x = seed;
        (0..frames)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32) - 0.5
            })
            .collect()
    }

    #[test]
    fn the_resonator_rings_at_its_pitch() {
        let mut res = SpectralResonator::new();
        res.set(&SpectralResonatorSettings {
            on: true,
            pitch: 57.0, // A3, 220 Hz
            harmonics: 8.0,
            decay_ms: 2000.0,
            sharpness: 1.0,
            tilt: 0.0,
            mix: 1.0,
            ..Default::default()
        });
        // Noise in for half a second, then silence: it rings on.
        let frames = 72_000;
        let mut x = 0x1234_5678u32;
        let mut l: Vec<f32> = (0..frames)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                if i < 24_000 {
                    (x as f32 / u32::MAX as f32) - 0.5
                } else {
                    0.0
                }
            })
            .collect();
        let mut r = l.clone();
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            res.process(bl, br);
        }
        let tail = &l[36_000..72_000];
        let at = |f: f64| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &v) in tail.iter().enumerate() {
                let p = std::f64::consts::TAU * f * i as f64 / FS as f64;
                re += v as f64 * p.cos();
                im += v as f64 * p.sin();
            }
            (re * re + im * im).sqrt()
        };
        assert!(rms(tail) > 1e-3, "it rings on");
        assert!(at(220.0) > 10.0 * at(310.0), "{} {}", at(220.0), at(310.0));
        assert!(at(440.0) > 10.0 * at(530.0));
        assert!(at(660.0) > 10.0 * at(600.0));
    }

    #[test]
    fn partials_stretch() {
        assert_eq!(partial_ratio(1, 1.0), 1.0);
        assert_eq!(partial_ratio(4, 0.0), 4.0);
        assert!(partial_ratio(4, 1.0) > 4.0);
        assert!(partial_ratio(4, -1.0) < 4.0);
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let r = SpectralResonatorSettings {
            on: true,
            unison: 3.0,
            ..Default::default()
        };
        assert_eq!(
            SpectralResonatorSettings::from_floats(&r.to_floats()),
            Some(r)
        );
    }

    /// The comb as it was made before (each bin's rotor from its own cos and sin).
    fn comb_bin_by_bin(s: &SpectralResonatorSettings) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let f0 = crate::fx2::note_hz(s.pitch);
        let bin_w = FS / N as f32;
        let width = 3.0 - 2.4 * s.sharpness;
        let voices = s.unison as usize;
        let (mut best, mut freq) = (vec![0.0f32; BINS], vec![0.0f32; BINS]);
        for v in 0..voices {
            let cents = if voices > 1 {
                s.detune * (2.0 * v as f32 / (voices - 1) as f32 - 1.0)
            } else {
                0.0
            };
            let fv = f0 * (cents / 1200.0).exp2();
            for h in 1..=s.harmonics as usize {
                let f = fv * partial_ratio(h, s.stretch);
                if f > 0.45 * FS {
                    break;
                }
                let level = (h as f32).powf(1.5 * s.tilt) / (voices as f32).sqrt();
                let centre = f / bin_w;
                let lo = (centre - 3.0 * width).floor().max(1.0) as usize;
                let hi = ((centre + 3.0 * width).ceil() as usize).min(BINS - 1);
                for k in lo..=hi {
                    let d = (k as f32 - centre) / width;
                    let g = level * (-0.5 * d * d).exp();
                    if g > best[k] {
                        best[k] = g;
                        freq[k] = f;
                    }
                }
            }
        }
        let turn = |k: usize| std::f32::consts::TAU * freq[k] * HOP as f32 / FS;
        let re = (0..BINS).map(|k| turn(k).cos()).collect();
        let im = (0..BINS).map(|k| turn(k).sin()).collect();
        (best, re, im)
    }

    #[test]
    fn the_comb_made_partial_by_partial_is_the_one_made_bin_by_bin() {
        for (pitch, harmonics, stretch, unison, sharpness) in [
            (48.0, 24.0, 0.0, 1.0, 0.6),
            (30.0, 64.0, 0.7, 4.0, 0.0),
            (100.0, 64.0, -1.0, 3.0, 1.0),
            (61.3, 7.0, 0.2, 2.0, 0.4),
        ] {
            let s = SpectralResonatorSettings {
                on: true,
                pitch,
                harmonics,
                stretch,
                unison,
                sharpness,
                detune: 30.0,
                tilt: 0.4,
                ..Default::default()
            };
            let (mut comb, mut re, mut im) = (vec![0.0; BINS], vec![0.0; BINS], vec![0.0; BINS]);
            make_comb(&s, FS, &mut comb, &mut re, &mut im);
            let (c0, re0, im0) = comb_bin_by_bin(&s);
            assert_eq!(comb, c0);
            assert_eq!(re, re0);
            assert_eq!(im, im0);
        }
    }

    #[test]
    fn a_comb_made_at_the_hop_sounds_as_one_made_at_once() {
        // The pitch moves every block (automation); one resonator makes its comb as each setting
        // comes, the other at the next hop: the same output, bit for bit.
        let (mut lazy, mut eager) = (SpectralResonator::new(), SpectralResonator::new());
        // In step (each new transform starts its hop elsewhere).
        eager.m.stft.count = lazy.m.stft.count;
        let mut s = SpectralResonatorSettings {
            on: true,
            unison: 4.0,
            mix: 0.7,
            ..Default::default()
        };
        let input = noise(48_000, 0x1234_5678);
        let (mut a, mut b) = (input.clone(), input.clone());
        let (mut ar, mut br) = (input.clone(), input);
        let mut at = 0;
        for (i, block) in [32usize, 128, 7, 64, 300].iter().cycle().enumerate() {
            if at >= a.len() {
                break;
            }
            let end = (at + block).min(a.len());
            s.pitch = 40.0 + (i % 50) as f32 * 0.37;
            lazy.set(&s);
            eager.set(&s);
            let m = &mut *eager.m;
            make_comb(&s, FS, &mut m.comb, &mut m.rot_re, &mut m.rot_im);
            eager.stale = false;
            lazy.process(&mut a[at..end], &mut ar[at..end]);
            eager.process(&mut b[at..end], &mut br[at..end]);
            at = end;
        }
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
        assert!(ar.iter().zip(&br).all(|(x, y)| x.to_bits() == y.to_bits()));
        assert!(rms(&a[24_000..]) > 1e-3);
    }
}
