//! Gate (code 4, a round-one device): opens above a threshold and closes a little below it
//! (hysteresis), holds, and turns the sound down by its range while closed; it can listen to a
//! sidechain. Its attack, hold and release are worked out at the device's sample rate. The
//! track's built-in chain runs the same [`Gate`] (`crate::devices::Gate`).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{clean, key_of, Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, gain_to_db};
use crate::instrument::InstrumentInfo;
use ripple_dsp::smooth::coef_ms_at;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 4;
/// How many numbers its settings take.
pub const FLOATS: usize = 8;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/gate.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 4,
    key: "gate",
    name: "Gate",
    role: Role::Audio,
    about: "Silences the sound when it falls below the threshold, to cut noise and bleed between hits. Return sets how far below it reopens, Range how far it closes, and Attack, Hold and Release how it moves. A sidechain lets another track open it.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("threshold", "Threshold", -80.0, 0.0, -40.0, "dB")
            .param("Gate threshold"),
        Field::linear("return", "Return", 0.0, 24.0, 3.0, ""),
        Field::linear("range", "Range", -80.0, 0.0, -80.0, "dB")
            .param("Gate range"),
        Field::linear("attack", "Attack", 0.02, 100.0, 0.5, ""),
        Field::linear("hold", "Hold", 0.0, 1000.0, 20.0, ""),
        Field::log("release", "Release", 1.0, 3000.0, 100.0, "ms")
            .param("Gate release"),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "gate", FLOATS, Role::Audio, |m| {
    Box::new(GateUnit(Gate::at_rate(m.sample_rate), None))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Gate: on, threshold, return, range, attack, hold, release, sidechain.
pub struct GateUnit(Gate, Option<usize>);

impl Unit for GateUnit {
    fn set(&mut self, v: &[f32]) {
        self.1 = key_of(v);
        let v = clean::<FLOATS>(v);
        self.0.set(&GateSettings {
            on: v[0] != 0.0,
            threshold_db: v[1].clamp(-80.0, 0.0),
            return_db: v[2].clamp(0.0, 24.0),
            range_db: v[3].clamp(-80.0, 0.0),
            attack_ms: v[4].clamp(0.02, 100.0),
            hold_ms: v[5].clamp(0.0, 1000.0),
            release_ms: v[6].clamp(1.0, 3000.0),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, ctx.key(self.1));
    }
}

// ---- The DSP ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateSettings {
    pub on: bool,
    /// It opens above this level, dBFS.
    pub threshold_db: f32,
    /// And closes this far below the threshold (hysteresis, dB), so it doesn't chatter.
    pub return_db: f32,
    /// How far down it turns the sound while closed, dB (negative; -80 or lower is silence).
    pub range_db: f32,
    pub attack_ms: f32,
    /// How long it stays open once the sound falls below the closing level.
    pub hold_ms: f32,
    pub release_ms: f32,
}

impl Default for GateSettings {
    fn default() -> Self {
        Self {
            on: false,
            threshold_db: -40.0,
            return_db: 3.0,
            range_db: -80.0,
            attack_ms: 0.5,
            hold_ms: 20.0,
            release_ms: 100.0,
        }
    }
}

/// Whether the gate is open after hearing level `x_db`: it opens at the threshold and closes
/// `ret` dB below it.
pub fn gate_open(open: bool, x_db: f32, threshold: f32, ret: f32) -> bool {
    if open {
        x_db >= threshold - ret.max(0.0)
    } else {
        x_db >= threshold
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Gate {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: GateSettings,
    attack: f32,
    release: f32,
    hold: u32,
    pub(crate) closed_gain: f32,
    open: bool,
    /// Frames it stays open after falling below the closing level.
    held: u32,
    /// The gain in use, 0..1 (closed_gain..1).
    pub(crate) env: f32,
    /// How far down it is now, dB (for a meter).
    pub reduction: f32,
}

impl Default for Gate {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Gate {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: GateSettings::default(),
            attack: 0.0,
            release: 0.0,
            hold: 0,
            closed_gain: 0.0,
            open: false,
            held: 0,
            env: 0.0,
            reduction: 0.0,
        }
    }

    pub fn set(&mut self, s: &GateSettings) {
        if s.on && !self.s.on {
            *self = Gate::at_rate(self.fs);
            self.env = 1.0;
            self.open = true;
        }
        self.s = *s;
        self.attack = coef_ms_at(s.attack_ms, self.fs);
        self.release = coef_ms_at(s.release_ms, self.fs);
        self.hold = (s.hold_ms.max(0.0) * 0.001 * self.fs) as u32;
        self.closed_gain = if s.range_db <= -80.0 {
            0.0
        } else {
            db_to_gain(s.range_db.min(0.0))
        };
    }

    /// Gates the block; `key` (the same length) is what it listens to in place of the sound
    /// itself, for a sidechain.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        self.reduction = 0.0;
        if !self.s.on {
            return;
        }
        let s = self.s;
        let open_at = db_to_gain(s.threshold_db);
        let close_at = db_to_gain(s.threshold_db - s.return_db.max(0.0));
        let mut env = self.env;
        let mut lowest = 1.0f32;
        for i in 0..left.len() {
            let x = match key {
                Some((kl, kr)) => kl[i].abs().max(kr[i].abs()),
                None => left[i].abs().max(right[i].abs()),
            };
            // gate_open, in gains: no logarithm per frame.
            if x >= open_at || (self.open && x >= close_at) {
                self.open = true;
                self.held = self.hold;
            } else if self.held > 0 {
                self.held -= 1;
            } else {
                self.open = false;
            }
            let target = if self.open { 1.0 } else { self.closed_gain };
            let a = if target > env {
                self.attack
            } else {
                self.release
            };
            // Within a hair (-100 dB) of the target, land on it: the gap would otherwise stall
            // a rounding step away, or shrink into denormals.
            let d = env - target;
            env = target + if d.abs() < 1e-5 { 0.0 } else { a * d };
            lowest = lowest.min(env);
            left[i] *= env;
            right[i] *= env;
        }
        self.env = if env.is_finite() { env } else { 1.0 };
        self.reduction = gain_to_db(lowest).max(-80.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_hold_and_release_hold_in_ms_at_every_rate() {
        // On, -20 dB threshold, silence when closed, fast attack, 50 ms hold, 1 ms release.
        let v = [1.0, -20.0, 0.0, -80.0, 0.02, 50.0, 1.0, 0.0];
        for fs in RATES {
            let mut u = unit(CODE, fs, &v);
            let c = ctx(fs);
            // 100 ms loud, then quiet (under the threshold): it closes 50 ms later.
            let n = (fs * 0.3) as usize;
            let loud = (fs * 0.1) as usize;
            let mut l: Vec<f32> = (0..n).map(|i| if i < loud { 0.5 } else { 0.05 }).collect();
            let mut r = l.clone();
            blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
            let shut = l[loud..].iter().position(|v| *v < 0.025).unwrap() as f32 * 1000.0 / fs;
            assert!((shut - 50.0).abs() < 1.0, "{fs}: {shut} ms");
        }
    }
}
