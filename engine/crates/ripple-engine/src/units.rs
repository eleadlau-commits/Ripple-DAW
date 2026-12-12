//! The round-one devices as free-chain kinds (codes 1..15: EQ, Compressor, Saturator, Gate,
//! Utility, Reverb, Delay, Auto Filter, Chorus, Phaser, Multiband, Glue, Limiter, EQ Eight,
//! Redux) and the MIDI effects (32..37), each wrapped in a [`Unit`]. Listed in the device
//! registry ([`crate::kinds`]) by [`KINDS`].

use crate::chain::{key_of, Ctx, KindInfo, Role, Unit, FLOATS};
use crate::devices::{Curve, Gate, GateSettings, Saturator, SaturatorSettings};
use crate::devices::{Utility, UtilitySettings};
use crate::effects::{AutoFilter, Chorus, DelayFx, Effect, Multiband, Phaser, ReverbFx};
use crate::fx::{CompSettings, Compressor, Eq, EqSettings};
use crate::inserts::{Eq8, Glue, InsertLimiter, Redux};
use crate::midifx::{FxClock, MidiFx, MidiFxSettings};
use crate::NoteEvent;

/// The kinds this file makes.
pub const KINDS: &[KindInfo] = &[
    KindInfo::new(1, "eq", 9, Role::Audio, |_| Box::<EqUnit>::default()),
    KindInfo::new(2, "comp", 8, Role::Audio, |_| Box::<CompUnit>::default()),
    KindInfo::new(3, "saturator", 7, Role::Audio, |_| {
        Box::<SatUnit>::default()
    }),
    KindInfo::new(4, "gate", 8, Role::Audio, |_| Box::<GateUnit>::default()),
    KindInfo::new(5, "utility", 8, Role::Audio, |_| Box::<UtilUnit>::default()),
    KindInfo::new(6, "reverb", 6, Role::Audio, |_| Box::new(reverb())),
    KindInfo::new(7, "delay", 8, Role::Audio, |_| Box::new(delay())),
    KindInfo::new(8, "autoFilter", 15, Role::Audio, |_| {
        Box::<FxUnit<AutoFilter>>::default()
    }),
    KindInfo::new(9, "chorus", 7, Role::Audio, |_| {
        Box::<FxUnit<Chorus>>::default()
    }),
    KindInfo::new(10, "phaser", 11, Role::Audio, |_| {
        Box::<FxUnit<Phaser>>::default()
    }),
    KindInfo::new(11, "multiband", 26, Role::Audio, |_| {
        Box::<FxUnit<Multiband>>::default()
    }),
    KindInfo::new(12, "glue", 9, Role::Audio, |_| {
        Box::<FxUnit<Glue>>::default()
    }),
    KindInfo::new(13, "limiter", 4, Role::Audio, |m| {
        Box::new(LimiterUnit {
            lim: InsertLimiter {
                lookahead: m.lookahead,
                ..Default::default()
            },
        })
    }),
    KindInfo::new(14, "eq8", 42, Role::Audio, |_| {
        Box::<FxUnit<Eq8>>::default()
    }),
    KindInfo::new(15, "redux", 4, Role::Audio, |_| {
        Box::<FxUnit<Redux>>::default()
    }),
    KindInfo::new(32, "midiArp", 6, Role::Midi, |_| Box::new(MidiUnit::new(0))),
    KindInfo::new(33, "midiChord", 7, Role::Midi, |_| {
        Box::new(MidiUnit::new(1))
    }),
    KindInfo::new(34, "midiScale", 3, Role::Midi, |_| {
        Box::new(MidiUnit::new(2))
    }),
    KindInfo::new(35, "midiLength", 2, Role::Midi, |_| {
        Box::new(MidiUnit::new(3))
    }),
    KindInfo::new(36, "midiRandom", 5, Role::Midi, |_| {
        Box::new(MidiUnit::new(4))
    }),
    KindInfo::new(37, "midiVelocity", 5, Role::Midi, |_| {
        Box::new(MidiUnit::new(5))
    }),
];

/// Reads number `i` (0 when missing or not finite).
fn f(v: &[f32], i: usize) -> f32 {
    v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0)
}

fn b(v: &[f32], i: usize) -> bool {
    f(v, i) != 0.0
}

/// EQ: on, low cut, low freq, low, mid freq, mid, mid Q, high freq, high.
#[derive(Default)]
struct EqUnit(Eq);

