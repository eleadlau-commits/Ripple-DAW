//! Limiter (code 13, a round-one device): the master's brickwall limiter
//! ([`crate::master::Limiter`]) as a device. It looks ahead [`LOOKAHEAD`] frames (and its
//! latency is compensated) where the engine compensates latency; otherwise it limits without
//! delay. Its release is worked out at the device's sample rate; the look-ahead stays 64 frames
//! (1.33 ms at 48 kHz) at any rate. The track's built-in chain runs the same [`InsertLimiter`]
//! (`crate::inserts::InsertLimiter`).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::devices::Device;
use crate::effects::Effect;
use crate::instrument::InstrumentInfo;
use crate::master::{Limiter, LimiterSettings, LOOKAHEAD};

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 13;
/// How many numbers its settings take.
pub const FLOATS: usize = 4;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/limiter.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 13,
    key: "limiter",
    name: "Limiter",
    role: Role::Audio,
    about: "Holds peaks under a ceiling with look-ahead, so nothing goes over. Gain pushes the level up into it, and Release sets how quickly it lets go.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("gain", "Gain", 0.0, 24.0, 0.0, ""),
        Field::linear("ceiling", "Ceiling", -24.0, 0.0, -0.3, ""),
        Field::linear("release", "Release", 1.0, 1000.0, 100.0, ""),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "limiter", FLOATS, Role::Audio, |m| {
    Box::new(LimiterUnit {
        lim: InsertLimiter::at_rate(m.sample_rate, m.lookahead),
    })
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Limiter: on, gain, ceiling, release. It looks ahead when made to and the block allows.
pub struct LimiterUnit {
    lim: InsertLimiter,
}

impl Unit for LimiterUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Limiter(s)) = Effect::from_floats(Device::Limiter, v) {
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

// ---- The DSP ----

/// A track's Limiter: the master's brickwall limiter. It looks ahead (and its latency is
/// compensated) where the engine compensates latency; otherwise it limits without delay.
#[derive(Debug, Clone, Copy, Default)]
pub struct InsertLimiter {
    pub limiter: Limiter,
    /// Whether it may look ahead (set once, from the engine's latency budget).
    pub lookahead: bool,
}

impl InsertLimiter {
    /// One running at sample rate `fs`, looking ahead if `lookahead`.
    pub fn at_rate(fs: f32, lookahead: bool) -> Self {
        Self {
            limiter: Limiter::at_rate(fs),
            lookahead,
        }
    }

    pub fn set(&mut self, s: &LimiterSettings) {
        self.limiter.set(s);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.limiter.process(left, right, self.lookahead);
    }

    /// The frames it makes the sound late.
    pub fn latency(&self) -> usize {
        if self.lookahead && self.limiter.on() {
            LOOKAHEAD
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_release_holds_in_ms_at_every_rate() {
        // On, +12 dB into a -6 dB ceiling, 100 ms release, no look-ahead.
        let v = [1.0, 12.0, -6.0, 100.0];
        let mut ms = vec![];
        for fs in RATES {
            let mut u = unit(CODE, fs, &v);
            let c = ctx(fs);
            // A loud burst, then quiet: how long the gain takes to come most of the way back.
            let n = (fs * 1.0) as usize;
            let loud = (fs * 0.1) as usize;
            let mut l: Vec<f32> = (0..n).map(|i| if i < loud { 1.0 } else { 0.01 }).collect();
            let mut r = l.clone();
            blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
            let back = l[loud..].iter().position(|x| *x > 0.03).unwrap();
            ms.push(back as f32 * 1000.0 / fs);
            assert!(l.iter().all(|x| x.abs() <= 0.502), "{fs}");
        }
        for m in &ms {
            assert!((m - ms[1]).abs() < 0.5, "{ms:?}");
        }
    }
}
