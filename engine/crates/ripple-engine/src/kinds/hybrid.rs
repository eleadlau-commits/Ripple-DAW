//! Hybrid Reverb: a convolution reverb whose impulse responses are made here, from a few
//! numbers (no recorded spaces are shipped), blended with the algorithmic reverb.
//!
//! The responses are built the way such spaces sound (published descriptions; no code or
//! recordings were copied):
//! * early reflections: a handful of discrete taps whose spacing and level follow the room's
//!   size, different per ear, as in Moorer's "About this reverberation business" (Computer
//!   Music Journal 3(2), 1979) and Schroeder's early-reflection model;
//! * the late tail: decaying noise, split into three bands each with its own reverb time
//!   (the highs dying faster as damping rises), which is how a diffuse field behaves
//!   (Jot, "An analysis/synthesis approach to real-time artificial reverberation", ICASSP
//!   1992; Välimäki, Parker, Savioja, Smith & Abel, "Fifty years of artificial reverberation",
//!   IEEE TASLP 20(5), 2012, section on convolution with synthetic responses); each ear has its
//!   own noise, so mono sources come out wide;
//! * the build-up of density (a soft attack) differs by kind: halls and cathedrals swell,
//!   plates are dense at once, a gated reverb holds then stops.
//!
//! The response is made and transformed on the control side ([`HybridMemory::new`]); changing
//! the kind, decay, size or damping makes a new one. Pre-delay, the blend, the wet EQ, width and
//! mix change at once.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Memory, Role, Unit};
use crate::convolution::{Convolver, HOP};
use crate::fx::{db_to_gain, Biquad, Coefs, Reverb, ReverbSettings};
use crate::fx2::Noise;
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::interp::ring_for;
use ripple_dsp::smooth::one_pole_at;
use std::any::Any;
use std::sync::atomic::{AtomicUsize, Ordering};

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 21;
/// How many numbers its settings take.
pub const FLOATS: usize = HYBRID_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/hybrid.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 21,
    key: "hybrid",
    name: "Hybrid Reverb",
    role: Role::Audio,
    about: "A convolution reverb blended with the algorithmic one. Pick a space (hall, room, plate, chamber, cathedral or gated) and its decay, size and damping, or load your own impulse response. Blend sets the mix of the two.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("space", "Space", &["hall", "room", "plate", "chamber", "cathedral", "gated", "user"], 0),
        Field::linear("decay", "Decay", 0.2, 6.0, 2.5, ""),
        Field::linear("size", "Size", 0.0, 1.0, 0.6, ""),
        Field::linear("damp", "Damp", 0.0, 1.0, 0.4, ""),
        Field::linear("predelay", "Hybrid pre-delay", 0.0, 300.0, 10.0, "ms")
            .param("Hybrid pre-delay"),
        Field::linear("width", "Width", 0.0, 1.5, 1.0, ""),
        Field::linear("lowCut", "Low cut", 20.0, 2000.0, 80.0, ""),
        Field::linear("highCut", "High cut", 1000.0, 20000.0, 16000.0, ""),
        Field::linear("blend", "Hybrid blend", 0.0, 1.0, 0.0, "")
            .param("Hybrid blend"),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.3, "")
            .param("Hybrid dry/wet"),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, ""),
    ],
    presets: &[
        ("Concert Hall", &[("space", Value::Name("hall")), ("decay", Value::Num(2.8)), ("size", Value::Num(0.75)), ("predelay", Value::Num(25.0)), ("mix", Value::Num(0.3))]),
        ("Small Room", &[("space", Value::Name("room")), ("decay", Value::Num(0.7)), ("size", Value::Num(0.3)), ("damp", Value::Num(0.5)), ("mix", Value::Num(0.25))]),
        ("Bright Plate", &[("space", Value::Name("plate")), ("decay", Value::Num(1.8)), ("damp", Value::Num(0.15)), ("mix", Value::Num(0.3))]),
        ("Cathedral", &[("space", Value::Name("cathedral")), ("decay", Value::Num(5.5)), ("size", Value::Num(1.0)), ("predelay", Value::Num(60.0)), ("blend", Value::Num(0.3)), ("mix", Value::Num(0.35))]),
        ("Gated Drums", &[("space", Value::Name("gated")), ("decay", Value::Num(1.0)), ("size", Value::Num(0.5)), ("mix", Value::Num(0.4))]),
        ("Your Own Space", &[("space", Value::Name("user")), ("decay", Value::Num(2.0)), ("mix", Value::Num(0.3))]),
    ],
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]). Its impulse response follows its
/// settings ([`MEMORY`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "hybrid", FLOATS, Role::Audio, |m| {
    Box::new(HybridUnit(Hybrid::at_rate(m.sample_rate)))
})
.memory(MEMORY)
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// A Hybrid Reverb's impulse response follows its settings: [`crate::chain::memory_key`] says
/// when new settings need new buffers, [`crate::chain::memory`] makes them
/// ([`crate::Controller::send`] sends them by [`crate::Command::SetDeviceMemory`]). They are made
/// at the engine's rate ([`Memory::make`] takes no rate; [`HybridMemory::new_at`] makes them at
/// any other).
pub const MEMORY: Memory = Memory {
    key: memory_key,
    make: memory,
};

