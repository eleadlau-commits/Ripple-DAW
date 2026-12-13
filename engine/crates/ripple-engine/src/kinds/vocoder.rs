//! Vocoder: the track's sound (the modulator) is split into 8 to 40 bands; each band's level
//! opens the same band of a carrier: the sidechain (another track, say a synth), noise, a saw
//! at a set pitch, a saw that follows the modulator's own pitch (pitch tracking, within a
//! range), or the modulator itself. Formant shift moves the carrier's bands against the
//! modulator's; depth blends towards a flat spectrum. Unvoiced detection hears when the
//! modulator is a hiss rather than a tone (its energy mostly high: an s, a t, breath) and lets
//! noise through there, so consonants stay clear whatever the carrier; its sensitivity sets how
//! easily. Enhance evens out the carrier's own spectrum (each carrier band divided by its own
//! level), so a dull or uneven carrier still speaks clearly.
//!
//! Sources (published descriptions; no code was copied):
//! * the channel vocoder is Homer Dudley's ("The Vocoder", Bell Labs Record, 1939), in its
//!   digital form as in Zölzer (ed.), "DAFX: Digital Audio Effects", 2nd ed. (Wiley 2011),
//!   section 8.3;
//! * the band passes are Robert Bristow-Johnson's cookbook band pass (constant 0 dB peak), their
//!   Q from the bandwidth in octaves: Q = 1 / (2 sinh(ln 2 / 2 · BW));
//! * the saw is band-limited with polyBLEP (Välimäki & Huovilainen, "Antialiasing oscillators in
//!   subtractive synthesis", IEEE Signal Processing Magazine, 2007);
//! * pitch tracking is YIN (de Cheveigné & Kawahara, JASA 2002), Auto Shift's tracker
//!   ([`crate::kinds::auto_shift::PitchTracker`]);
//! * the voiced/unvoiced decision by the share of energy above about 4 kHz is the classic
//!   channel-vocoder one (B. Gold and C. M. Rader, "The channel vocoder", IEEE Trans. Audio and
//!   Electroacoustics 15(4), 1967; Zölzer, DAFX, section 8.3.2);
//! * Enhance is per-band automatic gain control of the carrier (spectral flattening), as in
//!   Zölzer, DAFX, section 8.3.
//!
//! The bands are kept as arrays side by side (one array per coefficient and state), so the
//! compiler runs several bands per instruction.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::fx::db_to_gain;
use crate::fx2::{flush, note_hz, Noise};
use crate::instrument::InstrumentInfo;
use crate::kinds::auto_shift::PitchTracker;
use crate::SAMPLE_RATE;
use ripple_dsp::smooth::one_pole_at;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 20;
/// How many numbers it reads: its settings, then the track sidechain it hears as its external
/// carrier (`1 +` its index below [`crate::routing::SIDECHAINS`], 0 none), as a compressor or
/// gate names its key ([`crate::chain::key_at`]).
pub const FLOATS: usize = VOCODER_FLOATS + 1;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/vocoder.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 20,
    key: "vocoder",
    name: "Vocoder",
    role: Role::Audio,
    about: "Makes one sound speak through another. The carrier is noise, a saw, other tracks, the sound itself or a voice that tracks its pitch. Bands sets the detail, Formant shifts the voice, and Unvoiced adds noise for consonants.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("carrier", "Carrier", &["noise", "saw", "external", "modulator", "tracking"], 0),
        Field::int("bands", "Bands", 8.0, 40.0, 20.0),
        Field::linear("low", "Low", 20.0, 2000.0, 80.0, ""),
        Field::linear("high", "High", 1000.0, 18000.0, 12000.0, ""),
        Field::linear("bandwidth", "Bandwidth", 0.25, 3.0, 1.0, ""),
        Field::linear("formant", "Formant", -12.0, 12.0, 0.0, "st")
            .param("Vocoder formant"),
        Field::linear("attack", "Attack", 0.1, 300.0, 3.0, ""),
        Field::linear("release", "Release", 1.0, 3000.0, 80.0, ""),
        Field::linear("pitch", "Pitch", 12.0, 108.0, 48.0, ""),
        Field::linear("unvoiced", "Unvoiced", 0.0, 1.0, 0.0, "")
            .param("Vocoder unvoiced"),
        Field::linear("depth", "Depth", 0.0, 1.0, 1.0, "")
            .param("Vocoder depth"),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 1.0, "")
            .param("Vocoder dry/wet"),
        Field::linear("output", "Output", -36.0, 24.0, 0.0, ""),
        Field::linear("sensitivity", "Sensitivity", 0.0, 1.0, 0.5, "")
            .param("Vocoder sensitivity"),
        Field::linear("trackLow", "Track low", 50.0, 500.0, 70.0, ""),
        Field::linear("trackHigh", "Track high", 105.0, 1500.0, 800.0, ""),
        Field::flag("enhance", "Enhance", false),
    ],
    param_order: &["formant", "depth", "mix", "unvoiced", "sensitivity"],
    presets: &[
        ("Robot Voice", &[("carrier", Value::Name("saw")), ("pitch", Value::Num(45.0)), ("bands", Value::Num(24.0))]),
        ("Whisper", &[("carrier", Value::Name("noise")), ("bands", Value::Num(32.0)), ("release", Value::Num(40.0))]),
        ("Track Carrier", &[("carrier", Value::Name("external")), ("bands", Value::Num(40.0)), ("unvoiced", Value::Num(0.3))]),
    ],
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "vocoder", FLOATS, Role::Audio, |m| {
    Box::new(VocoderUnit::at_rate(m.sample_rate))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// What it rings on for, seconds.
const SHORT_TAIL_S: f32 = 0.5;

/// Vocoder: its settings, then the track sidechain it hears when its carrier is external.
#[derive(Default)]
pub struct VocoderUnit {
    voc: Vocoder,
    key: Option<usize>,
}

impl VocoderUnit {
    /// One at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            voc: Vocoder::at_rate(fs),
            key: None,
        }
    }
}

