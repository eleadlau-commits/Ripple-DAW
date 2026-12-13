//! Envelope Follower (code 85, a modulator): a peak detector with separate rise and fall times
//! (one-pole smoothing, U. Zölzer, ed., *DAFX: Digital Audio Effects*, 2nd ed., Wiley 2011,
//! ch. 4), its value (0..1, once a block) driving its mappings as a rack's macro does
//! ([`crate::modulators`]). Its times read the sample rate from the context each block.

use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::modulators::smoothing_at;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const FOLLOWER: u16 = 85;
/// How many numbers its settings take.
pub const FOLLOWER_N: usize = 6;

pub const KINDS: &[KindInfo] = &[KindInfo::new(
    FOLLOWER,
    "envFollower",
    FOLLOWER_N,
    Role::Audio,
    |_| Box::<FollowerUnit>::default(),
)
.modulator()];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

// ---- The modulator ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FollowerSettings {
    pub on: bool,
    /// Gain before it is measured, dB (-24..24).
    pub gain_db: f32,
    pub rise_ms: f32,
    pub fall_ms: f32,
    /// How far it moves, 0..1.
    pub amount: f32,
    /// Louder moves the value down from 1, not up from 0.
    pub invert: bool,
}

impl Default for FollowerSettings {
    fn default() -> Self {
        Self {
            on: false,
            gain_db: 0.0,
            rise_ms: 10.0,
            fall_ms: 200.0,
            amount: 1.0,
            invert: false,
        }
    }
}

impl FollowerSettings {
    /// on, gain (dB), rise (ms), fall (ms), amount, invert.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < FOLLOWER_N {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            gain_db: v[1].clamp(-24.0, 24.0),
            rise_ms: v[2].clamp(0.1, 1000.0),
            fall_ms: v[3].clamp(1.0, 5000.0),
            amount: v[4].clamp(0.0, 1.0),
            invert: v[5] != 0.0,
        })
    }

    pub fn to_floats(&self) -> [f32; FOLLOWER_N] {
        [
            self.on as u32 as f32,
            self.gain_db,
            self.rise_ms,
            self.fall_ms,
            self.amount,
            self.invert as u32 as f32,
        ]
    }
}

/// The follower's value 0..1 for a level (linear, after its gain).
pub fn follower_value(s: &FollowerSettings, level: f32) -> f32 {
    let x = level.clamp(0.0, 1.0) * s.amount;
    if s.invert {
        1.0 - x
    } else {
        x
    }
}

#[derive(Debug, Clone, Default)]
pub struct FollowerUnit {
    s: FollowerSettings,
    level: f32,
    gain: f32,
}

impl Unit for FollowerUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = FollowerSettings::from_floats(&clean::<FOLLOWER_N>(v)) {
            self.s = s;
            self.gain = crate::fx::db_to_gain(s.gain_db);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        let n = l.len();
        let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs())) * self.gain;
        let peak = if peak.is_finite() { peak } else { 0.0 };
        let ms = if peak > self.level {
            self.s.rise_ms
        } else {
            self.s.fall_ms
        };
        self.level += (peak - self.level) * smoothing_at(ms, n, ctx.sample_rate);
        if self.level < 1e-9 {
            self.level = 0.0;
        }
    }
    fn modulation(&self) -> Option<f32> {
        self.s.on.then(|| follower_value(&self.s, self.level))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_rise_holds_in_ms_at_every_rate() {
        // On, a 50 ms rise: after 50 ms of full level it is about 63% of the way up.
        let s = FollowerSettings {
            on: true,
            rise_ms: 50.0,
            ..Default::default()
        };
        for fs in RATES {
            let mut u = FollowerUnit::default();
            u.set(&s.to_floats());
            let c = ctx(fs);
            let n = (fs * 0.05) as usize;
            let (mut l, mut r) = (vec![1.0; n], vec![1.0; n]);
            blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
            let v = u.modulation().unwrap();
            assert!((v - 0.632).abs() < 0.02, "{fs}: {v}");
        }
    }
}
