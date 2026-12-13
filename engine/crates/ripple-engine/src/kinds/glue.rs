//! Glue Compressor (code 12, a round-one device): a bus compressor whose auto release blends a
//! fast and a slow envelope (our own take on the program-dependent release described for bus
//! compressors), with a range, a soft clip and dry/wet; the curve is
//! [`crate::fx::gain_reduction`]. Its attack and releases are worked out at the device's sample
//! rate. The track's built-in chain runs the same [`Glue`] (`crate::inserts::Glue`).

use ripple_device_sdk::{Field, Manifest, Saved};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::devices::Device;
use crate::effects::{effect_of, soft_clip, Effect};
use crate::fx::{db_to_gain, fast_db, fast_gain, gain_reduction};
use crate::instrument::InstrumentInfo;
use ripple_dsp::smooth::coef_ms_at;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 12;
/// How many numbers its settings take.
pub const FLOATS: usize = 9;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/glue.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 12,
    key: "glue",
    name: "Glue Compressor",
    role: Role::Audio,
    about: "A bus compressor for gluing tracks together. Ratio is 2, 4 or 10; release 0 is Auto. Range limits how far it turns down, Clip soft-clips the output, and Dry/Wet allows parallel compression.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("threshold", "Threshold", -40.0, 0.0, -12.0, ""),
        Field::int("ratio", "Ratio", 2.0, 10.0, 4.0).saved(Saved::Exactly(&[2.0, 4.0, 10.0])),
        Field::linear("attack", "Attack", 0.01, 30.0, 3.0, ""),
        Field::linear("release", "Release", 0.0, 1200.0, 0.0, ""),
        Field::linear("makeup", "Makeup", 0.0, 24.0, 0.0, ""),
        Field::linear("range", "Range", -70.0, 0.0, -40.0, ""),
        Field::flag("clip", "Clip", false),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 1.0, ""),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "glue", FLOATS, Role::Audio, |m| {
    Box::new(GlueUnit {
        dev: Glue::at_rate(m.sample_rate),
        on: false,
    })
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Glue Compressor: on, threshold, ratio, attack, release (0 auto), makeup, range, soft clip,
/// mix.
pub struct GlueUnit {
    dev: Glue,
    on: bool,
}

impl Unit for GlueUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Glue(s)) = effect_of(Device::Glue, v) {
            self.on = s.on;
            self.dev.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        if self.on {
            self.dev.process(l, r);
        }
    }
    fn reduction(&self) -> f32 {
        if self.on {
            self.dev.reduction
        } else {
            0.0
        }
    }
}

// ---- The DSP ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlueSettings {
    pub on: bool,
    pub threshold_db: f32,
    /// 2, 4 or 10 (any value works).
    pub ratio: f32,
    pub attack_ms: f32,
    /// 0: auto (a fast and a slow release blended, so it breathes with the music).
    pub release_ms: f32,
    pub makeup_db: f32,
    /// The most it turns down, dB (negative).
    pub range_db: f32,
    /// A soft clip after the makeup, so it can't go over 0 dBFS.
    pub soft_clip: bool,
    /// Dry/wet, 0..1 (parallel compression).
    pub mix: f32,
}

impl Default for GlueSettings {
    fn default() -> Self {
        Self {
            on: false,
            threshold_db: -12.0,
            ratio: 4.0,
            attack_ms: 3.0,
            release_ms: 0.0,
            makeup_db: 0.0,
            range_db: -40.0,
            soft_clip: false,
            mix: 1.0,
        }
    }
}

/// The Glue's soft clip: untouched below -6 dBFS, then rounded off into 0 dBFS.
#[inline]
pub fn glue_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.5 {
        x
    } else {
        // The excess through a tanh-like curve (slope 1 at 0, so no kink), reaching 0 dBFS at
        // +6 dBFS in.
        (0.5 + 0.5 * soft_clip(2.0 * (a - 0.5))).min(1.0) * x.signum()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Glue {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: GlueSettings,
    attack: f32,
    fast: f32,
    slow: f32,
    env_fast: f32,
    env_slow: f32,
    makeup: f32,
    mix: f32,
    /// The deepest reduction in the last block, dB.
    pub reduction: f32,
}

impl Default for Glue {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Glue {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: GlueSettings::default(),
            attack: 0.0,
            fast: 0.0,
            slow: 0.0,
            env_fast: 0.0,
            env_slow: 0.0,
            makeup: 0.0,
            mix: 0.0,
            reduction: 0.0,
        }
    }

    pub fn set(&mut self, s: &GlueSettings) {
        if s.on && !self.s.on {
            *self = Glue::at_rate(self.fs);
            self.makeup = db_to_gain(s.makeup_db);
            self.mix = s.mix.clamp(0.0, 1.0);
        }
        self.s = *s;
        let fs = self.fs;
        self.attack = coef_ms_at(s.attack_ms.max(0.01), fs);
        if s.release_ms > 0.0 {
            self.fast = coef_ms_at(s.release_ms, fs);
            self.slow = self.fast;
        } else {
            self.fast = coef_ms_at(150.0, fs);
            self.slow = coef_ms_at(1500.0, fs);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.reduction = 0.0;
        if !self.s.on {
            return;
        }
        let s = self.s;
        let (m0, m1) = (self.makeup, db_to_gain(s.makeup_db));
        let (x0, x1) = (self.mix, s.mix.clamp(0.0, 1.0));
        let n = left.len();
        let mut deepest = 0.0f32;
        let (mut ef, mut es) = (self.env_fast, self.env_slow);
        let range = s.range_db.min(0.0);
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let makeup = m0 + (m1 - m0) * t;
            let mix = x0 + (x1 - x0) * t;
            let (l, r) = (left[i], right[i]);
            let peak = l.abs().max(r.abs());
            let target = if peak < 1e-6 {
                0.0
            } else {
                gain_reduction(fast_db(peak), s.threshold_db, s.ratio, 6.0).max(range)
            };
            let step = |env: f32, release: f32| {
                let a = if target < env { self.attack } else { release };
                target + a * (env - target)
            };
            ef = step(ef, self.fast);
            es = step(es, self.slow);
            let env = 0.65 * ef + 0.35 * es;
            deepest = deepest.min(env);
            let g = fast_gain(env) * makeup;
            let (mut wl, mut wr) = (l * g, r * g);
            if s.soft_clip {
                wl = glue_clip(wl);
                wr = glue_clip(wr);
            }
            left[i] = l + (wl - l) * mix;
            right[i] = r + (wr - r) * mix;
        }
        let fix = |x: f32| if x.is_finite() && x < -1e-6 { x } else { 0.0 };
        self.env_fast = fix(ef);
        self.env_slow = fix(es);
        self.makeup = m1;
        self.mix = x1;
        self.reduction = deepest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_attack_holds_in_ms_at_every_rate() {
        // On, -30 dB, ratio 10, 10 ms attack, 100 ms release, no makeup, full range, all wet.
        let v = [1.0, -30.0, 10.0, 10.0, 100.0, 0.0, -60.0, 0.0, 1.0];
        let mut ms = vec![];
        for fs in RATES {
            let mut u = unit(CODE, fs, &v);
            let c = ctx(fs);
            let n = (fs * 0.2) as usize;
            let (mut l, mut r) = (vec![0.5f32; n], vec![0.5f32; n]);
            blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
            ms.push(l.iter().position(|x| *x < 0.25).unwrap() as f32 * 1000.0 / fs);
        }
        for m in &ms {
            assert!((m - ms[1]).abs() < 0.1, "{ms:?}");
        }
    }
}