/// Hybrid Reverb: its impulse response and reverbs come with [`MEMORY`].
#[derive(Default)]
pub struct HybridUnit(Hybrid);

impl Unit for HybridUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = HybridSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        self.0.tail()
    }
    fn give(&mut self, m: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        match m.downcast::<HybridMemory>() {
            Ok(h) => self.0.give(h).map(|old| old as Box<dyn Any + Send>),
            Err(m) => Some(m),
        }
    }
}

/// The numbers the kind reads for these settings (the inverse of `from_floats`).
pub fn hybrid_floats(s: &HybridSettings) -> [f32; FLOATS] {
    [
        s.on as u32 as f32,
        s.kind as u32 as f32,
        s.decay,
        s.size,
        s.damp,
        s.predelay_ms,
        s.width,
        s.low_cut,
        s.high_cut,
        s.blend,
        s.mix,
        s.output_db,
    ]
}

/// What a Hybrid Reverb with these numbers has its buffers made for: new buffers are needed
/// when it changes.
fn memory_key(v: &[f32]) -> Option<u64> {
    let s = HybridSettings::from_floats(&crate::chain::clean::<FLOATS>(v))?;
    // A user response doesn't follow the settings: only leaving it (or coming to it) renews.
    if s.kind == IrKind::User {
        return Some(IrKind::User as u64);
    }
    let k = IrKey::of(&s);
    let mut h = k.kind as u64;
    for x in [k.decay, k.size, k.damp] {
        h = h.wrapping_mul(0x0100_0000_01b3) ^ x.to_bits() as u64;
    }
    Some(h)
}

/// Spreads the convolvers' big transforms over the blocks: each new one starts a step on.
static STAGGER: AtomicUsize = AtomicUsize::new(0);

/// The buffers a Hybrid Reverb needs for these numbers (made here: allocates).
fn memory(v: &[f32]) -> Option<Box<dyn Any + Send>> {
    let s = HybridSettings::from_floats(&crate::chain::clean::<FLOATS>(v))?;
    let stagger = STAGGER.fetch_add(1, Ordering::Relaxed);
    if s.kind == IrKind::User {
        return Some(Box::new(HybridMemory::silent(stagger)));
    }
    Some(Box::new(HybridMemory::new(&IrKey::of(&s), stagger)))
}

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;
pub const HYBRID_FLOATS: usize = 12;
/// The longest response, seconds.
pub const IR_MAX_S: f32 = 6.0;
/// The pre-delay line, a power of two (341 ms).
const PRE: usize = 1 << 14;
const CHUNK: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IrKind {
    #[default]
    Hall,
    Room,
    Plate,
    Chamber,
    Cathedral,
    Gated,
    /// A response of the song's own (a WAV kept in the project, converted to 48 kHz): given to
    /// the device by [`crate::Controller::device_ir`]; until then it is silent.
    User,
}

impl IrKind {
    pub const ALL: [IrKind; 7] = [
        IrKind::Hall,
        IrKind::Room,
        IrKind::Plate,
        IrKind::Chamber,
        IrKind::Cathedral,
        IrKind::Gated,
        IrKind::User,
    ];

    pub fn from_index(i: u32) -> IrKind {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }

