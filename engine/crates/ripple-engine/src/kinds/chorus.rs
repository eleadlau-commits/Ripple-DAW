//! Chorus (code 9, a round-one device): one or three modulated delay voices a channel (a chorus,
//! a string-ensemble thickening, or Live 12's vibrato), the delays swung by a sine LFO run as a
//! turning pointer. Its delays and rate are worked out at the device's sample rate and its lines
//! sized for it. The track's built-in chain runs the same [`Chorus`]
//! (`crate::effects::Chorus`).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::devices::Device;
use crate::effects::{effect_of, flush, glide, read_frac, short_tail, Effect};
use crate::instrument::InstrumentInfo;
use ripple_dsp::interp::ring_for;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 9;
/// How many numbers its settings take.
pub const FLOATS: usize = 7;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/chorus.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 9,
    key: "chorus",
    name: "Chorus",
    role: Role::Audio,
    about: "Thickens the sound with short, moving delays. Rate and Depth set the movement, Feedback adds a metallic edge, and Ensemble gives a richer three-voice chorus. Vibrato plays only the moving copy.",
    fields: &[
        Field::flag("on", "On", false),
        Field::flag("ensemble", "Ensemble", false),
        Field::log("rate", "Rate", 0.01, 20.0, 0.8, "Hz")
            .param("Chorus rate"),
        Field::linear("depth", "Depth", 0.0, 1.0, 0.5, "")
            .param("Chorus depth"),
        Field::linear("feedback", "Feedback", -0.9, 0.9, 0.0, "")
            .param("Chorus feedback"),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "")
            .param("Chorus dry/wet"),
        Field::flag("vibrato", "Vibrato", false),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "chorus", FLOATS, Role::Audio, |m| {
    Box::new(ChorusUnit {
        dev: Chorus::at_rate(m.sample_rate),
        on: false,
    })
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Chorus: on, ensemble, rate, depth, feedback, mix, vibrato.
pub struct ChorusUnit {
    dev: Chorus,
    on: bool,
}

impl Unit for ChorusUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Chorus(s)) = effect_of(Device::Chorus, v) {
            self.on = s.on;
            self.dev.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        if self.on {
            self.dev.process(l, r);
        }
    }
    fn tail(&self, _beat: f64) -> u64 {
        if self.on {
            short_tail(self.dev.fs)
        } else {
            0
        }
    }
}

// ---- The DSP ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChorusSettings {
    pub on: bool,
    /// Three voices a channel (120° apart) in place of one: thicker, like a string ensemble.
    pub ensemble: bool,
    /// Hz.
    pub rate: f32,
    /// How far the delays swing, 0..1 (±6 ms).
    pub depth: f32,
    /// -0.9..0.9.
    pub feedback: f32,
    pub mix: f32,
    /// Vibrato (Live 12's Chorus-Ensemble mode): one voice a side, both in step, no feedback;
    /// the pitch wavers rather than thickening (all wet sounds as a pure vibrato).
    pub vibrato: bool,
}

impl Default for ChorusSettings {
    fn default() -> Self {
        Self {
            on: false,
            ensemble: false,
            rate: 0.8,
            depth: 0.5,
            feedback: 0.0,
            mix: 0.5,
            vibrato: false,
        }
    }
}

/// The chorus's delay line per channel at the standard rate, frames: a power of two longer than
/// the longest delay ([`ring_for`] it at another rate).
pub const CHORUS_LEN: usize = 2048;
/// The voices' centre delay and widest swing, ms.
const CHORUS_CENTRE_MS: f32 = 10.0;
const CHORUS_SWING_MS: f32 = 6.0;

/// A chorus voice's delay in frames, for the LFO at `lfo` (-1..1), at the standard rate.
pub fn chorus_delay(depth: f32, lfo: f32) -> f32 {
    chorus_delay_at(depth, lfo, crate::SAMPLE_RATE as f32)
}

/// [`chorus_delay`] at sample rate `fs`.
pub fn chorus_delay_at(depth: f32, lfo: f32, fs: f32) -> f32 {
    (CHORUS_CENTRE_MS + CHORUS_SWING_MS * depth.clamp(0.0, 1.0) * lfo) * 0.001 * fs
}

#[derive(Debug, Clone)]
pub struct Chorus {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    pub(crate) s: ChorusSettings,
    buf: [Box<[f32]>; 2],
    write: usize,
    /// The LFO as a turning pointer (cos, sin): no sine per frame.
    rot: (f32, f32),
    /// The last wet output per channel, fed back.
    pub(crate) last: [f32; 2],
    mix: f32,
}