/// The sidechain a Vocoder's numbers name as its carrier, if any.
pub fn carrier_key(v: &[f32]) -> Option<usize> {
    crate::chain::key_at(v, VOCODER_FLOATS)
}

impl Unit for VocoderUnit {
    fn set(&mut self, v: &[f32]) {
        let v = crate::chain::clean::<FLOATS>(v);
        if let Some(s) = VocoderSettings::from_floats(&v) {
            self.voc.set(&s);
        }
        self.key = carrier_key(&v);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        let key = ctx.key(self.key);
        self.voc.process(l, r, key);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.voc.on() {
            (SHORT_TAIL_S * self.voc.fs) as u64
        } else {
            0
        }
    }
}

/// A Vocoder's numbers: its settings, then the sidechain it hears as its carrier (`None`: 0).
pub fn vocoder_floats(s: &VocoderSettings, key: Option<usize>) -> [f32; FLOATS] {
    [
        s.on as u32 as f32,
        s.carrier as u32 as f32,
        s.bands as f32,
        s.low,
        s.high,
        s.bw,
        s.formant,
        s.attack_ms,
        s.release_ms,
        s.pitch,
        s.unvoiced,
        s.depth,
        s.mix,
        s.output_db,
        s.sensitivity,
        s.track_low,
        s.track_high,
        s.enhance as u32 as f32,
        key.map_or(0.0, |k| (k + 1) as f32),
    ]
}

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