impl Unit for EqUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&EqSettings {
            on: b(v, 0),
            cut: f(v, 1).clamp(0.0, 1000.0),
            low_freq: f(v, 2).clamp(20.0, 1000.0),
            low_db: f(v, 3).clamp(-24.0, 24.0),
            mid_freq: f(v, 4).clamp(50.0, 18_000.0),
            mid_db: f(v, 5).clamp(-24.0, 24.0),
            mid_q: f(v, 6).clamp(0.1, 18.0),
            high_freq: f(v, 7).clamp(1000.0, 20_000.0),
            high_db: f(v, 8).clamp(-24.0, 24.0),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

/// Compressor: on, threshold, ratio, attack, release, knee, makeup, sidechain.
#[derive(Default)]
struct CompUnit {
    comp: Compressor,
    on: bool,
    key: Option<usize>,
}

impl Unit for CompUnit {
    fn set(&mut self, v: &[f32]) {
        self.on = b(v, 0);
        self.key = key_of(v);
        self.comp.set(&CompSettings {
            on: self.on,
            threshold_db: f(v, 1).clamp(-60.0, 0.0),
            ratio: f(v, 2).clamp(1.0, 100.0),
            attack_ms: f(v, 3).clamp(0.1, 300.0),
            release_ms: f(v, 4).clamp(5.0, 3000.0),
            knee_db: f(v, 5).clamp(0.0, 24.0),
            makeup_db: f(v, 6).clamp(-12.0, 36.0),
        });
        if !self.on {
            self.comp.reduction = 0.0;
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.comp.process_keyed(l, r, ctx.key(self.key));
    }
    fn reduction(&self) -> f32 {
        self.comp.reduction
    }
}

/// Saturator: on, curve, drive, tone, mix, output, oversample.
#[derive(Default)]
struct SatUnit(Saturator);

impl Unit for SatUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&SaturatorSettings {
            on: b(v, 0),
            curve: Curve::from_index(f(v, 1).max(0.0) as u32),
            drive_db: f(v, 2).clamp(0.0, 36.0),
            tone_db: f(v, 3).clamp(-12.0, 12.0),
            mix: f(v, 4).clamp(0.0, 1.0),
            output_db: f(v, 5).clamp(-24.0, 12.0),
            oversample: (f(v, 6).max(1.0) as u32).min(4),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
}

/// Gate: on, threshold, return, range, attack, hold, release, sidechain.
#[derive(Default)]
struct GateUnit(Gate, Option<usize>);

impl Unit for GateUnit {
    fn set(&mut self, v: &[f32]) {
        self.1 = key_of(v);
        self.0.set(&GateSettings {
            on: b(v, 0),
            threshold_db: f(v, 1).clamp(-80.0, 0.0),
            return_db: f(v, 2).clamp(0.0, 24.0),
            range_db: f(v, 3).clamp(-80.0, 0.0),
            attack_ms: f(v, 4).clamp(0.02, 100.0),
            hold_ms: f(v, 5).clamp(0.0, 1000.0),
            release_ms: f(v, 6).clamp(1.0, 3000.0),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, ctx.key(self.1));
    }
}

/// Utility: on, gain, width, bass mono (Hz), mono, invert left, invert right, DC.
#[derive(Default)]
struct UtilUnit(Utility);

impl Unit for UtilUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&UtilitySettings {
            on: b(v, 0),
            gain_db: f(v, 1).clamp(-36.0, 36.0),
            width: f(v, 2).clamp(0.0, 4.0),
            bass_mono_hz: f(v, 3).clamp(0.0, 500.0),
            mono: b(v, 4),
            invert_left: b(v, 5),
            invert_right: b(v, 6),
            dc: b(v, 7),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

/// One of the devices whose settings [`Effect::from_floats`] reads.
trait FxDevice: Default + Send {
    const DEVICE: crate::devices::Device;
    fn apply(&mut self, e: &Effect);
    fn run(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx);
    fn tail(&self, _on: bool, _beat: f64) -> u64 {
        0
    }
    fn reduction(&self) -> f32 {
        0.0
    }
}

#[derive(Default)]
struct FxUnit<D: FxDevice> {
    dev: D,
    on: bool,
}

impl<D: FxDevice> Unit for FxUnit<D> {
    fn set(&mut self, v: &[f32]) {
        let mut padded = [0.0; FLOATS];
        let n = v.len().min(FLOATS);
        padded[..n].copy_from_slice(&v[..n]);
        for x in padded.iter_mut() {
            if !x.is_finite() {
                *x = 0.0;
            }
        }
        if let Some(e) = Effect::from_floats(D::DEVICE, &padded) {
            self.on = e.on();
            self.dev.apply(&e);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        if self.on {
            self.dev.run(l, r, ctx);
        }
    }
    fn tail(&self, beat: f64) -> u64 {
        self.dev.tail(self.on, beat)
    }
    fn reduction(&self) -> f32 {
        if self.on {
            self.dev.reduction()
        } else {
            0.0
        }
    }
}

/// The modulation effects ring a little after their input stops (as [`crate::effects::Effects::tail`]).
const SHORT_TAIL: u64 = crate::SAMPLE_RATE as u64 / 5;

impl FxDevice for AutoFilter {
    const DEVICE: crate::devices::Device = crate::devices::Device::AutoFilter;
    fn apply(&mut self, e: &Effect) {
        if let Effect::AutoFilter(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.process(l, r, &ctx.clock);
    }
    fn tail(&self, on: bool, _beat: f64) -> u64 {
        if on {
            SHORT_TAIL
        } else {
            0
        }
    }
}

impl FxDevice for Chorus {
    const DEVICE: crate::devices::Device = crate::devices::Device::Chorus;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Chorus(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.process(l, r);
    }
    fn tail(&self, on: bool, _beat: f64) -> u64 {
        if on {
            SHORT_TAIL
        } else {
            0
        }
    }
}

impl FxDevice for Phaser {
    const DEVICE: crate::devices::Device = crate::devices::Device::Phaser;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Phaser(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.process(l, r, &ctx.clock);
    }
    fn tail(&self, on: bool, _beat: f64) -> u64 {
        if on {
            SHORT_TAIL
        } else {
            0
        }
    }
}

impl FxDevice for Multiband {
    const DEVICE: crate::devices::Device = crate::devices::Device::Multiband;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Multiband(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.process(l, r);
    }
}

impl FxDevice for Glue {
    const DEVICE: crate::devices::Device = crate::devices::Device::Glue;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Glue(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.process(l, r);
    }
    fn reduction(&self) -> f32 {
        self.reduction
    }
}

impl FxDevice for Eq8 {
    const DEVICE: crate::devices::Device = crate::devices::Device::Eq8;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Eq8(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.process(l, r);
    }
}

impl FxDevice for Redux {
    const DEVICE: crate::devices::Device = crate::devices::Device::Redux;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Redux(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.process(l, r);
    }
}

/// Reverb: on, size, damp, width, predelay, mix; its buffers made with it.
struct ReverbUnit(ReverbFx);

fn reverb() -> ReverbUnit {
    let mut r = ReverbFx::default();
    r.give(Box::default());
    ReverbUnit(r)
}

impl Unit for ReverbUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Reverb(s)) = Effect::from_floats(crate::devices::Device::Reverb, v) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _beat: f64) -> u64 {
        self.0.tail()
    }
}

/// Delay: on, sync, beats, ms, feedback, ping-pong, tone, mix; its buffers made with it.
struct DelayUnit(DelayFx);

fn delay() -> DelayUnit {
    let mut d = DelayFx::default();
    d.give(Box::default());
    DelayUnit(d)
}

impl Unit for DelayUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Delay(s)) = Effect::from_floats(crate::devices::Device::Delay, v) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, beat: f64) -> u64 {
        self.0.tail(beat)
    }
}