    /// Early reflections: how many, over what span (s, at size 1), and their level; the
    /// attack (s); how much brighter or darker the tail is.
    fn shape(self) -> (usize, f32, f32, f32, f32) {
        match self {
            IrKind::Hall => (14, 0.09, 0.5, 0.035, 0.0),
            IrKind::Room => (10, 0.04, 0.7, 0.006, 0.1),
            IrKind::Plate => (0, 0.0, 0.0, 0.002, 0.35),
            IrKind::Chamber => (12, 0.06, 0.6, 0.015, 0.05),
            IrKind::Cathedral => (16, 0.16, 0.45, 0.07, -0.2),
            IrKind::Gated => (6, 0.03, 0.5, 0.004, 0.2),
            // Made only to check the response maker; a user response is the song's own.
            IrKind::User => (14, 0.09, 0.5, 0.035, 0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HybridSettings {
    pub on: bool,
    pub kind: IrKind,
    /// The reverb time (RT60), seconds.
    pub decay: f32,
    /// The room's size 0..1 (early reflections' spread).
    pub size: f32,
    /// How much faster the highs die, 0..1.
    pub damp: f32,
    pub predelay_ms: f32,
    pub width: f32,
    /// The wet sound's low cut and high cut, Hz.
    pub low_cut: f32,
    pub high_cut: f32,
    /// 0 all convolution .. 1 all algorithmic.
    pub blend: f32,
    pub mix: f32,
    pub output_db: f32,
}

impl Default for HybridSettings {
    fn default() -> Self {
        Self {
            on: false,
            kind: IrKind::Hall,
            decay: 2.5,
            size: 0.6,
            damp: 0.4,
            predelay_ms: 10.0,
            width: 1.0,
            low_cut: 80.0,
            high_cut: 16_000.0,
            blend: 0.0,
            mix: 0.3,
            output_db: 0.0,
        }
    }
}

impl HybridSettings {
    /// on, kind (hall room plate chamber cathedral gated), decay (s), size, damp, pre-delay
    /// (ms), width, low cut (Hz), high cut (Hz), blend, mix, output (dB).
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < HYBRID_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            kind: IrKind::from_index(v[1].max(0.0) as u32),
            decay: v[2].clamp(0.2, IR_MAX_S),
            size: v[3].clamp(0.0, 1.0),
            damp: v[4].clamp(0.0, 1.0),
            predelay_ms: v[5].clamp(0.0, 300.0),
            width: v[6].clamp(0.0, 1.5),
            low_cut: v[7].clamp(20.0, 2000.0),
            high_cut: v[8].clamp(1000.0, 20_000.0),
            blend: v[9].clamp(0.0, 1.0),
            mix: v[10].clamp(0.0, 1.0),
            output_db: v[11].clamp(-36.0, 12.0),
        })
    }
}

/// What the impulse response is made from: a new one when any of these change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IrKey {
    pub kind: IrKind,
    pub decay: f32,
    pub size: f32,
    pub damp: f32,
}

impl IrKey {
    pub fn of(s: &HybridSettings) -> Self {
        Self {
            kind: s.kind,
            decay: s.decay,
            size: s.size,
            damp: s.damp,
        }
    }
}

/// The impulse responses (left, right) for a key, with nothing in the first [`HOP`] frames
/// (the convolver's latency is taken off them: see [`HybridMemory`]). Their energy is
/// normalised, so every kind and decay sounds about as loud. At the standard rate.
pub fn impulse_response(key: &IrKey) -> (Vec<f32>, Vec<f32>) {
    impulse_response_at(key, SAMPLE_RATE as f32)
}

/// [`impulse_response`] at sample rate `fs`.
pub fn impulse_response_at(key: &IrKey, fs: f32) -> (Vec<f32>, Vec<f32>) {
    let rt = key.decay.clamp(0.2, IR_MAX_S);
    let gated = key.kind == IrKind::Gated;
    let seconds = if gated {
        (0.12 + 0.25 * rt).min(1.2)
    } else {
        (rt * 1.05).min(IR_MAX_S)
    };
    let len = (seconds * fs) as usize + HOP;
    let (taps, span, er_level, attack, tilt) = key.kind.shape();
    let rt_low = rt * 1.15;
    let rt_high = rt * (1.0 - 0.8 * key.damp.clamp(0.0, 1.0)).max(0.08);
    let mut out = [vec![0.0f32; len], vec![0.0f32; len]];
    for (c, h) in out.iter_mut().enumerate() {
        let mut noise = Noise(
            0x1234_5678
                ^ (c as u32).wrapping_mul(0x9e37_79b9)
                ^ (key.kind as u32).wrapping_mul(0x85eb_ca6b),
        );
        // The late tail: three bands of noise, each decaying at its own rate.
        let (a_lo, a_hi) = (one_pole_at(400.0, fs), one_pole_at(2500.0, fs));
        let (mut lo, mut hi_lp) = (0.0f32, 0.0f32);
        let k = |rt: f32| -6.907_755 / (rt * fs); // ln(1e-3) per frame
        let (k_lo, k_mid, k_hi) = (k(rt_low), k(rt), k(rt_high));
        let start = HOP + (0.002 * fs) as usize;
        let hold = (seconds * 0.85 * fs) as usize;
        // The decays as running products (f64, so a whole response drifts by far less than
        // f32's precision), not an `exp` per band per frame: on the web the response is made
        // in the audio worklet, between blocks.
        let step = |kk: f32| if gated { 1.0 } else { (kk as f64).exp() };
        let (s_lo, s_mid, s_hi) = (step(k_lo), step(k_mid), step(k_hi));
        let s_attack = (-1.0 / (attack as f64 * fs as f64)).exp();
        let s_gate = (-1.0 / (0.004 * fs as f64)).exp();
        let (mut e_lo, mut e_mid, mut e_hi, mut e_attack) = (1.0f64, 1.0, 1.0, 1.0);
        let mut e_gate = s_gate;
        for (i, v) in h.iter_mut().enumerate().skip(start) {
            let x = noise.sample();
            lo += a_lo * (x - lo);
            hi_lp += a_hi * (x - hi_lp);
            let (band_lo, band_hi) = (lo, x - hi_lp);
            let band_mid = x - band_lo - band_hi;
            let mut y = band_lo * e_lo as f32 * 1.4
                + band_mid * e_mid as f32
                + band_hi * e_hi as f32 * (1.0 + tilt);
            // Density builds up over the attack.
            y *= (1.0 - e_attack) as f32;
            if gated {
                // Holds, then stops within a few ms.
                if i - start > hold {
                    y *= e_gate as f32;
                    e_gate *= s_gate;
                }
            }
            *v = y;
            e_lo *= s_lo;
            e_mid *= s_mid;
            e_hi *= s_hi;
            e_attack *= s_attack;
        }
        // Early reflections: taps spread over the span, each ear its own.
        let span = span * (0.4 + 0.6 * key.size);
        let mut level = er_level;
        for j in 0..taps {
            let r = 0.5 + 0.5 * noise.sample();
            let at =
                HOP + (0.003 * fs) as usize + ((j as f32 + r) / taps as f32 * span * fs) as usize;
            if at + 2 < len {
                let sign = if noise.sample() > 0.0 { 1.0 } else { -1.0 };
                // A little smeared (absorption), not a single sample.
                h[at] += sign * level * 0.6;
                h[at + 1] += sign * level * 0.3;
                h[at + 2] += sign * level * 0.1;
            }
            level *= 0.86;
        }
    }
    // Same energy for every response: the louder ear sets the scale.
    let energy = out
        .iter()
        .map(|h| h.iter().map(|v| v * v).sum::<f32>())
        .fold(0.0f32, f32::max)
        .max(1e-12);
    let scale = (0.35 / energy).sqrt();
    for h in &mut out {
        for v in h.iter_mut() {
            *v *= scale;
        }
    }
    let [l, r] = out;
    (l, r)
}

