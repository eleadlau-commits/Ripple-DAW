//! Effects round two as free-chain kinds ([`crate::chain::KINDS`] codes 16 to 21): Echo, Drum
//! Buss, Roar, Shifter, Vocoder and Hybrid Reverb, each in its own file; this one wraps each in
//! a [`Unit`] and holds what they share.
//!
//! A unit's float layout is its settings' `from_floats` order (core/lite.js `DEVICE_KINDS`
//! `layout`); the Vocoder adds one number, the track sidechain it hears as its external
//! carrier (`1 +` its index below [`crate::routing::SIDECHAINS`], 0 none), as a compressor or
//! gate names its key ([`crate::chain::key_at`]). Every big buffer is made with the unit, on the
//! control side ([`crate::chain::make`]); a Hybrid Reverb's impulse response follows its
//! settings, so its kind's [`crate::chain::Memory`] ([`HYBRID_MEMORY`]) says when new settings
//! need new buffers and makes them ([`crate::Controller::send`] sends them by [`crate::Command::SetDeviceMemory`]).
//!
//! Like the other devices each never allocates, locks or blocks while it runs.

use crate::chain::{Ctx, KindInfo, Memory, Role, Unit};
use crate::drumbuss::{DrumBuss, DrumBussSettings, DRUM_BUSS_FLOATS};
use crate::echo::{Echo, EchoSettings, EchoTape, ECHO_FLOATS};
use crate::hybrid::{Hybrid, HybridMemory, HybridSettings, IrKey, HYBRID_FLOATS};
use crate::roar::{Roar, RoarLines, RoarSettings, ROAR_FLOATS};
use crate::shifter::{Shifter, ShifterLines, ShifterSettings, SHIFTER_FLOATS};
use crate::vocoder::{Vocoder, VocoderSettings, VOCODER_FLOATS};
use std::any::Any;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The kinds' codes in [`crate::chain::KINDS`].
pub const ECHO: u16 = 16;
pub const DRUM_BUSS: u16 = 17;
pub const ROAR: u16 = 18;
pub const SHIFTER: u16 = 19;
pub const VOCODER: u16 = 20;
pub const HYBRID: u16 = 21;

/// How many numbers each kind reads (the Vocoder's carrier key after its settings).
pub const ECHO_N: usize = ECHO_FLOATS;
pub const DRUM_BUSS_N: usize = DRUM_BUSS_FLOATS;
pub const ROAR_N: usize = ROAR_FLOATS;
pub const SHIFTER_N: usize = SHIFTER_FLOATS;
pub const VOCODER_N: usize = VOCODER_FLOATS + 1;
pub const HYBRID_N: usize = HYBRID_FLOATS;

/// The kinds this file makes (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[
    // Effects round two (crate::fx2).
    KindInfo::new(ECHO, "echo", ECHO_N, Role::Audio, |_| echo_unit()),
    KindInfo::new(DRUM_BUSS, "drumBuss", DRUM_BUSS_N, Role::Audio, |_| {
        Box::<DrumBussUnit>::default()
    }),
    KindInfo::new(ROAR, "roar", ROAR_N, Role::Audio, |_| roar_unit()),
    KindInfo::new(SHIFTER, "shifter", SHIFTER_N, Role::Audio, |_| {
        shifter_unit()
    }),
    KindInfo::new(VOCODER, "vocoder", VOCODER_N, Role::Audio, |_| {
        Box::<VocoderUnit>::default()
    }),
    KindInfo::new(HYBRID, "hybrid", HYBRID_N, Role::Audio, |_| {
        Box::<HybridUnit>::default()
    })
    .memory(HYBRID_MEMORY),
];

/// A Hybrid Reverb's impulse response follows its settings.
pub const HYBRID_MEMORY: Memory = Memory {
    key: hybrid_key,
    make: hybrid_memory,
};

/// The kind's numbers, made finite (a missing or broken one reads 0).
fn clean<const N: usize>(v: &[f32]) -> [f32; N] {
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(v) {
        *o = if x.is_finite() { *x } else { 0.0 };
    }
    out
}

/// What the devices that ring briefly (Drum Buss, Shifter, Vocoder) ring on for, frames.
const SHORT_TAIL: u64 = crate::SAMPLE_RATE as u64 / 2;

/// Echo: its tape made with it.
pub struct EchoUnit(Echo);

