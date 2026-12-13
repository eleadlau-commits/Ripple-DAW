//! Redux (code 15, a round-one device): a sample-and-hold rate reducer (its rate in Hz, held
//! against the device's sample rate) and a uniform quantiser, with dry/wet. The track's built-in
//! chain runs the same [`Redux`] (`crate::inserts::Redux`).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::devices::Device;
use crate::effects::{effect_of, Effect};
use crate::instrument::InstrumentInfo;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 15;
/// How many numbers its settings take.
pub const FLOATS: usize = 4;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/redux.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 15,
    key: "redux",
    name: "Redux",
    role: Role::Audio,
    about: "Lo-fi by numbers: fewer bits and a lower sample rate. Bits goes from 16 down to 1, and Rate sets how often the sound is sampled. Dry/Wet blends in the clean sound.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("bits", "Bits", 1.0, 16.0, 8.0, ""),
        Field::linear("rate", "Rate", 100.0, 48000.0, 8000.0, ""),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 1.0, ""),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "redux", FLOATS, Role::Audio, |m| {
    Box::new(ReduxUnit {
        dev: Redux::at_rate(m.sample_rate),
        on: false,
    })
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Redux: on, bits, rate (Hz), mix.
pub struct ReduxUnit {
    dev: Redux,
    on: bool,
}

impl Unit for ReduxUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Redux(s)) = effect_of(Device::Redux, v) {
            self.on = s.on;
            self.dev.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        if self.on {
            self.dev.process(l, r);
        }
    }
}

// ---- The DSP ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReduxSettings {
    pub on: bool,
    /// Bit depth, 1..16 (fractions step smoothly between depths).
    pub bits: f32,
    /// The rate it samples at, Hz (48 000: untouched).
    pub rate: f32,
    pub mix: f32,
}

impl Default for ReduxSettings {
    fn default() -> Self {
        Self {
            on: false,
            bits: 8.0,
            rate: 8000.0,
            mix: 1.0,
        }
    }
}

/// `x` on a grid of 2^(bits-1) steps per unit (a mid-tread quantiser).
#[inline]
pub fn crush(x: f32, steps: f32) -> f32 {
    (x * steps).round() / steps
}

#[derive(Debug, Clone, Copy)]
pub struct Redux {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ReduxSettings,
    phase: f32,
    held: [f32; 2],
}

impl Default for Redux {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Redux {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: ReduxSettings::default(),
            phase: 0.0,
            held: [0.0; 2],
        }
    }

    pub fn set(&mut self, s: &ReduxSettings) {
        if s.on && !self.s.on {
            *self = Redux::at_rate(self.fs);
            self.phase = 1.0;
        }
        self.s = *s;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let step = (self.s.rate / self.fs).clamp(0.001, 1.0);
        let steps = 2f32.powf(self.s.bits.clamp(1.0, 16.0) - 1.0);
        let mix = self.s.mix.clamp(0.0, 1.0);
        let mut phase = self.phase;
        for i in 0..left.len() {
            phase += step;
            if phase >= 1.0 {
                phase -= 1.0;
                self.held = [crush(left[i], steps), crush(right[i], steps)];
            }
            left[i] = self.held[0] * mix + left[i] * (1.0 - mix);
            right[i] = self.held[1] * mix + right[i] * (1.0 - mix);
        }
        self.phase = phase;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_rate_holds_in_hz_at_every_rate() {
        // On, 16 bits, sampling at 1 kHz, all wet: a new level every millisecond.
        let v = [1.0, 16.0, 1000.0, 1.0];
        for fs in RATES {
            let mut u = unit(CODE, fs, &v);
            let c = ctx(fs);
            let n = (fs * 0.1) as usize;
            let mut l: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
            let mut r = l.clone();
            blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
            let steps = l.windows(2).filter(|w| w[0] != w[1]).count();
            assert!((steps as i32 - 100).abs() <= 1, "{fs}: {steps}");
        }
    }
}