pub const VOCODER_FLOATS: usize = 18;
pub const MAX_BANDS: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Carrier {
    #[default]
    Noise,
    Saw,
    External,
    Modulator,
    /// A saw at the modulator's own pitch.
    Tracking,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VocoderSettings {
    pub on: bool,
    pub carrier: Carrier,
    /// 8..40.
    pub bands: u32,
    /// The lowest and highest bands' centres, Hz.
    pub low: f32,
    pub high: f32,
    /// Each band's width against the spacing between bands (0.25..3).
    pub bw: f32,
    /// The carrier's bands moved by this many semitones.
    pub formant: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// The saw carrier's note (MIDI).
    pub pitch: f32,
    pub unvoiced: f32,
    pub depth: f32,
    pub mix: f32,
    pub output_db: f32,
    /// How easily the modulator counts as unvoiced, 0..1.
    pub sensitivity: f32,
    /// The pitch-tracking carrier's range, Hz.
    pub track_low: f32,
    pub track_high: f32,
    /// Evens out the carrier's spectrum.
    pub enhance: bool,
}

impl Default for VocoderSettings {
    fn default() -> Self {
        Self {
            on: false,
            carrier: Carrier::Noise,
            bands: 20,
            low: 80.0,
            high: 12_000.0,
            bw: 1.0,
            formant: 0.0,
            attack_ms: 3.0,
            release_ms: 80.0,
            pitch: 48.0,
            unvoiced: 0.0,
            depth: 1.0,
            mix: 1.0,
            output_db: 0.0,
            sensitivity: 0.5,
            track_low: 70.0,
            track_high: 800.0,
            enhance: false,
        }
    }
}

impl VocoderSettings {
    /// on, carrier (noise saw external modulator), bands, low (Hz), high (Hz), bandwidth,
    /// formant (semitones), attack (ms), release (ms), pitch (MIDI note), unvoiced, depth,
    /// mix, output (dB), sensitivity, tracking low (Hz), tracking high (Hz), enhance.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < VOCODER_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            carrier: match v[1] as u32 {
                1 => Carrier::Saw,
                2 => Carrier::External,
                3 => Carrier::Modulator,
                4 => Carrier::Tracking,
                _ => Carrier::Noise,
            },
            bands: (v[2].max(0.0) as u32).clamp(8, MAX_BANDS as u32),
            low: v[3].clamp(20.0, 2000.0),
            high: v[4].clamp(1000.0, 18_000.0),
            bw: v[5].clamp(0.25, 3.0),
            formant: v[6].clamp(-12.0, 12.0),
            attack_ms: v[7].clamp(0.1, 300.0),
            release_ms: v[8].clamp(1.0, 3000.0),
            pitch: v[9].clamp(12.0, 108.0),
            unvoiced: v[10].clamp(0.0, 1.0),
            depth: v[11].clamp(0.0, 1.0),
            mix: v[12].clamp(0.0, 1.0),
            output_db: v[13].clamp(-36.0, 24.0),
            sensitivity: v[14].clamp(0.0, 1.0),
            track_low: v[15].clamp(50.0, 500.0),
            track_high: v[16].clamp(v[15].clamp(50.0, 500.0) * 1.5, 1500.0),
            enhance: v[17] != 0.0,
        })
    }
}

/// The centre of band `k` of `n`, spaced evenly in octaves from `low` to `high`.
pub fn band_freq(low: f32, high: f32, n: u32, k: u32) -> f32 {
    let high = high.max(low * 2.0);
    if n < 2 {
        return low;
    }
    low * (high / low).powf(k as f32 / (n - 1) as f32)
}

/// The Q for a band `octaves` wide.
pub fn band_q(octaves: f32) -> f32 {
    1.0 / (2.0 * (std::f32::consts::LN_2 / 2.0 * octaves.max(0.01)).sinh())
}

/// A band pass's coefficients (b0, a1, a2; b1 is 0 and b2 is -b0), normalised by a0, at the
/// standard rate.
pub fn band_pass(freq: f32, q: f32) -> (f32, f32, f32) {
    band_pass_at(freq, q, SAMPLE_RATE as f32)
}