/// A new Echo (made on the control side: its tape is allocated here).
pub fn echo_unit() -> Box<dyn Unit> {
    let mut e = Echo::default();
    let _ = e.give(Box::<EchoTape>::default());
    Box::new(EchoUnit(e))
}

impl Unit for EchoUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = EchoSettings::from_floats(&clean::<ECHO_N>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, frames_per_beat: f64) -> u64 {
        self.0.tail(frames_per_beat)
    }
}

/// Drum Buss.
#[derive(Default)]
pub struct DrumBussUnit(DrumBuss);

impl Unit for DrumBussUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = DrumBussSettings::from_floats(&clean::<DRUM_BUSS_N>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.on() {
            SHORT_TAIL
        } else {
            0
        }
    }
}

/// Roar: its feedback lines made with it.
pub struct RoarUnit(Roar);

pub fn roar_unit() -> Box<dyn Unit> {
    let mut r = Roar::default();
    let _ = r.give(Box::<RoarLines>::default());
    Box::new(RoarUnit(r))
}

impl Unit for RoarUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = RoarSettings::from_floats(&clean::<ROAR_N>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, frames_per_beat: f64) -> u64 {
        self.0.tail(frames_per_beat)
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
}

/// Shifter: its grain lines made with it.
pub struct ShifterUnit(Shifter);

pub fn shifter_unit() -> Box<dyn Unit> {
    let mut s = Shifter::default();
    let _ = s.give(Box::<ShifterLines>::default());
    Box::new(ShifterUnit(s))
}

impl Unit for ShifterUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = ShifterSettings::from_floats(&clean::<SHIFTER_N>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.on() {
            SHORT_TAIL
        } else {
            0
        }
    }
}

/// Vocoder: its settings, then the track sidechain it hears when its carrier is external.
#[derive(Default)]
pub struct VocoderUnit {
    voc: Vocoder,
    key: Option<usize>,
}

/// The sidechain a Vocoder's numbers name as its carrier, if any.
pub fn carrier_key(v: &[f32]) -> Option<usize> {
    crate::chain::key_at(v, VOCODER_FLOATS)
}

impl Unit for VocoderUnit {
    fn set(&mut self, v: &[f32]) {
        let v = clean::<VOCODER_N>(v);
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
            SHORT_TAIL
        } else {
            0
        }
    }
}

/// Hybrid Reverb: its impulse response and reverbs come with [`memory`].
#[derive(Default)]
pub struct HybridUnit(Hybrid);

