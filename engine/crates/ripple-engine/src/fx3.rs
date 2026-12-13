//! Effects round three as free-chain kinds ([`crate::chain::KINDS`] codes 22 to 29): Auto Pan,
//! Beat Repeat, Grain Delay, Amp, Cabinet, Corpus, Spectral Resonator and Spectral Time, each
//! in its own file; this one wraps each in a [`Unit`].
//!
//! A unit's float layout is its settings' `from_floats` order (core/lite.js `DEVICE_KINDS`
//! `layout`). Every big buffer (Beat Repeat's capture, Grain Delay's tape, the spectral
//! devices' frames and rings) is made with the unit, on the control side
//! ([`crate::chain::make`]); nothing here allocates, locks or blocks while it runs.

use crate::amp::{Amp, AmpSettings, Cabinet, CabinetSettings, AMP_FLOATS, CABINET_FLOATS};
use crate::beatrepeat::{BeatRepeat, BeatRepeatSettings, BEAT_REPEAT_FLOATS};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::corpus::{Corpus, CorpusSettings, CORPUS_FLOATS};
use crate::graindelay::{GrainDelay, GrainDelaySettings, GRAIN_DELAY_FLOATS};
use crate::spectral::{
    SpectralResonator, SpectralResonatorSettings, SpectralTime, SpectralTimeSettings,
    SPECTRAL_RESONATOR_FLOATS, SPECTRAL_TIME_FLOATS,
};

/// The kinds' codes in [`crate::chain::KINDS`].
/// Auto Pan is in a file of its own, the reference for new devices ([`crate::kinds::auto_pan`]).
pub use crate::kinds::auto_pan::{CODE as AUTO_PAN, FLOATS as AUTO_PAN_N};
pub const BEAT_REPEAT: u16 = 23;
pub const GRAIN_DELAY: u16 = 24;
pub const AMP: u16 = 25;
pub const CABINET: u16 = 26;
pub const CORPUS: u16 = 27;
pub const SPECTRAL_RESONATOR: u16 = 28;
pub const SPECTRAL_TIME: u16 = 29;

/// How many numbers each kind reads.
pub const BEAT_REPEAT_N: usize = BEAT_REPEAT_FLOATS;
pub const GRAIN_DELAY_N: usize = GRAIN_DELAY_FLOATS;
pub const AMP_N: usize = AMP_FLOATS;
pub const CABINET_N: usize = CABINET_FLOATS;
pub const CORPUS_N: usize = CORPUS_FLOATS;
pub const SPECTRAL_RESONATOR_N: usize = SPECTRAL_RESONATOR_FLOATS;
pub const SPECTRAL_TIME_N: usize = SPECTRAL_TIME_FLOATS;

/// The kinds this file makes (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[
    KindInfo::new(
        BEAT_REPEAT,
        "beatRepeat",
        BEAT_REPEAT_N,
        Role::Audio,
        |_| beat_repeat_unit(),
    ),
    KindInfo::new(
        GRAIN_DELAY,
        "grainDelay",
        GRAIN_DELAY_N,
        Role::Audio,
        |_| grain_delay_unit(),
    ),
    KindInfo::new(AMP, "amp", AMP_N, Role::Audio, |_| {
        Box::<AmpUnit>::default()
    }),
    KindInfo::new(CABINET, "cabinet", CABINET_N, Role::Audio, |_| {
        Box::<CabinetUnit>::default()
    }),
    KindInfo::new(CORPUS, "corpus", CORPUS_N, Role::Audio, |_| {
        Box::<CorpusUnit>::default()
    }),
    KindInfo::new(
        SPECTRAL_RESONATOR,
        "spectralResonator",
        SPECTRAL_RESONATOR_N,
        Role::Audio,
        |_| spectral_resonator_unit(),
    ),
    KindInfo::new(
        SPECTRAL_TIME,
        "spectralTime",
        SPECTRAL_TIME_N,
        Role::Audio,
        |_| spectral_time_unit(),
    ),
];

/// The kind's numbers, made finite (a missing or broken one reads 0).
fn clean<const N: usize>(v: &[f32]) -> [f32; N] {
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(v) {
        *o = if x.is_finite() { *x } else { 0.0 };
    }
    out
}