/// [`band_pass`] at sample rate `fs`.
pub fn band_pass_at(freq: f32, q: f32, fs: f32) -> (f32, f32, f32) {
    let w = std::f32::consts::TAU * freq.clamp(10.0, 0.45 * fs) / fs;
    let alpha = w.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    (alpha / a0, -2.0 * w.cos() / a0, (1.0 - alpha) / a0)
}

/// How unvoiced the modulator sounds, 0..1: its share of energy above the split (`high` over
/// `full`, two followers' levels) against a threshold that `sensitivity` lowers. A soft step,
/// so the noise fades in rather than switching.
pub fn unvoiced_share(high: f32, full: f32, sensitivity: f32) -> f32 {
    if full < 1e-6 {
        return 0.0;
    }
    let ratio = (high / full).clamp(0.0, 1.0);
    let thr = 0.65 - 0.55 * sensitivity.clamp(0.0, 1.0);
    ((ratio - thr) / 0.15 + 0.5).clamp(0.0, 1.0)
}

/// The bands' coefficients and states, side by side.
#[derive(Debug, Clone, Copy)]
struct Bank {
    b0: [f32; MAX_BANDS],
    a1: [f32; MAX_BANDS],
    a2: [f32; MAX_BANDS],
    z1: [f32; MAX_BANDS],
    z2: [f32; MAX_BANDS],
}

impl Default for Bank {
    fn default() -> Self {
        Self {
            b0: [0.0; MAX_BANDS],
            a1: [0.0; MAX_BANDS],
            a2: [0.0; MAX_BANDS],
            z1: [0.0; MAX_BANDS],
            z2: [0.0; MAX_BANDS],
        }
    }
}

impl Bank {
    fn tune(&mut self, k: usize, freq: f32, q: f32, fs: f32) {
        let (b0, a1, a2) = band_pass_at(freq, q, fs);
        self.b0[k] = b0;
        self.a1[k] = a1;
        self.a2[k] = a2;
    }

    /// Every band's response to one frame, into `out` (transposed direct form II).
    #[inline(always)]
    fn tick(&mut self, n: usize, x: f32, out: &mut [f32; MAX_BANDS]) {
        let (b0, a1, a2) = (&self.b0[..n], &self.a1[..n], &self.a2[..n]);
        let (z1, z2) = (&mut self.z1[..n], &mut self.z2[..n]);
        for k in 0..n {
            let y = b0[k] * x + z1[k];
            z1[k] = -a1[k] * y + z2[k];
            z2[k] = -b0[k] * x - a2[k] * y;
            out[k] = y;
        }
    }

    fn flush(&mut self) {
        for v in self.z1.iter_mut().chain(self.z2.iter_mut()) {
            flush(v);
        }
    }
}

#[derive(Debug, Clone)]
pub struct Vocoder {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: VocoderSettings,
    /// The modulator's pitch, for the tracking carrier, and the saw's step now.
    tracker: PitchTracker,
    track_step: f32,
    /// The carrier's own band levels (Enhance).
    c_env: crate::fx2::Floats<MAX_BANDS>,
    full_env: f32,
    /// How unvoiced the modulator was at the end of the last block.
    share: f32,
    modulator: Bank,
    carrier: [Bank; 2],
    env: crate::fx2::Floats<MAX_BANDS>,
    att: f32,
    rel: f32,
    noise: Noise,
    saw: f32,
    hi_lp: f32,
    hi_env: f32,
    gains: [f32; 2],
    makeup: f32,
}

/// polyBLEP: the correction near a saw's jump (`t` the phase, `dt` the step).
#[inline]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