impl Unit for HybridUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = HybridSettings::from_floats(&clean::<HYBRID_N>(v)) {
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

/// The numbers a kind reads for these settings (the inverse of each `from_floats`), for tests,
/// the benchmarks and anything that builds a device from settings.
pub fn echo_floats(s: &EchoSettings) -> [f32; ECHO_N] {
    let b = |x: bool| x as u32 as f32;
    [
        b(s.on),
        b(s.sync),
        s.beats_l,
        s.beats_r,
        s.ms_l,
        s.ms_r,
        b(s.link),
        s.feedback,
        s.input_db,
        s.mode as f32,
        s.hp,
        s.lp,
        s.res,
        s.wow,
        s.flutter,
        s.rate,
        s.noise,
        s.reverb,
        s.decay,
        b(s.reverb_loop),
        s.duck,
        s.duck_release,
        s.width,
        s.mix,
        s.output_db,
    ]
}

pub fn drum_buss_floats(s: &DrumBussSettings) -> [f32; DRUM_BUSS_N] {
    let b = |x: bool| x as u32 as f32;
    [
        b(s.on),
        s.trim_db,
        b(s.comp),
        s.drive,
        s.drive_type as f32,
        s.crunch,
        s.damp,
        s.transients,
        s.boom,
        s.boom_freq,
        s.boom_decay,
        s.mix,
        s.output_db,
    ]
}

pub fn roar_floats(s: &RoarSettings) -> [f32; ROAR_N] {
    let b = |x: bool| x as u32 as f32;
    let mut v = [0.0; ROAR_N];
    v[..4].copy_from_slice(&[
        b(s.on),
        s.routing as u32 as f32,
        s.input_db,
        s.oversample as f32,
    ]);
    for (i, st) in s.stages.iter().enumerate() {
        let o = 4 + 8 * i;
        v[o..o + 8].copy_from_slice(&[
            b(st.on),
            st.shape as u32 as f32,
            st.drive_db,
            st.bias,
            st.filter as f32,
            st.freq,
            st.res,
            st.level_db,
        ]);
    }
    v[28..].copy_from_slice(&[
        s.fb_amount,
        s.fb_ms,
        b(s.fb_sync),
        s.fb_beats,
        s.fb_freq,
        s.low,
        s.high,
        s.comp,
        s.output_db,
        s.mix,
    ]);
    v
}

pub fn shifter_floats(s: &ShifterSettings) -> [f32; SHIFTER_N] {
    let b = |x: bool| x as u32 as f32;
    [
        b(s.on),
        s.mode as u32 as f32,
        s.semis,
        s.fine,
        s.window_ms,
        s.freq,
        b(s.wide),
        s.feedback,
        s.lfo_amount,
        s.lfo_rate,
        s.mix,
    ]
}

/// A Vocoder's numbers: its settings, then the sidechain it hears as its carrier (`None`: 0).
pub fn vocoder_floats(s: &VocoderSettings, key: Option<usize>) -> [f32; VOCODER_N] {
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

pub fn hybrid_floats(s: &HybridSettings) -> [f32; HYBRID_N] {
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

/// What a device of kind `code` with these numbers has its buffers made for, for the kinds
/// whose buffers follow their settings (`None` for the others): new buffers are needed when
/// it changes.
fn hybrid_key(v: &[f32]) -> Option<u64> {
    let s = HybridSettings::from_floats(&clean::<HYBRID_N>(v))?;
    // A user response doesn't follow the settings: only leaving it (or coming to it) renews.
    if s.kind == crate::hybrid::IrKind::User {
        return Some(crate::hybrid::IrKind::User as u64);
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
fn hybrid_memory(v: &[f32]) -> Option<Box<dyn Any + Send>> {
    let s = HybridSettings::from_floats(&clean::<HYBRID_N>(v))?;
    let stagger = STAGGER.fetch_add(1, Ordering::Relaxed);
    if s.kind == crate::hybrid::IrKind::User {
        return Some(Box::new(HybridMemory::silent(stagger)));
    }
    Some(Box::new(HybridMemory::new(&IrKey::of(&s), stagger)))
}

// ---- Small shared pieces ----

/// A fixed array of floats that can be defaulted at any length.
#[derive(Debug, Clone, Copy)]
pub struct Floats<const N: usize>(pub [f32; N]);

impl<const N: usize> Default for Floats<N> {
    fn default() -> Self {
        Floats([0.0; N])
    }
}

/// A fast pseudo-random generator (xorshift32, Marsaglia 2003), -1..1.
#[derive(Debug, Clone, Copy)]
pub struct Noise(pub u32);

impl Default for Noise {
    fn default() -> Self {
        Noise(0x9e37_79b9)
    }
}

impl Noise {
    #[inline]
    pub fn sample(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Zeroes values too small to matter (no denormals) and recovers from a blow-up.
#[inline]
pub fn flush(x: &mut f32) {
    if !x.is_finite() || x.abs() < 1e-20 {
        *x = 0.0;
    }
}

/// A 4-point, 3rd-order Hermite interpolation between `x1` and `x2` at `t` (0..1), from
/// Olli Niemitalo's "Polynomial Interpolators for High-Quality Resampling of Oversampled Audio"
/// (2001).
#[inline]
pub fn hermite(x0: f32, x1: f32, x2: f32, x3: f32, t: f32) -> f32 {
    let c1 = 0.5 * (x2 - x0);
    let c2 = x0 - 2.5 * x1 + 2.0 * x2 - 0.5 * x3;
    let c3 = 0.5 * (x3 - x0) + 1.5 * (x1 - x2);
    ((c3 * t + c2) * t + c1) * t + x1
}

/// Reads a power-of-two ring `buf` `delay` frames (fractional, at least 1) behind `write`.
#[inline]
pub fn read_ring(buf: &[f32], write: usize, delay: f32) -> f32 {
    let mask = buf.len() - 1;
    let d = delay.max(1.0);
    let whole = d as usize;
    let t = d - whole as f32;
    // Reading back from `write - whole` towards older samples as t grows.
    let i1 = write.wrapping_sub(whole) & mask;
    let i0 = (i1 + 1) & mask;
    let i2 = i1.wrapping_sub(1) & mask;
    let i3 = i1.wrapping_sub(2) & mask;
    hermite(buf[i0], buf[i1], buf[i2], buf[i3], t)
}

/// A one-pole low pass's coefficient for a cutoff (Hz): y += a (x - y).
#[inline]
pub fn one_pole(freq: f32) -> f32 {
    1.0 - (-std::f32::consts::TAU * freq.max(1.0) / crate::SAMPLE_RATE as f32).exp()
}

/// The frequency of a MIDI note.
#[inline]
pub fn note_hz(note: f32) -> f32 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::memory;

    #[test]
    fn hermite_passes_through_its_points_and_lines() {
        assert_eq!(hermite(0.0, 1.0, 2.0, 3.0, 0.0), 1.0);
        assert!((hermite(0.0, 1.0, 2.0, 3.0, 1.0) - 2.0).abs() < 1e-6);
        assert!((hermite(0.0, 1.0, 2.0, 3.0, 0.5) - 1.5).abs() < 1e-6);
    }

    #[test]
    fn ring_reads_whole_and_fractional_delays() {
        let mut buf = vec![0.0f32; 16];
        for (i, v) in buf.iter_mut().enumerate() {
            *v = i as f32;
        }
        // Written up to index 9 (the next write is 10): 1 frame back is 9.
        assert_eq!(read_ring(&buf, 10, 1.0), 9.0);
        assert_eq!(read_ring(&buf, 10, 4.0), 6.0);
        assert!((read_ring(&buf, 10, 2.5) - 7.5).abs() < 1e-5);
    }

    #[test]
    fn a_hybrid_needs_new_buffers_only_when_its_response_changes() {
        let mut v = [0.0f32; HYBRID_N];
        v[0] = 1.0;
        v[2] = 2.5; // decay
        v[3] = 0.6; // size
        let a = crate::chain::memory_key(HYBRID, &v).unwrap();
        v[10] = 0.2; // mix: not part of the response
        assert_eq!(crate::chain::memory_key(HYBRID, &v), Some(a));
        v[2] = 1.0;
        assert_ne!(crate::chain::memory_key(HYBRID, &v), Some(a));
        assert_eq!(crate::chain::memory_key(ECHO, &v), None);
        assert!(memory(HYBRID, &v).is_some());
        assert!(memory(ROAR, &v).is_none());
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let e = EchoSettings {
            on: true,
            mode: 2,
            feedback: 0.8,
            ..Default::default()
        };
        assert_eq!(EchoSettings::from_floats(&echo_floats(&e)), Some(e));
        let d = DrumBussSettings {
            on: true,
            drive_type: 2,
            ..Default::default()
        };
        assert_eq!(
            DrumBussSettings::from_floats(&drum_buss_floats(&d)),
            Some(d)
        );
        let mut r = RoarSettings {
            on: true,
            routing: crate::roar::Routing::Multiband,
            oversample: 4,
            ..Default::default()
        };
        r.stages[2].filter = 3;
        assert_eq!(RoarSettings::from_floats(&roar_floats(&r)), Some(r));
        let sh = ShifterSettings {
            on: true,
            mode: crate::shifter::ShiftMode::Ring,
            ..Default::default()
        };
        assert_eq!(ShifterSettings::from_floats(&shifter_floats(&sh)), Some(sh));
        let v = VocoderSettings {
            on: true,
            carrier: crate::vocoder::Carrier::External,
            bands: 32,
            ..Default::default()
        };
        let f = vocoder_floats(&v, Some(1));
        assert_eq!(VocoderSettings::from_floats(&f), Some(v));
        assert_eq!(carrier_key(&f), Some(1));
        let h = HybridSettings {
            on: true,
            kind: crate::hybrid::IrKind::Plate,
            ..Default::default()
        };
        assert_eq!(HybridSettings::from_floats(&hybrid_floats(&h)), Some(h));
    }

    #[test]
    fn carrier_numbers_past_the_sidechains_name_none() {
        let at = |x: f32| {
            let mut v = [0.0; VOCODER_N];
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

    #[test]
    fn a_hybrid_takes_its_buffers_and_gives_others_back() {
        let mut u = HybridUnit::default();
        let mut v = [0.0f32; HYBRID_N];
        v[0] = 1.0;
        v[2] = 1.0;
        v[10] = 1.0;
        u.set(&v);
        assert!(u.give(Box::new(5u32)).is_some(), "not its buffers");
        assert!(u.give(memory(HYBRID, &v).unwrap()).is_none());
        assert!(
            u.give(memory(HYBRID, &v).unwrap()).is_some(),
            "the old ones back"
        );
        assert!(u.tail(24_000.0) > 0);
    }
}