impl Default for Chorus {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Chorus {
    /// One running at sample rate `fs`, its lines sized for it (made here: control side).
    pub fn at_rate(fs: f32) -> Self {
        let len = ring_for(CHORUS_LEN, fs);
        Self {
            fs,
            s: ChorusSettings::default(),
            buf: [
                vec![0.0; len].into_boxed_slice(),
                vec![0.0; len].into_boxed_slice(),
            ],
            write: 0,
            rot: (1.0, 0.0),
            last: [0.0; 2],
            mix: 0.0,
        }
    }

    pub fn set(&mut self, s: &ChorusSettings) {
        if s.on && !self.s.on {
            for b in &mut self.buf {
                b.fill(0.0);
            }
            self.last = [0.0; 2];
            self.mix = s.mix.clamp(0.0, 1.0);
        }
        self.s = *s;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let fs = self.fs;
        let n = left.len();
        let w = std::f32::consts::TAU * s.rate.clamp(0.01, 20.0) / self.fs;
        let (cw, sw) = (w.cos(), w.sin());
        let fb = if s.vibrato {
            0.0
        } else {
            s.feedback.clamp(-0.9, 0.9)
        };
        let depth = s.depth.clamp(0.0, 1.0);
        // Each voice's phase (as cos, sin of its offset): one a channel, the right 90° on; or
        // three a channel 120° apart, the right 60° on.
        let deg = |d: f32| (d.to_radians().cos(), d.to_radians().sin());
        let (voices, phases): (usize, [[(f32, f32); 3]; 2]) = if s.vibrato {
            // Both sides in step: the pitch moves, the image stays put.
            (1, [[deg(0.0); 3]; 2])
        } else if s.ensemble {
            (
                3,
                [
                    [deg(0.0), deg(120.0), deg(240.0)],
                    [deg(60.0), deg(180.0), deg(300.0)],
                ],
            )
        } else {
            (1, [[deg(0.0); 3], [deg(90.0); 3]])
        };
        let norm = 1.0 / voices as f32;
        let (mix_from, mix_to) = (self.mix, s.mix.clamp(0.0, 1.0));
        let (mut c, mut sn) = self.rot;
        let mask = self.buf[0].len() - 1;
        for i in 0..n {
            let m = glide(mix_from, mix_to, i, n);
            for (ch, x) in [&mut left[i], &mut right[i]].into_iter().enumerate() {
                let buf = &mut self.buf[ch];
                // Fed back, a line would otherwise decay into denormals.
                let v = *x + fb * self.last[ch];
                buf[self.write] = if v.abs() < 1e-20 { 0.0 } else { v };
                let mut wet = 0.0;
                for &(pc, ps) in &phases[ch][..voices] {
                    let lfo = sn * pc + c * ps; // sin(θ + φ)
                    wet += read_frac(buf, self.write, chorus_delay_at(depth, lfo, fs));
                }
                wet *= norm;
                self.last[ch] = wet;
                *x += (wet - *x) * m;
            }
            self.write = (self.write + 1) & mask;
            (c, sn) = (c * cw - sn * sw, sn * cw + c * sw);
        }
        // Keep the pointer on the unit circle.
        let r = (c * c + sn * sn).sqrt();
        self.rot = if r.is_finite() && r > 0.5 {
            (c / r, sn / r)
        } else {
            (1.0, 0.0)
        };
        self.mix = mix_to;
        for l in &mut self.last {
            flush(l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_delays_hold_in_ms_at_every_rate() {
        for fs in RATES {
            // The centre delay is 10 ms, the widest 16 ms, and the line holds it.
            assert!((chorus_delay_at(0.0, 0.0, fs) - 0.01 * fs).abs() < 1e-3);
            let c = Chorus::at_rate(fs);
            assert!(chorus_delay_at(1.0, 1.0, fs) < c.buf[0].len() as f32 - 4.0);
            // All wet, no depth: the sound comes 10 ms late.
            let v = [1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0];
            let out = kind_impulse(CODE, fs, &v, 0.05);
            let at = first_above(&out, 0.1).unwrap() as f32 * 1000.0 / fs;
            assert!((at - 10.0).abs() < 0.1, "{fs}: {at} ms");
        }
    }
}