impl Default for Vocoder {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Vocoder {
    /// A Vocoder for sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: VocoderSettings::default(),
            tracker: PitchTracker::at_rate(fs),
            track_step: 0.0,
            c_env: Default::default(),
            full_env: 0.0,
            share: 0.0,
            modulator: Bank::default(),
            carrier: Default::default(),
            env: Default::default(),
            att: 0.0,
            rel: 0.0,
            noise: Noise::default(),
            saw: 0.0,
            hi_lp: 0.0,
            hi_env: 0.0,
            gains: [0.0; 2],
            makeup: 0.0,
        }
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    fn gains(s: &VocoderSettings) -> [f32; 2] {
        let out = db_to_gain(s.output_db);
        [s.mix * out, (1.0 - s.mix) * out]
    }

    pub fn set(&mut self, s: &VocoderSettings) {
        if s.on && !self.s.on {
            let noise = self.noise;
            *self = Vocoder::at_rate(self.fs);
            self.noise = noise;
            self.gains = Self::gains(s);
        }
        self.tracker.range(s.track_low, s.track_high);
        let n = s.bands.clamp(8, MAX_BANDS as u32);
        let spacing = (s.high.max(s.low * 2.0) / s.low).log2() / (n - 1) as f32;
        let q = band_q(spacing * s.bw);
        let shift = (s.formant / 12.0).exp2();
        let fs = self.fs;
        for k in 0..n {
            let f = band_freq(s.low, s.high, n, k);
            self.modulator.tune(k as usize, f, q, fs);
            for c in &mut self.carrier {
                c.tune(k as usize, f * shift, q, fs);
            }
        }
        self.att = one_pole_at(1000.0 / (std::f32::consts::TAU * s.attack_ms), fs);
        self.rel = one_pole_at(1000.0 / (std::f32::consts::TAU * s.release_ms), fs);
        // A band's level against a full-band carrier's: narrower bands pass less, so make up
        // for the bandwidth each one covers.
        self.makeup = 2.0 * (1.0 / (spacing * s.bw).max(0.05)).sqrt().min(6.0);
        self.s = *s;
    }