/// The response as first written, an `exp` per band per frame, kept to check
/// [`impulse_response`] against.
#[cfg(test)]
/// The impulse responses (left, right) for a key, with nothing in the first [`HOP`] frames
/// (the convolver's latency is taken off them: see [`HybridMemory`]). Their energy is
/// normalised, so every kind and decay sounds about as loud.
pub(crate) fn impulse_response_reference(key: &IrKey) -> (Vec<f32>, Vec<f32>) {
    let rt = key.decay.clamp(0.2, IR_MAX_S);
    let gated = key.kind == IrKind::Gated;
    let seconds = if gated {
        (0.12 + 0.25 * rt).min(1.2)
    } else {
        (rt * 1.05).min(IR_MAX_S)
    };
    let len = (seconds * FS) as usize + HOP;
    let (taps, span, er_level, attack, tilt) = key.kind.shape();
    let rt_low = rt * 1.15;
    let rt_high = rt * (1.0 - 0.8 * key.damp.clamp(0.0, 1.0)).max(0.08);
    let mut out = [vec![0.0f32; len], vec![0.0f32; len]];
    for (c, h) in out.iter_mut().enumerate() {
        let mut noise = Noise(
            0x1234_5678
                ^ (c as u32).wrapping_mul(0x9e37_79b9)
                ^ (key.kind as u32).wrapping_mul(0x85eb_ca6b),
        );
        // The late tail: three bands of noise, each decaying at its own rate.
        let (a_lo, a_hi) = (crate::fx2::one_pole(400.0), crate::fx2::one_pole(2500.0));
        let (mut lo, mut hi_lp) = (0.0f32, 0.0f32);
        let k = |rt: f32| -6.907_755 / (rt * FS); // ln(1e-3) per frame
        let (k_lo, k_mid, k_hi) = (k(rt_low), k(rt), k(rt_high));
        let start = HOP + (0.002 * FS) as usize;
        let hold = (seconds * 0.85 * FS) as usize;
        for (i, v) in h.iter_mut().enumerate().skip(start) {
            let t = (i - start) as f32;
            let x = noise.sample();
            lo += a_lo * (x - lo);
            hi_lp += a_hi * (x - hi_lp);
            let (band_lo, band_hi) = (lo, x - hi_lp);
            let band_mid = x - band_lo - band_hi;
            let env = |kk: f32| if gated { 1.0 } else { (kk * t).exp() };
            let mut y = band_lo * env(k_lo) * 1.4
                + band_mid * env(k_mid)
                + band_hi * env(k_hi) * (1.0 + tilt);
            // Density builds up over the attack.
            y *= 1.0 - (-t / (attack * FS)).exp();
            if gated {
                // Holds, then stops within a few ms.
                let i = i - start;
                if i > hold {
                    y *= (-((i - hold) as f32) / (0.004 * FS)).exp();
                }
            }
            *v = y;
        }
        // Early reflections: taps spread over the span, each ear its own.
        let span = span * (0.4 + 0.6 * key.size);
        let mut level = er_level;
        for j in 0..taps {
            let r = 0.5 + 0.5 * noise.sample();
            let at =
                HOP + (0.003 * FS) as usize + ((j as f32 + r) / taps as f32 * span * FS) as usize;
            if at + 2 < len {
                let sign = if noise.sample() > 0.0 { 1.0 } else { -1.0 };
                // A little smeared (absorption), not a single sample.
                h[at] += sign * level * 0.6;
                h[at + 1] += sign * level * 0.3;
                h[at + 2] += sign * level * 0.1;
            }
            level *= 0.86;
        }
    }
    // Same energy for every response: the louder ear sets the scale.
    let energy = out
        .iter()
        .map(|h| h.iter().map(|v| v * v).sum::<f32>())
        .fold(0.0f32, f32::max)
        .max(1e-12);
    let scale = (0.35 / energy).sqrt();
    for h in &mut out {
        for v in h.iter_mut() {
            *v *= scale;
        }
    }
    let [l, r] = out;
    (l, r)
}