/// Limiter: on, gain, ceiling, release. It looks ahead when made to and the block allows.
struct LimiterUnit {
    lim: InsertLimiter,
}

impl Unit for LimiterUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Limiter(s)) = Effect::from_floats(crate::devices::Device::Limiter, v) {
            self.lim.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        let ahead = self.lim.lookahead && ctx.lookahead;
        self.lim.limiter.process(l, r, ahead);
    }
    fn latency(&self) -> usize {
        self.lim.latency()
    }
    fn reduction(&self) -> f32 {
        self.lim.limiter.reduction
    }
}

/// One MIDI effect: the MIDI effects stage with that device alone. Its numbers are the
/// device's part of [`MidiFxSettings::from_floats`]'s, from where that part starts.
struct MidiUnit {
    fx: Box<MidiFx>,
    kind: usize,
}

/// Where each MIDI effect's numbers start in [`MidiFxSettings::from_floats`]'s list.
const MIDI_AT: [usize; 6] = [8, 16, 24, 28, 32, 40];

impl MidiUnit {
    fn new(kind: usize) -> Self {
        Self {
            fx: Box::default(),
            kind,
        }
    }
}

impl Unit for MidiUnit {
    fn set(&mut self, v: &[f32]) {
        let mut all = [0.0f32; crate::midifx::MIDIFX_FLOATS];
        all[0] = 1.0;
        all[1] = self.kind as f32;
        let at = MIDI_AT[self.kind];
        let n = (all.len() - at).min(8).min(v.len());
        all[at..at + n].copy_from_slice(&v[..n]);
        self.fx.set(&MidiFxSettings::from_floats(&all));
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        self.fx.process(events, spare, scratch, clock);
    }
    fn midi_active(&self) -> bool {
        self.fx.active()
    }
    fn midi_busy(&self) -> bool {
        self.fx.busy()
    }
    fn midi_reset(&mut self) {
        self.fx.reset();
    }
}