/// What the devices that ring briefly ring on for, frames.
const SHORT_TAIL: u64 = crate::SAMPLE_RATE as u64 / 4;

/// Beat Repeat: its capture buffers made with it.
pub struct BeatRepeatUnit(Box<BeatRepeat>);

pub fn beat_repeat_unit() -> Box<dyn Unit> {
    Box::new(BeatRepeatUnit(Box::default()))
}

impl Unit for BeatRepeatUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = BeatRepeatSettings::from_floats(&clean::<BEAT_REPEAT_N>(v)) {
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

/// Grain Delay: its tape made with it.
pub struct GrainDelayUnit(Box<GrainDelay>);

pub fn grain_delay_unit() -> Box<dyn Unit> {
    Box::new(GrainDelayUnit(Box::default()))
}

impl Unit for GrainDelayUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = GrainDelaySettings::from_floats(&clean::<GRAIN_DELAY_N>(v)) {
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

#[derive(Default)]
pub struct AmpUnit(Amp);

impl Unit for AmpUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = AmpSettings::from_floats(&clean::<AMP_N>(v)) {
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

#[derive(Default)]
pub struct CabinetUnit(Cabinet);

impl Unit for CabinetUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = CabinetSettings::from_floats(&clean::<CABINET_N>(v)) {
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

#[derive(Default)]
pub struct CorpusUnit(Corpus);

impl Unit for CorpusUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = CorpusSettings::from_floats(&clean::<CORPUS_N>(v)) {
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

/// Spectral Resonator: its frames made with it.
pub struct SpectralResonatorUnit(Box<SpectralResonator>);

pub fn spectral_resonator_unit() -> Box<dyn Unit> {
    Box::new(SpectralResonatorUnit(Box::default()))
}

impl Unit for SpectralResonatorUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = SpectralResonatorSettings::from_floats(&clean::<SPECTRAL_RESONATOR_N>(v)) {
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

/// Spectral Time: its frames and delay ring made with it.
pub struct SpectralTimeUnit(Box<SpectralTime>);

pub fn spectral_time_unit() -> Box<dyn Unit> {
    Box::new(SpectralTimeUnit(Box::default()))
}

impl Unit for SpectralTimeUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = SpectralTimeSettings::from_floats(&clean::<SPECTRAL_TIME_N>(v)) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autopan::AutoPanSettings;
    use crate::chain::{kind, make, MakeCtx, Role};

    #[test]
    fn every_round_three_kind_is_made_and_runs() {
        let m = MakeCtx {
            max_block: 256,
            lookahead: false,
            sample_rate: crate::SAMPLE_RATE as f32,
        };
        let floats: [(u16, Vec<f32>); 8] = [
            (
                AUTO_PAN,
                AutoPanSettings {
                    on: true,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                BEAT_REPEAT,
                BeatRepeatSettings {
                    on: true,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                GRAIN_DELAY,
                GrainDelaySettings {
                    on: true,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                AMP,
                AmpSettings {
                    on: true,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                CABINET,
                CabinetSettings {
                    on: true,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                CORPUS,
                CorpusSettings {
                    on: true,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                SPECTRAL_RESONATOR,
                SpectralResonatorSettings {
                    on: true,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                SPECTRAL_TIME,
                SpectralTimeSettings {
                    on: true,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
        ];
        for (code, v) in floats {
            let k = kind(code).unwrap();
            assert_eq!(k.role, Role::Audio);
            assert_eq!(k.floats, v.len(), "{k:?}");
            assert!(make(code, true, &v, &m).is_some());
            // Broken numbers are made finite.
            let mut u = (k.make)(&m);
            u.set(&[f32::NAN; 32]);
            u.set(&v);
            let mut l = vec![0.25f32; 256];
            let mut r = vec![-0.25f32; 256];
            let ctx = Ctx {
                clock: crate::effects::Clock::STOPPED,
                keys: [None; crate::routing::SIDECHAINS],
                lookahead: false,
                cpu: None,
                io: crate::external::Io::NONE,
                sample_rate: crate::SAMPLE_RATE as f32,
            };
            for _ in 0..40 {
                u.process(&mut l, &mut r, &ctx);
            }
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{k:?}");
        }
        assert_eq!(kind(SPECTRAL_TIME).map(|k| k.name), Some("spectralTime"));
    }
}