/// A Hybrid Reverb's buffers: the convolver (its responses transformed), the pre-delay line
/// and the algorithmic reverb. Made on the control side.
#[derive(Debug, Clone)]
pub struct HybridMemory {
    conv: Convolver,
    pre: [Vec<f32>; 2],
    verb: Reverb,
    /// Frames the pre-delay is shortened by to put a user response's first hop back on time
    /// (the convolver is a hop late; made responses leave their first hop empty instead).
    early: usize,
}

impl HybridMemory {
    /// For this response; `stagger` (the track's index) spreads the convolver's big transforms.
    pub fn new(key: &IrKey, stagger: usize) -> Self {
        Self::new_at(key, stagger, SAMPLE_RATE as f32)
    }

    /// [`HybridMemory::new`] at sample rate `fs` (the algorithmic reverb, still
    /// [`crate::fx::Reverb`], at the standard rate).
    pub fn new_at(key: &IrKey, stagger: usize, fs: f32) -> Self {
        let (l, r) = impulse_response_at(key, fs);
        let pre = ring_for(PRE, fs);
        // The convolver is a hop late; the response has nothing in its first hop, so starting
        // it a hop in puts every reflection back on time.
        Self {
            conv: Convolver::new(&l[HOP..], &r[HOP..], stagger),
            pre: [vec![0.0; pre], vec![0.0; pre]],
            verb: Reverb::new(),
            early: 0,
        }
    }

    /// For a response of the song's own (48 kHz frames, left and right): at most
    /// [`IR_MAX_S`] of it, its energy brought to the made responses' so it sounds as loud.
    /// It sounds a hop ([`HOP`], 2.7 ms) late unless the pre-delay is at least that long (the
    /// pre-delay is shortened by a hop to make up for it).
    pub fn user(left: &[f32], right: &[f32], stagger: usize) -> Self {
        Self::user_at(left, right, stagger, SAMPLE_RATE as f32)
    }

    /// [`HybridMemory::user`] for a device at sample rate `fs` (the response in frames at `fs`).
    pub fn user_at(left: &[f32], right: &[f32], stagger: usize, fs: f32) -> Self {
        let n = left
            .len()
            .min(right.len())
            .min((IR_MAX_S * fs) as usize)
            .max(1);
        let pre = ring_for(PRE, fs);
        let (mut l, mut r) = (
            left[..n.min(left.len())].to_vec(),
            right[..n.min(right.len())].to_vec(),
        );
        l.resize(n, 0.0);
        r.resize(n, 0.0);
        for v in l.iter_mut().chain(r.iter_mut()) {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        let energy = [&l, &r]
            .iter()
            .map(|h| h.iter().map(|v| v * v).sum::<f32>())
            .fold(0.0f32, f32::max);
        if energy > 1e-12 {
            let scale = (0.35 / energy).sqrt();
            for v in l.iter_mut().chain(r.iter_mut()) {
                *v *= scale;
            }
        }
        Self {
            conv: Convolver::new(&l, &r, stagger),
            pre: [vec![0.0; pre], vec![0.0; pre]],
            verb: Reverb::new(),
            early: HOP,
        }
    }

    /// A silent stand-in, while a user response is on its way.
    pub fn silent(stagger: usize) -> Self {
        Self::user(&[0.0; HOP], &[0.0; HOP], stagger)
    }

    pub fn ir_len(&self) -> usize {
        self.conv.len()
    }
}

#[derive(Debug)]
pub struct Hybrid {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: HybridSettings,
    mem: Option<Box<HybridMemory>>,
    pos: usize,
    eq: [Biquad; 2],
    gains: [f32; 4],
}

impl Default for Hybrid {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Hybrid {
    /// A Hybrid Reverb for sample rate `fs` (its buffers come with [`Hybrid::give`]).
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: HybridSettings::default(),
            mem: None,
            pos: 0,
            eq: Default::default(),
            gains: [0.0; 4],
        }
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    /// wet (convolution), wet (algorithmic), dry, and the width.
    fn gains(s: &HybridSettings) -> [f32; 4] {
        let out = db_to_gain(s.output_db);
        [
            s.mix * out * (1.0 - s.blend),
            s.mix * out * s.blend * 0.6,
            (1.0 - s.mix) * out,
            s.width,
        ]
    }