    /// Enhance: the carrier's own band levels (followed on the left's bands, used for both) and
    /// each band divided by its level, so the carrier is flat. Kept out of line, off the hot
    /// path when Enhance is off.
    #[inline(never)]
    fn enhance(&mut self, follow: bool, nb: usize, c_out: &mut [f32; MAX_BANDS]) {
        if follow {
            for k in 0..nb {
                let level = c_out[k].abs();
                let a = if level > self.c_env.0[k] {
                    self.att
                } else {
                    self.rel
                };
                self.c_env.0[k] += a * (level - self.c_env.0[k]);
            }
        }
        for k in 0..nb {
            c_out[k] *= 0.3 / (self.c_env.0[k] + 1e-3);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len();
        let nb = s.bands as usize;
        let to = Self::gains(&s);
        let from = self.gains;
        let carrier = match (s.carrier, key) {
            (Carrier::External, None) => Carrier::Noise,
            (c, _) => c,
        };
        let fs = self.fs;
        let mut saw_step = note_hz(s.pitch) / fs;
        if self.track_step == 0.0 {
            self.track_step = (s.track_low * 2.0).min(s.track_high) / fs;
        }
        let a_hi = one_pole_at(4000.0, fs);
        // How unvoiced, from the followers' levels: once a block (they move over milliseconds),
        // glided across it.
        let share_from = self.share;
        let share_to = unvoiced_share(self.hi_env, self.full_env, s.sensitivity);
        self.share = share_to;
        let mut m_out = [0.0f32; MAX_BANDS];
        let mut c_out = [0.0f32; MAX_BANDS];
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let wet = from[0] + (to[0] - from[0]) * t;
            let dry = from[1] + (to[1] - from[1]) * t;
            let (l, r) = (left[i], right[i]);
            let m = 0.5 * (l + r);
            if carrier == Carrier::Tracking {
                if self.tracker.push(m) {
                    if let Some(hz) = self.tracker.pitch() {
                        self.track_step = hz / fs;
                    }
                }
                saw_step = self.track_step;
            }
            // Analyse: each band's level.
            self.modulator.tick(nb, m, &mut m_out);
            let mut mean = 0.0f32;
            for k in 0..nb {
                let level = m_out[k].abs();
                let a = if level > self.env.0[k] {
                    self.att
                } else {
                    self.rel
                };
                self.env.0[k] += a * (level - self.env.0[k]);
                mean += self.env.0[k];
            }
            mean /= nb as f32;
            // The carrier this frame.
            let (cl, cr) = match carrier {
                Carrier::Noise => (self.noise.sample(), self.noise.sample()),
                Carrier::Saw | Carrier::Tracking => {
                    let v = 2.0 * self.saw - 1.0 - poly_blep(self.saw, saw_step);
                    self.saw = (self.saw + saw_step).fract();
                    (v, v)
                }
                Carrier::External => {
                    let (kl, kr) = key.unwrap_or((&[], &[]));
                    (
                        kl.get(i).copied().unwrap_or(0.0),
                        kr.get(i).copied().unwrap_or(0.0),
                    )
                }
                Carrier::Modulator => (l, r),
            };
            let mut out = [0.0f32; 2];
            for (c, x) in [cl, cr].into_iter().enumerate() {
                self.carrier[c].tick(nb, x, &mut c_out);
                if s.enhance {
                    self.enhance(c == 0, nb, &mut c_out);
                }
                let mut sum = 0.0f32;
                for k in 0..nb {
                    let g = s.depth * self.env.0[k] + (1.0 - s.depth) * mean;
                    sum += g * c_out[k];
                }
                out[c] = sum * self.makeup;
            }
            // Unvoiced: noise where the modulator is a hiss rather than a tone.
            if s.unvoiced > 0.0 {
                self.hi_lp += a_hi * (m - self.hi_lp);
                let hi = (m - self.hi_lp).abs();
                let a = if hi > self.hi_env { self.att } else { self.rel };
                self.hi_env += a * (hi - self.hi_env);
                let full = m.abs();
                let a = if full > self.full_env {
                    self.att
                } else {
                    self.rel
                };
                self.full_env += a * (full - self.full_env);
                let share = share_from + (share_to - share_from) * t;
                let u = s.unvoiced * share * self.full_env * 2.0;
                out[0] += u * self.noise.sample();
                out[1] += u * self.noise.sample();
            }
            left[i] = out[0] * wet + l * dry;
            right[i] = out[1] * wet + r * dry;
        }
        self.gains = to;
        self.modulator.flush();
        for c in &mut self.carrier {
            c.flush();
        }
        for e in &mut self.env.0 {
            flush(e);
        }
        flush(&mut self.hi_lp);
        flush(&mut self.hi_env);
        flush(&mut self.full_env);
        for e in &mut self.c_env.0 {
            flush(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect()
    }

    fn energy(x: &[f32], f: f32) -> f32 {
        let w = std::f32::consts::TAU * f / FS;
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for v in x {
            let s0 = v + 2.0 * w.cos() * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2) / x.len() as f32
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(s: VocoderSettings, x: &[f32], key: Option<&[f32]>) -> Vec<f32> {
        let mut v = Vocoder::default();
        v.set(&s);
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        let mut i = 0;
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            let k = key.map(|k| (&k[i..i + a.len()], &k[i..i + a.len()]));
            v.process(a, b, k);
            i += a.len();
        }
        assert!(l.iter().all(|v| v.is_finite()));
        l
    }

    #[test]
    fn the_carrier_takes_the_modulators_spectrum() {
        // A modulator with energy at 500 Hz only: a noise carrier comes out strong at 500 Hz
        // and weak at 3 kHz.
        let m = sine(500.0, 0.5, 48_000);
        let s = VocoderSettings {
            on: true,
            bands: 32,
            ..Default::default()
        };
        let y = run(s, &m, None);
        let tail = &y[8000..];
        assert!(energy(tail, 500.0) > 30.0 * energy(tail, 3000.0));
        // A sensible level: within 12 dB of the input.
        let ratio = rms(tail) / rms(&m[8000..]);
        assert!(ratio > 0.25 && ratio < 4.0, "level {ratio}");
        // Silence in, silence out (the carrier gated by the modulator).
        let quiet = run(s, &vec![0.0; 9600], None);
        assert!(rms(&quiet[4800..]) < 1e-6);
    }

    #[test]
    fn external_carrier_comes_from_the_sidechain() {
        // The modulator at 1 kHz; the carrier a saw-rich chord from the key: the output keeps
        // the key's 1 kHz-ish partials, nothing of the modulator's own tone elsewhere.
        let m = sine(1000.0, 0.5, 48_000);
        let key: Vec<f32> = (0..48_000)
            .map(|i| {
                let t = i as f32 / FS;
                0.3 * ((std::f32::consts::TAU * 990.0 * t).sin()
                    + (std::f32::consts::TAU * 220.0 * t).sin())
            })
            .collect();
        let s = VocoderSettings {
            on: true,
            carrier: Carrier::External,
            bands: 40,
            ..Default::default()
        };
        let y = run(s, &m, Some(&key));
        let tail = &y[8000..];
        assert!(energy(tail, 990.0) > 30.0 * energy(tail, 220.0));
        // Without a key it falls back to noise rather than silence.
        let y = run(s, &m, None);
        assert!(rms(&y[8000..]) > 0.01);
    }

    #[test]
    fn bands_and_formants() {
        assert!((band_freq(100.0, 6400.0, 7, 3) - 800.0).abs() < 0.1);
        assert!(band_q(1.0) > 1.3 && band_q(1.0) < 1.5);
        let (b0, a1, a2) = band_pass(1000.0, 2.0);
        // Unity at the centre.
        let w = std::f32::consts::TAU * 1000.0 / FS;
        let (c, s2) = (w.cos(), w.sin());
        let (c2, s22) = ((2.0 * w).cos(), (2.0 * w).sin());
        let num = ((b0 - b0 * c2).powi(2) + (b0 * s22).powi(2)).sqrt();
        let den = ((1.0 + a1 * c + a2 * c2).powi(2) + (a1 * s2 + a2 * s22).powi(2)).sqrt();
        assert!((num / den - 1.0).abs() < 1e-3);
        // A saw carrier: its partials at the note's harmonics.
        let m: Vec<f32> = (0..48_000)
            .map(|i| 0.3 * ((i * 7919) % 1000) as f32 / 1000.0 - 0.15)
            .collect();
        let y = run(
            VocoderSettings {
                on: true,
                carrier: Carrier::Saw,
                pitch: 57.0, // 220 Hz
                ..Default::default()
            },
            &m,
            None,
        );
        assert!(energy(&y[8000..], 440.0) > 10.0 * energy(&y[8000..], 330.0));
        let mut v = [0.0f32; VOCODER_FLOATS];
        v[0] = 1.0;
        v[2] = 99.0;
        assert_eq!(VocoderSettings::from_floats(&v).unwrap().bands, 40);
    }

    #[test]
    fn the_tracking_carrier_follows_the_modulators_pitch() {
        // A modulator at 220 Hz (with harmonics): the tracking saw sits on 220 Hz, so the
        // output's energy is at its harmonics, not between them.
        let m: Vec<f32> = (0..48_000)
            .map(|i| {
                let t = i as f32 / FS;
                0.3 * (std::f32::consts::TAU * 220.0 * t).sin()
                    + 0.2 * (std::f32::consts::TAU * 440.0 * t).sin()
                    + 0.1 * (std::f32::consts::TAU * 660.0 * t).sin()
            })
            .collect();
        let y = run(
            VocoderSettings {
                on: true,
                carrier: Carrier::Tracking,
                bands: 32,
                ..Default::default()
            },
            &m,
            None,
        );
        let tail = &y[12_000..];
        assert!(energy(tail, 440.0) > 10.0 * energy(tail, 330.0));
        assert!(energy(tail, 220.0) > 10.0 * energy(tail, 275.0));
        let mut v = [0.0f32; VOCODER_FLOATS];
        v[1] = 4.0;
        v[15] = 100.0;
        v[16] = 120.0;
        let s = VocoderSettings::from_floats(&v).unwrap();
        assert_eq!(s.carrier, Carrier::Tracking);
        assert_eq!((s.track_low, s.track_high), (100.0, 150.0));
    }

    #[test]
    fn unvoiced_detection_lets_noise_through_only_for_hiss() {
        assert_eq!(unvoiced_share(0.0, 0.0, 1.0), 0.0);
        assert_eq!(unvoiced_share(0.05, 1.0, 0.5), 0.0);
        assert_eq!(unvoiced_share(0.9, 1.0, 0.5), 1.0);
        assert!(unvoiced_share(0.3, 1.0, 1.0) > unvoiced_share(0.3, 1.0, 0.0));
        // A low tone through a saw carrier: unvoiced adds (almost) nothing. A hiss: noise.
        let s = VocoderSettings {
            on: true,
            carrier: Carrier::Saw,
            unvoiced: 1.0,
            ..Default::default()
        };
        let tone = sine(200.0, 0.5, 24_000);
        let mut n = Noise(3);
        let mut hp = 0.0f32;
        let hiss: Vec<f32> = (0..24_000)
            .map(|_| {
                let x = n.sample();
                let y = x - hp;
                hp = x;
                0.3 * y
            })
            .collect();
        let with =
            |x: &[f32], u: f32| rms(&run(VocoderSettings { unvoiced: u, ..s }, x, None)[8000..]);
        assert!(with(&tone, 1.0) < 1.1 * with(&tone, 0.0));
        assert!(with(&hiss, 1.0) > 1.5 * with(&hiss, 0.0));
    }

    #[test]
    fn enhance_evens_out_a_dull_carrier() {
        // An external carrier that is loud low and quiet high: with Enhance the high band
        // the modulator asks for comes through far stronger.
        let m = sine(4000.0, 0.5, 48_000);
        let key: Vec<f32> = (0..48_000)
            .map(|i| {
                let t = i as f32 / FS;
                0.5 * (std::f32::consts::TAU * 200.0 * t).sin()
                    + 0.005 * (std::f32::consts::TAU * 4000.0 * t).sin()
            })
            .collect();
        let s = VocoderSettings {
            on: true,
            carrier: Carrier::External,
            bands: 32,
            ..Default::default()
        };
        let plain = run(s, &m, Some(&key));
        let even = run(VocoderSettings { enhance: true, ..s }, &m, Some(&key));
        assert!(energy(&even[12_000..], 4000.0) > 10.0 * energy(&plain[12_000..], 4000.0));
    }

    #[test]
    fn the_numbers_come_back_as_its_settings() {
        let v = VocoderSettings {
            on: true,
            carrier: Carrier::External,
            bands: 32,
            ..Default::default()
        };
        let f = vocoder_floats(&v, Some(1));
        assert_eq!(VocoderSettings::from_floats(&f), Some(v));
        assert_eq!(carrier_key(&f), Some(1));
    }

    #[test]
    fn carrier_numbers_past_the_sidechains_name_none() {
        let at = |x: f32| {
            let mut v = [0.0; FLOATS];
            v[VOCODER_FLOATS] = x;
            carrier_key(&v)
        };
        assert_eq!(at(-1.0), None);
        assert_eq!(at(0.0), None);
        assert_eq!(at(1.0), Some(0));
        assert_eq!(at(crate::routing::SIDECHAINS as f32), Some(3));
        assert_eq!(at(crate::routing::SIDECHAINS as f32 + 1.0), None);
        assert_eq!(at(f32::NAN), None);
    }
}
