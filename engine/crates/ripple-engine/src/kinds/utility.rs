//! Utility (code 5, a round-one device): gain, stereo width, mono and bass mono, phase invert
//! per side and a DC blocker. Its bass-mono high pass and its DC blocker's 5 Hz corner are
//! worked out at the device's sample rate. The track's built-in chain runs the same [`Utility`]
//! (`crate::devices::Utility`).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::instrument::InstrumentInfo;
use ripple_dsp::smooth::rescale_pole;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 5;
/// How many numbers its settings take.
pub const FLOATS: usize = 8;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/utility.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 5,
    key: "utility",
    name: "Utility",
    role: Role::Audio,
    about: "Gain, stereo width, mono and phase in one place. Bass Mono makes the low end mono below a frequency, and DC removes an offset. Handy at the end of a chain or for checking a mix in mono.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("gain", "Gain", -36.0, 36.0, 0.0, "dB")
            .param("Utility gain"),
        Field::linear("width", "Width", 0.0, 4.0, 1.0, "")
            .param("Utility width"),
        Field::linear("bassMono", "Bass mono", 0.0, 500.0, 0.0, ""),
        Field::flag("mono", "Mono", false),
        Field::flag("invertLeft", "Invert left", false),
        Field::flag("invertRight", "Invert right", false),
        Field::flag("dc", "Dc", false),
    ],
    saved_order: &["on", "gain", "width", "mono", "bassMono", "invertLeft", "invertRight", "dc"],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "utility", FLOATS, Role::Audio, |m| {
    Box::new(UtilUnit(Utility::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Utility: on, gain, width, bass mono (Hz), mono, invert left, invert right, DC.
pub struct UtilUnit(Utility);

impl Unit for UtilUnit {
    fn set(&mut self, v: &[f32]) {
        let v = clean::<FLOATS>(v);
        let b = |i: usize| v[i] != 0.0;
        self.0.set(&UtilitySettings {
            on: b(0),
            gain_db: v[1].clamp(-36.0, 36.0),
            width: v[2].clamp(0.0, 4.0),
            bass_mono_hz: v[3].clamp(0.0, 500.0),
            mono: b(4),
            invert_left: b(5),
            invert_right: b(6),
            dc: b(7),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

// ---- The DSP ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UtilitySettings {
    pub on: bool,
    pub gain_db: f32,
    /// Stereo width: 0 mono, 1 as it is, up to 4 (400%).
    pub width: f32,
    pub mono: bool,
    /// Below this frequency the sound is made mono (Hz); 0 is off.
    pub bass_mono_hz: f32,
    pub invert_left: bool,
    pub invert_right: bool,
    /// Takes out DC (a 5 Hz one-pole high-pass on each channel).
    pub dc: bool,
}

impl Default for UtilitySettings {
    fn default() -> Self {
        Self {
            on: false,
            gain_db: 0.0,
            width: 1.0,
            mono: false,
            bass_mono_hz: 0.0,
            invert_left: false,
            invert_right: false,
            dc: false,
        }
    }
}

/// The DC blocker's pole: a 5 Hz corner at the standard rate ([`rescale_pole`] it at another).
pub const DC_POLE: f32 = 1.0 - std::f32::consts::TAU * 5.0 / 48_000.0;

/// One frame of a DC blocker (y = x - x₁ + R y₁) at the standard rate; `z` holds x₁ and y₁.
#[inline]
pub fn dc_block(z: &mut [f32; 2], x: f32) -> f32 {
    dc_block_with(z, x, DC_POLE)
}

/// [`dc_block`] with pole `pole` (`rescale_pole(DC_POLE, fs)` at sample rate `fs`).
#[inline]
pub fn dc_block_with(z: &mut [f32; 2], x: f32, pole: f32) -> f32 {
    let y = x - z[0] + pole * z[1];
    *z = [x, y];
    y
}

/// One frame through the utility's matrix: phase, then mid and side, the side scaled by
/// `width`, back to left and right.
pub fn width_frame(l: f32, r: f32, width: f32) -> (f32, f32) {
    let m = 0.5 * (l + r);
    let s = 0.5 * (l - r) * width;
    (m + s, m - s)
}

#[derive(Debug, Clone, Copy)]
pub struct Utility {
    /// The sample rate, Hz (from the device's context), and the DC blocker's pole at it.
    fs: f32,
    pole: f32,
    s: UtilitySettings,
    /// Gain, width and the two phase signs in use at the end of the last block.
    current: [f32; 4],
    /// High-passes the side, so the bass is mono.
    bass: Biquad,
    dc: [[f32; 2]; 2],
}

impl Default for Utility {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Utility {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            pole: rescale_pole(DC_POLE, fs),
            s: UtilitySettings::default(),
            current: [0.0; 4],
            bass: Biquad::default(),
            dc: [[0.0; 2]; 2],
        }
    }

    fn targets(s: &UtilitySettings) -> [f32; 4] {
        let sign = |inv: bool| if inv { -1.0 } else { 1.0 };
        [
            db_to_gain(s.gain_db),
            if s.mono { 0.0 } else { s.width.clamp(0.0, 4.0) },
            sign(s.invert_left),
            sign(s.invert_right),
        ]
    }

    pub fn set(&mut self, s: &UtilitySettings) {
        if s.on && !self.s.on {
            *self = Utility::at_rate(self.fs);
            self.current = Self::targets(s);
        }
        self.s = *s;
        self.bass.set(Coefs::high_pass_at(s.bass_mono_hz, self.fs as f64));
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let n = left.len();
        let to = Self::targets(&self.s);
        let from = self.current;
        let bass = !self.bass.is_identity();
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let g = |k: usize| from[k] + (to[k] - from[k]) * t;
            let (l, r) = (left[i] * g(2), right[i] * g(3));
            if bass {
                // Mid and side for now; the side's bass is taken out below.
                left[i] = 0.5 * (l + r);
                right[i] = 0.5 * (l - r) * g(1);
            } else {
                let (a, b) = width_frame(l, r, g(1));
                left[i] = a * g(0);
                right[i] = b * g(0);
            }
        }
        if bass {
            // Take the bass out of the side, then rebuild left and right.
            self.bass.process_mono(right);
            for i in 0..n {
                let t = (i + 1) as f32 / n as f32;
                let g = from[0] + (to[0] - from[0]) * t;
                let (m, s) = (left[i], right[i]);
                left[i] = (m + s) * g;
                right[i] = (m - s) * g;
            }
        }
        if self.s.dc {
            let pole = self.pole;
            for (ch, z) in [&mut *left, &mut *right]
                .into_iter()
                .zip(self.dc.iter_mut())
            {
                for v in ch.iter_mut() {
                    *v = dc_block_with(z, *v, pole);
                }
                for x in z.iter_mut() {
                    if !x.is_finite() || x.abs() < 1e-20 {
                        *x = 0.0;
                    }
                }
            }
        }
        self.current = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_dc_blocker_and_bass_mono_hold_in_hz_at_every_rate() {
        for fs in RATES {
            // The DC blocker's corner stays at 5 Hz: -3 dB there, flat at 100 Hz.
            let dc = [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
            let mut u = unit(CODE, fs, &dc);
            let c = ctx(fs);
            let x = sine_at(fs, 5.0, 0.25, 2.0);
            let (mut l, mut r) = (x.clone(), x.clone());
            blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
            let h = x.len() / 2;
            let peak = |v: &[f32]| v.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            let corner = db(peak(&l[h..]) / peak(&x[h..]));
            assert!((corner + 3.0).abs() < 0.5, "{fs}: {corner}");
            assert!(db(kind_gain(CODE, fs, &dc, 100.0)).abs() < 0.05, "{fs}");
            // Bass mono at 200 Hz: a side-only 50 Hz is gone, a side-only 2 kHz kept.
            let bass = [1.0, 0.0, 1.0, 200.0, 0.0, 1.0, 0.0, 0.0];
            let side = |f: f32| {
                let mut u = unit(CODE, fs, &bass);
                // Left inverted: what goes in as mono comes out of the matrix as side.
                let x = sine_at(fs, f, 0.25, 0.5);
                let (mut l, mut r) = (x.clone(), x.clone());
                blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
                peak(&r[x.len() / 2..]) / 0.25
            };
            assert!(side(50.0) < 0.1, "{fs}");
            assert!(side(2000.0) > 0.9, "{fs}");
        }
    }
}
