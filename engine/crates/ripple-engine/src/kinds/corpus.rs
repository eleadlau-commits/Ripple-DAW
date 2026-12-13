//! Corpus: the sound passing through excites a resonating body: a beam, a marimba bar, a
//! string, a membrane, a plate, a pipe or a tube.
//!
//! Modal synthesis: each body is a bank of up to [`MODES`] two-pole resonators, one per mode of
//! vibration, at the body's mode frequencies (J.-M. Adrien, "The missing link: modal synthesis",
//! in *Representations of Musical Signals*, MIT Press 1991; J. O. Smith, *Physical Audio Signal
//! Processing*, CCRMA 2010, "Modal Representation"). The ratios are the textbook ones: a string
//! and a tube are harmonic; a free beam follows `((2n+1)/3.0112)²` (its first roots, 3.0112 and
//! 4.9994, exact); a marimba bar is cut so its first overtones sit at 4 and about 9.2 times the
//! fundamental; a closed pipe has odd harmonics (its `opening` lets the even ones in); a
//! circular membrane's modes are the zeros of the Bessel functions; a simply supported
//! rectangular plate's are `m² + (n/a)²` for its aspect ratio `a` (N. H. Fletcher and T. D.
//! Rossing, *The Physics of Musical Instruments*, 2nd ed., Springer 1998, ch. 2-3).
//!
//! Where it is struck (`hit`) and where it is heard (`listen`, for each side) weight each mode
//! by the mode's shape there, so moving them changes the colour; `material` makes the high modes
//! die sooner (wood) or ring as long as the low ones (metal); `inharmonic` stretches or squeezes
//! the overtones; `brightness` tilts their levels. Each resonator is normalised so noise through
//! it comes out at the same level whatever its decay. One bank serves both sides (the input is
//! summed to mono, as a body is struck in one place); the left and right pickups read it at
//! their own positions. The modes sit in plain arrays the compiler runs side by side (SIMD), and
//! their coefficients are worked out when a setting changes, never per sample.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::{svf_k, FilterKind, Svf, SvfCoefs};
use crate::fx::db_to_gain;
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::svf::svf_g_at;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 27;
/// How many numbers its settings take.
pub const FLOATS: usize = CORPUS_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/corpus.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 27,
    key: "corpus",
    name: "Corpus",
    role: Role::Audio,
    about: "Makes the sound ring like a physical body: a beam, a marimba bar, a string, a membrane, a plate, a pipe or a tube. Tune it to a note, then set its decay, material and where it is struck.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("body", "Body", &["beam", "marimba", "string", "membrane", "plate", "pipe", "tube"], 0),
        Field::log("freq", "Tune", 20.0, 4000.0, 220.0, "Hz")
            .param("Corpus tune"),
        Field::linear("fine", "Fine", -50.0, 50.0, 0.0, ""),
        Field::linear("decay", "Decay", 0.0, 1.0, 0.5, "")
            .param("Corpus decay"),
        Field::linear("material", "Material", 0.0, 1.0, 0.3, "")
            .param("Corpus material"),
        Field::linear("inharmonic", "Inharmonics", -1.0, 1.0, 0.0, "")
            .param("Corpus inharmonics"),
        Field::linear("ratio", "Ratio", 0.0, 1.0, 0.5, ""),
        Field::linear("hit", "Hit", 0.0, 1.0, 0.3, "")
            .param("Corpus hit"),
        Field::linear("listenL", "Listen l", 0.0, 1.0, 0.2, ""),
        Field::linear("listenR", "Listen r", 0.0, 1.0, 0.7, ""),
        Field::linear("brightness", "Brightness", -1.0, 1.0, 0.0, "")
            .param("Corpus brightness"),
        Field::linear("bleed", "Bleed", 0.0, 1.0, 0.0, ""),
        Field::linear("filterFreq", "Filter freq", 50.0, 16000.0, 1000.0, ""),
        Field::linear("filterWidth", "Filter width", 0.5, 10.0, 10.0, ""),
        Field::linear("gain", "Gain", -36.0, 24.0, -15.0, ""),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "")
            .param("Corpus dry/wet"),
    ],
    param_order: &["freq", "decay", "material", "hit", "brightness", "inharmonic", "mix"],
    presets: &[
        ("Marimba Body", &[("body", Value::Name("marimba")), ("freq", Value::Num(440.0)), ("decay", Value::Num(0.45)), ("material", Value::Num(0.7)), ("mix", Value::Num(0.6))]),
        ("Steel Plate", &[("body", Value::Name("plate")), ("freq", Value::Num(180.0)), ("decay", Value::Num(0.7)), ("material", Value::Num(0.05))]),
        ("Tuned String", &[("body", Value::Name("string")), ("freq", Value::Num(110.0)), ("decay", Value::Num(0.6)), ("hit", Value::Num(0.15))]),
        ("Drum Membrane", &[("body", Value::Name("membrane")), ("freq", Value::Num(90.0)), ("decay", Value::Num(0.35)), ("mix", Value::Num(0.7))]),
        ("Hollow Tube", &[("body", Value::Name("tube")), ("freq", Value::Num(330.0)), ("decay", Value::Num(0.5))]),
    ],
    round_trip: Some(|v| {
        CorpusSettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "corpus", FLOATS, Role::Audio, |m| {
    Box::new(CorpusUnit(Corpus::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Corpus as the free chain runs it.
#[derive(Default)]
pub struct CorpusUnit(Corpus);

impl Unit for CorpusUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = CorpusSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        self.0.tail()
    }
}

// ---- The DSP ----

/// The standard rate.
const FS: f32 = SAMPLE_RATE as f32;
/// How many numbers [`CorpusSettings::from_floats`] reads.
pub const CORPUS_FLOATS: usize = 17;
/// The most modes a body rings with.
pub const MODES: usize = 24;

/// The bodies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Body {
    #[default]
    Beam,
    Marimba,
    String,
    Membrane,
    Plate,
    Pipe,
    Tube,
}

impl Body {
    pub const ALL: [Body; 7] = [
        Body::Beam,
        Body::Marimba,
        Body::String,
        Body::Membrane,
        Body::Plate,
        Body::Pipe,
        Body::Tube,
    ];

    pub fn from_index(i: u32) -> Self {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CorpusSettings {
    pub on: bool,
    pub body: Body,
    /// The fundamental (Hz, 20..4000) and cents (-50..50).
    pub freq: f32,
    pub fine: f32,
    /// How long it rings, 0..1 (about 20 ms to 12 s), and how much sooner the high modes die.
    pub decay: f32,
    pub material: f32,
    /// Stretches (+) or squeezes (−) the overtones, -1..1.
    pub inharmonic: f32,
    /// A plate's aspect ratio, a membrane's tension spread, a pipe's opening: 0..1.
    pub ratio: f32,
    /// Where it is struck and where each side hears it, 0..1 along the body.
    pub hit: f32,
    pub listen_l: f32,
    pub listen_r: f32,
    /// The overtones' tilt, -1..1.
    pub brightness: f32,
    /// The input passed straight to the output with the body, 0..1.
    pub bleed: f32,
    /// The band-pass on the input: centre (Hz) and width (octaves; 10: open).
    pub filter_freq: f32,
    pub filter_width: f32,
    pub gain_db: f32,
    pub mix: f32,
}

impl Default for CorpusSettings {
    fn default() -> Self {
        Self {
            on: false,
            body: Body::Beam,
            freq: 220.0,
            fine: 0.0,
            decay: 0.5,
            material: 0.3,
            inharmonic: 0.0,
            ratio: 0.5,
            hit: 0.3,
            listen_l: 0.2,
            listen_r: 0.7,
            brightness: 0.0,
            bleed: 0.0,
            filter_freq: 1000.0,
            filter_width: 10.0,
            // Level-matched (E1): a body rings far louder than what strikes it, so the wet
            // sound starts well down and a pad passes at about its own level.
            gain_db: -15.0,
            mix: 0.5,
        }
    }
}

impl CorpusSettings {
    /// on, body (beam marimba string membrane plate pipe tube), freq (Hz), fine (cents), decay,
    /// material, inharmonic, ratio, hit, listen L, listen R, brightness, bleed, filter freq (Hz),
    /// filter width (octaves), gain (dB), mix.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < CORPUS_FLOATS {
            return None;
        }
        let u = |x: f32| x.clamp(0.0, 1.0);
        Some(Self {
            on: v[0] != 0.0,
            body: Body::from_index(v[1].max(0.0) as u32),
            freq: v[2].clamp(20.0, 4000.0),
            fine: v[3].clamp(-50.0, 50.0),
            decay: u(v[4]),
            material: u(v[5]),
            inharmonic: v[6].clamp(-1.0, 1.0),
            ratio: u(v[7]),
            hit: u(v[8]),
            listen_l: u(v[9]),
            listen_r: u(v[10]),
            brightness: v[11].clamp(-1.0, 1.0),
            bleed: u(v[12]),
            filter_freq: v[13].clamp(50.0, 16_000.0),
            filter_width: v[14].clamp(0.5, 10.0),
            gain_db: v[15].clamp(-36.0, 24.0),
            mix: u(v[16]),
        })
    }

    pub fn to_floats(&self) -> [f32; CORPUS_FLOATS] {
        [
            self.on as u32 as f32,
            self.body as u32 as f32,
            self.freq,
            self.fine,
            self.decay,
            self.material,
            self.inharmonic,
            self.ratio,
            self.hit,
            self.listen_l,
            self.listen_r,
            self.brightness,
            self.bleed,
            self.filter_freq,
            self.filter_width,
            self.gain_db,
            self.mix,
        ]
    }

    /// The decay (0..1) as the fundamental's T60, seconds: 20 ms to 12 s on a log scale.
    pub fn t60(&self) -> f32 {
        0.02 * (600.0f32).powf(self.decay)
    }
}

/// The first zeros of the Bessel functions J_mn, over the first (2.4048): a circular
/// membrane's mode ratios, in order.
const MEMBRANE: [f32; MODES] = [
    1.0, 1.5933, 2.1355, 2.2954, 2.6531, 2.9173, 3.1555, 3.5001, 3.5985, 3.6475, 4.0589, 4.1317,
    4.2304, 4.6010, 4.8077, 4.9028, 5.1300, 5.4126, 5.4523, 5.5233, 5.6476, 5.9772, 6.0578, 6.1529,
];

/// A body's mode ratios (fundamental 1) and, per mode, a pair (a, b) for its shape along the
/// body: `sin(π a x + b)`. `ratio` is the body's extra setting.
pub fn body_modes(body: Body, ratio: f32) -> ([f32; MODES], [(f32, f32); MODES]) {
    let mut r = [0.0f32; MODES];
    let mut shape = [(1.0f32, 0.0f32); MODES];
    match body {
        Body::String | Body::Tube | Body::Pipe => {
            for (k, v) in r.iter_mut().enumerate() {
                *v = (k + 1) as f32;
                shape[k] = ((k + 1) as f32, 0.0);
            }
        }
        Body::Beam => {
            for (k, v) in r.iter_mut().enumerate() {
                let beta = match k {
                    0 => 3.0112,
                    1 => 4.9994,
                    _ => (2 * k + 3) as f32,
                };
                *v = (beta / 3.0112f32).powi(2);
                shape[k] = ((k + 1) as f32, 0.25 * std::f32::consts::PI * (k % 2) as f32);
            }
        }
        Body::Marimba => {
            for (k, v) in r.iter_mut().enumerate() {
                *v = match k {
                    0 => 1.0,
                    1 => 3.99,
                    2 => 9.2,
                    _ => 1.02 * ((k + 1) * (k + 1)) as f32,
                };
                shape[k] = ((k + 1) as f32, 0.0);
            }
        }
        Body::Membrane => {
            // The ratio spreads the modes a little (an uneven tension).
            let p = 0.85 + 0.3 * ratio;
            for (k, v) in r.iter_mut().enumerate() {
                *v = MEMBRANE[k].powf(p);
                shape[k] = (1.0 + 0.61 * k as f32, 0.37 * k as f32);
            }
        }
        Body::Plate => {
            // A rectangle with sides 1 : a (a from 0.5 to 2): the lowest MODES of m² + (n/a)².
            let a = (2.0f32).powf(2.0 * ratio - 1.0);
            let mut cand = [(0.0f32, 0u8, 0u8); 64];
            let mut i = 0;
            for m in 1..=8u8 {
                for n in 1..=8u8 {
                    let f = (m * m) as f32 + (n as f32 / a).powi(2);
                    cand[i] = (f, m, n);
                    i += 1;
                }
            }
            // Insertion sort (no allocation: this may run on the audio thread).
            for i in 1..cand.len() {
                let mut j = i;
                while j > 0 && cand[j - 1].0 > cand[j].0 {
                    cand.swap(j - 1, j);
                    j -= 1;
                }
            }
            let base = cand[0].0;
            for k in 0..MODES {
                let (f, m, n) = cand[k];
                r[k] = f / base;
                shape[k] = (m as f32, 0.5 * std::f32::consts::PI * (n % 2) as f32 * 0.5);
            }
        }
    }
    (r, shape)
}

/// A two-pole resonator's coefficients at `freq` (Hz) ringing for `t60` seconds, normalised so
/// white noise through it comes out at unit variance: `(2R cos ω, R², gain)`.
pub fn resonator(freq: f32, t60: f32) -> (f32, f32, f32) {
    resonator_at(freq, t60, FS)
}

/// [`resonator`] at the sample rate `fs`.
pub fn resonator_at(freq: f32, t60: f32, fs: f32) -> (f32, f32, f32) {
    let w = std::f32::consts::TAU * freq / fs;
    let r = (10f32).powf(-3.0 / (t60.max(1e-3) * fs));
    let gain = (2.0 * (1.0 - r * r)).sqrt() * w.sin();
    (2.0 * r * w.cos(), r * r, gain)
}

#[derive(Debug, Clone)]
pub struct Corpus {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: CorpusSettings,
    /// Per mode: the recursion's coefficients, input gain, the two pickups' weights, and state.
    c1: [f32; MODES],
    c2: [f32; MODES],
    b: [f32; MODES],
    pl: [f32; MODES],
    pr: [f32; MODES],
    y1: [f32; MODES],
    y2: [f32; MODES],
    filter: [Svf; 2],
    hp: SvfCoefs,
    lp: SvfCoefs,
    open: bool,
}

impl Default for Corpus {
    fn default() -> Self {
        Self::at_rate(FS)
    }
}

impl Corpus {
    /// A Corpus for sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut c = Self {
            fs,
            s: CorpusSettings::default(),
            c1: [0.0; MODES],
            c2: [0.0; MODES],
            b: [0.0; MODES],
            pl: [0.0; MODES],
            pr: [0.0; MODES],
            y1: [0.0; MODES],
            y2: [0.0; MODES],
            filter: [Svf::default(); 2],
            hp: SvfCoefs::new(svf_g_at(20.0, fs), svf_k(0.0)),
            lp: SvfCoefs::new(svf_g_at(20_000.0, fs), svf_k(0.0)),
            open: true,
        };
        c.set(&CorpusSettings::default());
        c
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    /// Frames it rings on after its input stops.
    pub fn tail(&self) -> u64 {
        if self.s.on {
            (self.s.t60() * self.fs) as u64
        } else {
            0
        }
    }

    pub fn set(&mut self, s: &CorpusSettings) {
        let body_changed = s.body != self.s.body;
        self.s = *s;
        let (ratios, shapes) = body_modes(s.body, s.ratio);
        let f0 = s.freq * (s.fine / 1200.0).exp2();
        let t60 = s.t60();
        // Tubes lose their highs to the air at the open ends.
        let material = match s.body {
            Body::Tube => (s.material + 0.4).min(1.0),
            _ => s.material,
        };
        let pi = std::f32::consts::PI;
        let fs = self.fs;
        let mut total = 0.0;
        for k in 0..MODES {
            let ratio = ratios[k] * ratios[k].powf(0.12 * s.inharmonic);
            let f = f0 * ratio;
            if f > 0.45 * fs {
                self.c1[k] = 0.0;
                self.c2[k] = 0.0;
                self.b[k] = 0.0;
                self.pl[k] = 0.0;
                self.pr[k] = 0.0;
                continue;
            }
            let t = t60 * ratio.powf(-1.5 * material);
            let (c1, c2, g) = resonator_at(f, t, fs);
            let (a, b) = shapes[k];
            let at = |x: f32| (pi * a * (0.02 + 0.96 * x) + b).sin();
            let mut level = ratio.powf(0.6 * s.brightness - 0.5) * at(s.hit);
            if s.body == Body::Pipe && k % 2 == 1 {
                level *= s.ratio;
            }
            self.c1[k] = c1;
            self.c2[k] = c2;
            self.b[k] = g * level;
            self.pl[k] = at(s.listen_l);
            self.pr[k] = at(s.listen_r);
            total += level * level;
        }
        // The modes together at a steady level whatever their number and weights.
        let norm = 1.0 / total.sqrt().max(1e-3);
        for b in &mut self.b {
            *b *= norm;
        }
        if body_changed {
            self.y1 = [0.0; MODES];
            self.y2 = [0.0; MODES];
        }
        self.open = s.filter_width >= 9.99;
        let half = (0.5 * s.filter_width).exp2();
        self.hp = SvfCoefs::new(svf_g_at(s.filter_freq / half, fs), svf_k(0.1));
        self.lp = SvfCoefs::new(
            svf_g_at((s.filter_freq * half).min(0.45 * fs), fs),
            svf_k(0.1),
        );
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let gain = db_to_gain(s.gain_db);
        let (dry, wet) = (1.0 - s.mix, s.mix);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mut x = 0.5 * (*l + *r);
            if !self.open {
                let h = self.filter[0].tick(&self.hp, FilterKind::HighPass, x);
                x = self.filter[1].tick(&self.lp, FilterKind::LowPass, h);
            }
            let (mut ol, mut or) = (0.0f32, 0.0f32);
            for k in 0..MODES {
                let y = self.c1[k] * self.y1[k] - self.c2[k] * self.y2[k] + self.b[k] * x;
                self.y2[k] = self.y1[k];
                self.y1[k] = y;
                ol += self.pl[k] * y;
                or += self.pr[k] * y;
            }
            let bleed = s.bleed * x;
            *l = *l * dry + (ol * gain + bleed) * wet;
            *r = *r * dry + (or * gain + bleed) * wet;
        }
        for v in self.y1.iter_mut().chain(self.y2.iter_mut()) {
            if !v.is_finite() || v.abs() < 1e-20 {
                *v = 0.0;
            }
        }
        for f in &mut self.filter {
            f.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The magnitude of `x` at `freq` (a single DFT bin, Hann-windowed).
    fn level_at(x: &[f32], freq: f32) -> f32 {
        let n = x.len() as f32;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
            let p = std::f64::consts::TAU * freq as f64 * i as f64 / FS as f64;
            re += (v * w) as f64 * p.cos();
            im += (v * w) as f64 * p.sin();
        }
        (re * re + im * im).sqrt() as f32
    }

    /// The body's answer to a click, left side.
    fn strike(s: CorpusSettings, frames: usize) -> Vec<f32> {
        let mut c = Corpus::default();
        c.set(&s);
        let mut l = vec![0.0; frames];
        l[0] = 1.0;
        let mut r = l.clone();
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            c.process(bl, br);
        }
        l
    }

    fn peak(x: &[f32], lo: f32, hi: f32) -> f32 {
        let mut best = (lo, 0.0);
        let mut f = lo;
        while f <= hi {
            let m = level_at(x, f);
            if m > best.1 {
                best = (f, m);
            }
            f += 1.0;
        }
        best.0
    }

    #[test]
    fn a_body_rings_at_its_tuning() {
        for body in Body::ALL {
            let s = CorpusSettings {
                on: true,
                body,
                freq: 220.0,
                decay: 0.6,
                hit: 0.5,
                listen_l: 0.5,
                mix: 1.0,
                ..Default::default()
            };
            let out = strike(s, 24_000);
            // The fundamental is the strongest partial near it.
            let f = peak(&out, 150.0, 300.0);
            assert!((f - 220.0).abs() <= 2.0, "{body:?}: {f}");
        }
        // Fine tuning: +50 cents.
        let s = CorpusSettings {
            on: true,
            body: Body::String,
            freq: 440.0,
            fine: 50.0,
            decay: 0.6,
            mix: 1.0,
            ..Default::default()
        };
        let f = peak(&strike(s, 24_000), 400.0, 500.0);
        assert!((f - 452.9).abs() <= 2.0, "{f}");
    }

    #[test]
    fn overtones_follow_the_body() {
        let s = CorpusSettings {
            on: true,
            body: Body::Beam,
            freq: 200.0,
            decay: 0.7,
            material: 0.0,
            hit: 0.37,
            listen_l: 0.13,
            mix: 1.0,
            ..Default::default()
        };
        let out = strike(s, 48_000);
        let f = peak(&out, 450.0, 650.0);
        assert!((f - 551.2).abs() <= 3.0, "beam's second mode: {f}");
        let out = strike(
            CorpusSettings {
                body: Body::Membrane,
                ..s
            },
            48_000,
        );
        let f = peak(&out, 280.0, 360.0);
        assert!((f - 318.7).abs() <= 3.0, "membrane's second mode: {f}");
        // A closed pipe (opening 0) has no second harmonic.
        let pipe = strike(
            CorpusSettings {
                body: Body::Pipe,
                ratio: 0.0,
                ..s
            },
            48_000,
        );
        assert!(level_at(&pipe, 400.0) < 0.05 * level_at(&pipe, 600.0));
    }

    #[test]
    fn decay_sets_how_long_it_rings() {
        let energy = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        let s = CorpusSettings {
            on: true,
            body: Body::String,
            mix: 1.0,
            ..Default::default()
        };
        let short = strike(CorpusSettings { decay: 0.2, ..s }, 48_000);
        let long = strike(CorpusSettings { decay: 0.8, ..s }, 48_000);
        let ratio = |x: &[f32]| energy(&x[24_000..]) / energy(&x[..24_000]);
        assert!(ratio(&long) > 100.0 * ratio(&short));
        assert!(long.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn modes_past_nyquist_are_left_out() {
        let mut c = Corpus::default();
        c.set(&CorpusSettings {
            on: true,
            body: Body::Marimba,
            freq: 4000.0,
            ..Default::default()
        });
        assert!(c.b[5..].iter().all(|&b| b == 0.0));
        assert!(c.b[0] != 0.0);
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let s = CorpusSettings {
            on: true,
            body: Body::Plate,
            ..Default::default()
        };
        assert_eq!(CorpusSettings::from_floats(&s.to_floats()), Some(s));
    }

    /// A pad: a minor chord of saws through a gentle low-pass, peaking near 0.31 (as the demo
    /// song's Pad does).
    fn pad(frames: usize) -> Vec<f32> {
        let notes = [57.0f32, 60.0, 64.0, 69.0];
        let mut lp = 0.0f32;
        let a = 1.0 - (-std::f32::consts::TAU * 2000.0 / FS).exp();
        let mut x: Vec<f32> = (0..frames)
            .map(|i| {
                let v: f32 = notes
                    .iter()
                    .map(|n| {
                        let f = 440.0 * ((n - 69.0) / 12.0).exp2();
                        2.0 * (i as f32 * f / FS).fract() - 1.0
                    })
                    .sum();
                lp += a * (v - lp);
                lp
            })
            .collect();
        let p = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        for v in &mut x {
            *v *= 0.31 / p;
        }
        x
    }

    /// E1: at its defaults Corpus leaves a pad about as loud as it came in (it raised it
    /// 14 dB before).
    #[test]
    fn the_defaults_are_level_matched() {
        for body in Body::ALL {
            let mut c = Corpus::default();
            c.set(&CorpusSettings {
                on: true,
                body,
                ..Default::default()
            });
            let mut l = pad(96_000);
            let mut r = l.clone();
            for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
                c.process(a, b);
            }
            let p = l[24_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let db = 20.0 * (p / 0.31).log10();
            eprintln!("{body:?}: {db:.1} dB");
            assert!(db.abs() < 4.0, "{body:?}: {db:.1} dB");
        }
    }
}
