//! Compressor (code 2, a round-one device): a stereo-linked feed-forward compressor with a soft
//! knee and a sidechain, its attack and release worked out at the device's sample rate. The
//! track's built-in chain and the master run the same [`Compressor`] (`crate::fx::Compressor`).
//! The static curve ([`gain_reduction`]) is the textbook one (e.g. D. Giannoulis, M. Massberg,
//! J. D. Reiss, "Digital Dynamic Range Compressor Design: A Tutorial and Analysis", JAES 2012).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{clean, key_of, Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, fast_db, fast_gain, glide_step};
use crate::instrument::InstrumentInfo;
use ripple_dsp::smooth::coef_ms_at;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 2;
/// How many numbers its settings take.
pub const FLOATS: usize = 8;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/comp.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 2,
    key: "comp",
    name: "Compressor",
    role: Role::Audio,
    about: "A compressor: above the threshold it turns the sound down by the ratio, with attack, release, knee and makeup gain. Its meter shows the gain reduction. With a sidechain it listens to another track, for ducking.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("threshold", "Threshold", -60.0, 0.0, -18.0, "dB")
            .param("Compressor threshold"),
        Field::log("ratio", "Ratio", 1.0, 100.0, 4.0, ":1")
            .param("Compressor ratio"),
        Field::log("attack", "Attack", 0.1, 300.0, 10.0, "ms")
            .param("Compressor attack"),
        Field::log("release", "Release", 5.0, 3000.0, 120.0, "ms")
            .param("Compressor release"),
        Field::linear("knee", "Knee", 0.0, 24.0, 6.0, ""),
        Field::linear("makeup", "Makeup", -12.0, 36.0, 0.0, "dB")
            .param("Compressor makeup"),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "comp", FLOATS, Role::Audio, |m| {
    Box::new(CompUnit {
        comp: Compressor::at_rate(m.sample_rate),
        on: false,
        key: None,
    })
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Compressor: on, threshold, ratio, attack, release, knee, makeup, sidechain.
pub struct CompUnit {
    comp: Compressor,
    on: bool,
    key: Option<usize>,
}

impl Unit for CompUnit {
    fn set(&mut self, v: &[f32]) {
        self.key = key_of(v);
        let v = clean::<FLOATS>(v);
        self.on = v[0] != 0.0;
        self.comp.set(&CompSettings {
            on: self.on,
            threshold_db: v[1].clamp(-60.0, 0.0),
            ratio: v[2].clamp(1.0, 100.0),
            attack_ms: v[3].clamp(0.1, 300.0),
            release_ms: v[4].clamp(5.0, 3000.0),
            knee_db: v[5].clamp(0.0, 24.0),
            makeup_db: v[6].clamp(-12.0, 36.0),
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

// ---- The DSP ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompSettings {
    pub on: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
}

impl Default for CompSettings {
    fn default() -> Self {
        Self {
            on: false,
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            knee_db: 6.0,
            makeup_db: 0.0,
        }
    }
}

/// How much a level `x_db` is turned down, in dB (zero or negative): the static curve, with a
/// soft knee `knee` dB wide around the threshold.
pub fn gain_reduction(x_db: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
    let slope = 1.0 / ratio.max(1.0) - 1.0;
    let over = x_db - threshold;
    if knee > 0.0 && 2.0 * over.abs() <= knee {
        let k = over + knee / 2.0;
        slope * k * k / (2.0 * knee)
    } else if over > 0.0 {
        slope * over
    } else {
        0.0
    }
}

/// A stereo-linked feed-forward compressor; the detector follows the louder channel.
///
/// New settings glide in across the next block, as the EQ's coefficients do: the makeup gain
/// (applied straight to the sound) and the threshold, ratio and knee (so a fast attack doesn't
/// turn a jump into a click). A block whose settings didn't change runs the plain loop.
#[derive(Debug, Clone, Copy)]
pub struct Compressor {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    /// The settings it is going to (the threshold, ratio, knee and makeup glide there).
    s: CompSettings,
    attack: f32,
    release: f32,
    /// The makeup gain in use and the one it glides to.
    makeup: f32,
    makeup_to: f32,
    /// The threshold, ratio and knee in use (their targets are in `s`).
    curve: Curve,
    /// The gain reduction in use, dB.
    env: f32,
    /// The deepest reduction in the last block, dB (for the meter).
    pub reduction: f32,
}

/// A compressor's static curve: threshold and knee in dB, and the ratio.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Curve {
    threshold: f32,
    ratio: f32,
    knee: f32,
}

impl Curve {
    fn of(s: &CompSettings) -> Self {
        Self {
            threshold: s.threshold_db,
            ratio: s.ratio,
            knee: s.knee_db,
        }
    }

    /// The level below which nothing is turned down.
    fn quiet_db(&self) -> f32 {
        self.threshold - self.knee.max(0.0) / 2.0
    }
}

impl Default for Compressor {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Compressor {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: CompSettings::default(),
            attack: 0.0,
            release: 0.0,
            makeup: 0.0,
            makeup_to: 0.0,
            curve: Curve::default(),
            env: 0.0,
            reduction: 0.0,
        }
    }

    pub fn set(&mut self, s: &CompSettings) {
        if s.on && !self.s.on {
            // Switched on: nothing is turned down yet, the curve starts where it is set, and
            // the makeup rises from unity.
            self.env = 0.0;
            self.makeup = 1.0;
            self.curve = Curve::of(s);
        }
        self.s = *s;
        self.attack = coef_ms_at(s.attack_ms, self.fs);
        self.release = coef_ms_at(s.release_ms, self.fs);
        self.makeup_to = db_to_gain(s.makeup_db);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_keyed(left, right, None);
    }

    /// Compresses the block; `key` (the same length) is what the detector listens to in place
    /// of the sound itself, for a sidechain.
    pub fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<(&[f32], &[f32])>,
    ) {
        self.reduction = 0.0;
        if !self.s.on {
            return;
        }
        let to = Curve::of(&self.s);
        if self.makeup == self.makeup_to && self.curve == to {
            self.run::<false>(left, right, key, to);
        } else {
            self.run::<true>(left, right, key, to);
        }
        self.makeup = self.makeup_to;
        self.curve = to;
    }

    /// The compressor's loop; with `GLIDE` the curve and the makeup move from where they are
    /// to `to` and `makeup_to` across the block.
    #[inline(always)]
    fn run<const GLIDE: bool>(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<(&[f32], &[f32])>,
        to: Curve,
    ) {
        let n = left.len();
        let from = self.curve;
        let (mut threshold, mut ratio, mut knee) = (from.threshold, from.ratio, from.knee);
        let mut makeup = if GLIDE { self.makeup } else { self.makeup_to };
        let (dt, dr, dk, dm) = if GLIDE {
            (
                glide_step(from.threshold, to.threshold, n),
                glide_step(from.ratio, to.ratio, n),
                glide_step(from.knee, to.knee, n),
                glide_step(self.makeup, self.makeup_to, n),
            )
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let mut env = self.env;
        let mut deepest = 0.0f32;
        // Below the knee nothing is turned down: skip the logarithms there.
        let quiet = db_to_gain(from.quiet_db().min(to.quiet_db()));
        for i in 0..n {
            if GLIDE {
                threshold += dt;
                ratio += dr;
                knee += dk;
                makeup += dm;
            }
            let x = match key {
                Some((kl, kr)) => kl[i].abs().max(kr[i].abs()),
                None => left[i].abs().max(right[i].abs()),
            };
            let target = if x < quiet {
                0.0
            } else {
                gain_reduction(fast_db(x), threshold, ratio, knee)
            };
            let a = if target < env {
                self.attack
            } else {
                self.release
            };
            env = target + a * (env - target);
            if env > -1e-6 {
                env = 0.0;
            }
            deepest = deepest.min(env);
            let g = if env == 0.0 {
                makeup
            } else {
                fast_gain(env) * makeup
            };
            left[i] *= g;
            right[i] *= g;
        }
        self.env = if env.is_finite() { env } else { 0.0 };
        self.reduction = deepest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_attack_holds_in_milliseconds_at_every_rate() {
        // A steady 0 dBFS square, 20 dB over: how long until it is 10 dB down.
        let s = CompSettings {
            on: true,
            threshold_db: -20.0,
            ratio: 100.0,
            attack_ms: 20.0,
            release_ms: 200.0,
            knee_db: 0.0,
            makeup_db: 0.0,
        };
        let mut ms = vec![];
        for fs in RATES {
            let mut c = Compressor::at_rate(fs);
            c.set(&s);
            let n = (fs * 0.2) as usize;
            let (mut l, mut r) = (vec![1.0f32; n], vec![1.0f32; n]);
            blocks(&mut l, &mut r, |a, b| c.process(a, b));
            let at = l.iter().position(|v| *v < 0.316).unwrap();
            ms.push(at as f32 * 1000.0 / fs);
        }
        for m in &ms {
            assert!((m - ms[1]).abs() < 0.1, "{ms:?}");
        }
    }
}