    fn verb_settings(s: &HybridSettings) -> ReverbSettings {
        ReverbSettings {
            size: ((s.decay - 0.3) / 4.0).clamp(0.0, 1.0),
            damp: s.damp,
            width: s.width.min(1.0),
            predelay_ms: 0.0,
        }
    }

    pub fn set(&mut self, s: &HybridSettings) {
        if s.on && !self.s.on {
            self.gains = Self::gains(s);
        }
        self.s = *s;
        let fs = self.fs as f64;
        self.eq[0].set(Coefs::high_pass_at(s.low_cut, fs));
        self.eq[1].set(Coefs::low_pass_at(s.high_cut, fs));
        if let Some(m) = &mut self.mem {
            m.verb.set(&Self::verb_settings(s));
        }
    }

    pub fn give(&mut self, mem: Box<HybridMemory>) -> Option<Box<HybridMemory>> {
        let old = self.mem.replace(mem);
        let s = self.s;
        if let Some(m) = &mut self.mem {
            m.verb.set(&Self::verb_settings(&s));
        }
        old
    }

    pub fn tail(&self) -> u64 {
        match &self.mem {
            Some(m) if self.s.on && self.s.mix > 0.0 => {
                let pre = (self.s.predelay_ms * 0.001 * self.fs) as u64;
                let algo = if self.s.blend > 0.0 { m.verb.tail() } else { 0 };
                (m.ir_len() as u64 + HOP as u64 + pre).max(algo)
            }
            _ => 0,
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let Some(m) = &mut self.mem else { return };
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len();
        let to = Self::gains(&s);
        let from = self.gains;
        let ring = m.pre[0].len();
        let pre = ((s.predelay_ms * 0.001 * self.fs) as usize)
            .saturating_sub(m.early)
            .min(ring - 1);
        let mut i0 = 0;
        while i0 < n {
            let len = (n - i0).min(CHUNK);
            let mut cl = [0.0f32; CHUNK];
            let mut cr = [0.0f32; CHUNK];
            for i in 0..len {
                let p = (self.pos + i) & (ring - 1);
                m.pre[0][p] = left[i0 + i];
                m.pre[1][p] = right[i0 + i];
                let q = (p + ring - pre) & (ring - 1);
                cl[i] = m.pre[0][q];
                cr[i] = m.pre[1][q];
            }
            self.pos = (self.pos + len) & (ring - 1);
            let (mut al, mut ar) = (cl, cr);
            let conv_on = from[0] > 0.0 || to[0] > 0.0;
            let algo_on = from[1] > 0.0 || to[1] > 0.0;
            if conv_on {
                m.conv.process(&mut cl[..len], &mut cr[..len]);
            }
            if algo_on {
                m.verb.process(&mut al[..len], &mut ar[..len]);
            }
            for i in 0..len {
                let t = (i0 + i + 1) as f32 / n as f32;
                let g = |k: usize| from[k] + (to[k] - from[k]) * t;
                let mut l = 0.0;
                let mut r = 0.0;
                if conv_on {
                    l += cl[i] * g(0);
                    r += cr[i] * g(0);
                }
                if algo_on {
                    l += al[i] * g(1);
                    r += ar[i] * g(1);
                }
                let mid = 0.5 * (l + r);
                let side = 0.5 * (l - r) * g(3);
                cl[i] = mid + side;
                cr[i] = mid - side;
            }
            Biquad::cascade(&mut self.eq, &mut cl[..len], &mut cr[..len]);
            for i in 0..len {
                let t = (i0 + i + 1) as f32 / n as f32;
                let dry = from[2] + (to[2] - from[2]) * t;
                left[i0 + i] = left[i0 + i] * dry + cl[i];
                right[i0 + i] = right[i0 + i] * dry + cr[i];
            }
            i0 += len;
        }
        self.gains = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_response_made_with_running_decays_matches_the_one_made_with_exp() {
        for kind in IrKind::ALL {
            for (decay, size, damp) in [(0.3, 0.2, 0.0), (2.5, 0.6, 0.5), (6.0, 1.0, 1.0)] {
                let key = IrKey {
                    kind,
                    decay,
                    size,
                    damp,
                };
                let (l, r) = impulse_response(&key);
                let (wl, wr) = impulse_response_reference(&key);
                assert_eq!((l.len(), r.len()), (wl.len(), wr.len()));
                let peak = wl.iter().chain(&wr).fold(0.0f32, |m, v| m.max(v.abs()));
                for (a, b) in l.iter().chain(&r).zip(wl.iter().chain(&wr)) {
                    assert!((a - b).abs() <= 1e-5 * peak, "{kind:?} {decay}: {a} vs {b}");
                }
            }
        }
    }

    fn decay_time(h: &[f32]) -> f32 {
        // Schroeder backward integration: where the energy left falls 30 dB, doubled (T30 → RT60).
        let total: f64 = h.iter().map(|v| (*v as f64).powi(2)).sum();
        let mut left = total;
        let (mut t5, mut t35) = (None, None);
        for (i, v) in h.iter().enumerate() {
            left -= (*v as f64).powi(2);
            let db = 10.0 * (left / total).max(1e-12).log10();
            if t5.is_none() && db < -5.0 {
                t5 = Some(i);
            }
            if t35.is_none() && db < -35.0 {
                t35 = Some(i);
                break;
            }
        }
        let (a, b) = (t5.unwrap_or(0), t35.unwrap_or(h.len()));
        2.0 * (b - a) as f32 / FS
    }

    #[test]
    fn responses_decay_as_asked_and_start_after_a_hop() {
        for kind in IrKind::ALL {
            if kind == IrKind::Gated {
                continue;
            }
            for decay in [0.8f32, 2.5] {
                let key = IrKey {
                    kind,
                    decay,
                    size: 0.5,
                    damp: 0.0,
                };
                let (l, r) = impulse_response(&key);
                assert!(l[..HOP].iter().chain(r[..HOP].iter()).all(|v| *v == 0.0));
                let rt = decay_time(&l);
                assert!(
                    (rt / decay - 1.0).abs() < 0.3,
                    "{kind:?} {decay}: measured {rt}"
                );
                // The ears differ (decorrelated).
                let dot: f32 = l.iter().zip(&r).map(|(a, b)| a * b).sum();
                let e: f32 = l.iter().map(|a| a * a).sum();
                assert!((dot / e).abs() < 0.3);
            }
        }
        // Damping darkens the tail: less energy left high up late on.
        let key = |damp| IrKey {
            kind: IrKind::Hall,
            decay: 2.0,
            size: 0.5,
            damp,
        };
        let hf = |h: &[f32]| {
            h.windows(2)
                .skip(48_000)
                .map(|w| (w[1] - w[0]).powi(2))
                .sum::<f32>()
        };
        let (bright, _) = impulse_response(&key(0.0));
        let (dark, _) = impulse_response(&key(1.0));
        assert!(
            hf(&dark) < 0.5 * hf(&bright),
            "{} {}",
            hf(&dark),
            hf(&bright)
        );
    }

    #[test]
    fn hybrid_reverb_rings_on_time() {
        let mut h = Hybrid::default();
        let s = HybridSettings {
            on: true,
            kind: IrKind::Room,
            decay: 0.6,
            predelay_ms: 0.0,
            mix: 1.0,
            low_cut: 20.0,
            high_cut: 20_000.0,
            ..Default::default()
        };
        h.give(Box::new(HybridMemory::new(&IrKey::of(&s), 0)));
        h.set(&s);
        let mut l = vec![0.0f32; 48_000];
        let mut r = vec![0.0f32; 48_000];
        l[0] = 1.0;
        r[0] = 1.0;
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            h.process(a, b);
        }
        // Nothing before the first reflection (3 ms), something right after it: the convolver's
        // hop has been taken back out.
        let first = l.iter().position(|v| v.abs() > 1e-4).unwrap();
        assert!((96..400).contains(&first), "first sound at {first}");
        let e = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        assert!(e(&l[..4800]) > 10.0 * e(&l[30_000..34_800]));
        assert!(h.tail() > 28_000);
        // The algorithmic half alone also rings.
        let mut a = Hybrid::default();
        let s2 = HybridSettings { blend: 1.0, ..s };
        a.give(Box::new(HybridMemory::new(&IrKey::of(&s2), 0)));
        a.set(&s2);
        let mut l = vec![0.0f32; 9600];
        let mut r = vec![0.0f32; 9600];
        l[0] = 1.0;
        for (x, y) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            a.process(x, y);
        }
        assert!(e(&l[2000..]) > 1e-4);
    }

    #[test]
    fn a_user_response_is_heard_on_time_after_its_pre_delay() {
        // A response with one tap at 10 ms.
        let mut ir = vec![0.0f32; 4800];
        ir[480] = 1.0;
        let mut h = Hybrid::default();
        h.set(&HybridSettings {
            on: true,
            kind: IrKind::User,
            predelay_ms: 20.0,
            mix: 1.0,
            low_cut: 20.0,
            high_cut: 20_000.0,
            ..Default::default()
        });
        assert!(h.give(Box::new(HybridMemory::user(&ir, &ir, 0))).is_none());
        let mut l = vec![0.0f32; 9600];
        l[0] = 1.0;
        let mut r = l.clone();
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            h.process(a, b);
        }
        let at = l
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        // 20 ms pre-delay + 10 ms: frame 1440, give or take the EQ's smear.
        assert!((1438..=1444).contains(&at), "{at}");
        // A silent stand-in makes nothing.
        let mut h2 = Hybrid::default();
        h2.set(&HybridSettings {
            on: true,
            kind: IrKind::User,
            mix: 1.0,
            ..Default::default()
        });
        h2.give(Box::new(HybridMemory::silent(0)));
        let mut l = vec![0.5f32; 1024];
        let mut r = l.clone();
        h2.process(&mut l, &mut r);
        assert!(l.iter().all(|v| v.abs() < 1e-6));
    }

    #[test]
    fn a_hybrid_needs_new_buffers_only_when_its_response_changes() {
        let mut v = [0.0f32; FLOATS];
        v[0] = 1.0;
        v[2] = 2.5; // decay
        v[3] = 0.6; // size
        let a = crate::chain::memory_key(CODE, &v).unwrap();
        v[10] = 0.2; // mix: not part of the response
        assert_eq!(crate::chain::memory_key(CODE, &v), Some(a));
        v[2] = 1.0;
        assert_ne!(crate::chain::memory_key(CODE, &v), Some(a));
        assert_eq!(crate::chain::memory_key(crate::kinds::echo::CODE, &v), None);
        assert!(crate::chain::memory(CODE, &v).is_some());
        assert!(crate::chain::memory(crate::kinds::roar::CODE, &v).is_none());
    }

    #[test]
    fn a_hybrid_takes_its_buffers_and_gives_others_back() {
        let mut u = HybridUnit::default();
        let mut v = [0.0f32; FLOATS];
        v[0] = 1.0;
        v[2] = 1.0;
        v[10] = 1.0;
        u.set(&v);
        assert!(u.give(Box::new(5u32)).is_some(), "not its buffers");
        assert!(u.give(crate::chain::memory(CODE, &v).unwrap()).is_none());
        assert!(
            u.give(crate::chain::memory(CODE, &v).unwrap()).is_some(),
            "the old ones back"
        );
        assert!(u.tail(24_000.0) > 0);
    }

    #[test]
    fn the_numbers_come_back_as_its_settings() {
        let h = HybridSettings {
            on: true,
            kind: IrKind::Plate,
            ..Default::default()
        };
        assert_eq!(HybridSettings::from_floats(&hybrid_floats(&h)), Some(h));
    }
}
/// M28 referee bug 4: a Hybrid Reverb rendered by M26 and M28 differed by up to 1.3e-5. The
/// DSP moved without a change at 48 kHz (`new` and `new_at(48 kHz)` are the same bit for bit);
/// the difference is the convolver's stagger, which comes from a process-wide count of the
/// responses made (`STAGGER`), so it shifts where the big partitions' blocks begin and with it
/// the rounding. Same stagger: bit-identical. Another stagger: the same sound to about -100 dB.
#[cfg(test)]
mod stagger_tests {
    use super::*;

    fn render(mem: HybridMemory) -> Vec<f32> {
        let s = HybridSettings {
            on: true,
            mix: 0.5,
            ..Default::default()
        };
        let mut h = Hybrid::at_rate(FS);
        h.set(&s);
        h.give(Box::new(mem));
        let mut x = 1u32;
        let mut l: Vec<f32> = (0..96_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32 - 0.5) * 0.5
            })
            .collect();
        let mut r = l.clone();
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            h.process(a, b);
        }
        l
    }

    #[test]
    fn a_hybrid_at_48k_is_bit_identical_for_the_same_stagger_and_within_rounding_for_another() {
        let key = IrKey::of(&HybridSettings::default());
        let a = render(HybridMemory::new(&key, 0));
        let b = render(HybridMemory::new_at(&key, 0, FS));
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
        for stagger in 1..4 {
            let c = render(HybridMemory::new(&key, stagger));
            let d = a.iter().zip(&c).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
            assert!(d < 1e-4, "stagger {stagger}: {d}");
        }
    }
}
