//! A reed instrument: a pressure-controlled reed valve at one end of a bore. First pass at the
//! oboe. The conical bore is approximated the way Cook and Scavone's saxophone model does it (the
//! Synthesis ToolKit, permissive licence; equations re-derived here, no code copied): one bore,
//! excited part-way along, which gives a cone's full harmonic series instead of a cylinder's odd
//! ones. A true conical-bore waveguide (with the cone-tip filter) is the next step.

use crate::waveguide::{Delay, Loss};
use crate::SAMPLE_RATE;

/// What the player does: pitch (the fingering), breath and vibrato.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Breath {
    pub pitch_hz: f32,
    /// Mouth pressure, 0 to 1. The note speaks from about 0.45 and chokes above about 0.8.
    pub pressure: f32,
    /// Breath vibrato: rate, Hz, and depth, a share of the pressure.
    pub vibrato_hz: f32,
    pub vibrato_depth: f32,
}

impl Default for Breath {
    fn default() -> Self {
        Self {
            pitch_hz: 440.0,
            pressure: 0.0,
            vibrato_hz: 5.0,
            vibrato_depth: 0.0,
        }
    }
}

/// The reed and bore: fixed for one instrument.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReedSpec {
    /// The reed's opening at rest (the table's offset) and how fast pressure closes it (slope):
    /// a stiffer, smaller double reed closes faster.
    pub rest: f32,
    pub stiffness: f32,
    /// Where along the bore the reed drives it (0 gives a cylinder, about 0.2 to 0.4 a cone).
    pub cone: f32,
    /// Bell reflection gain and brightness.
    pub loss: f32,
    pub bright: f32,
    /// Breath noise, a share of the pressure. Inside the loop, so the bore shapes it.
    pub noise: f32,
}

impl ReedSpec {
    pub fn oboe() -> Self {
        Self {
            rest: 0.7,
            stiffness: 0.42,
            cone: 0.3,
            loss: 0.95,
            bright: 0.6,
            noise: 0.06,
        }
    }
}

/// How much of the wave the reed passes back at pressure difference `dp` (mouth minus bore),
/// held to ±1 where the reed is shut or fully open. The sign convention is the Synthesis
/// ToolKit's saxophone: a positive slope. With it the oboe speaks from a mouth pressure of about
/// 0.45 and chokes above about 0.8, as a real reed does when bitten or overblown.
pub fn reed_reflection(dp: f32, rest: f32, stiffness: f32) -> f32 {
    (rest + stiffness * dp).clamp(-1.0, 1.0)
}

/// The bore runs this many times faster than the output, for fine tuning.
const OVERSAMPLE: usize = 2;
const RATE: f32 = SAMPLE_RATE * OVERSAMPLE as f32;
const SMOOTH: f32 = 0.01;

/// One reed voice. Made on the control side; [`Reed::process`] never allocates.
pub struct Reed {
    pub spec: ReedSpec,
    lower: Delay,
    upper: Delay,
    loss: Loss,
    now: Breath,
    phase: f32,
    noise: u32,
}

impl Reed {
    pub fn new(spec: ReedSpec, lowest_hz: f32) -> Self {
        let max = (RATE / lowest_hz.max(20.0)).ceil() as usize + 4;
        Self {
            spec,
            lower: Delay::new(max),
            upper: Delay::new(max),
            loss: Loss::default(),
            now: Breath::default(),
            phase: 0.0,
            noise: 0x9e37_79b9,
        }
    }

    /// Plays one block towards `target`, writing the bore's sound into `out`.
    pub fn process(&mut self, target: &Breath, out: &mut [f32]) {
        let k = 1.0 - (-1.0 / (SMOOTH * RATE)).exp();
        let spec = self.spec;
        let max = self.lower.max();
        for y in out.iter_mut() {
            let mut sum = 0.0;
            for _ in 0..OVERSAMPLE {
                let n = &mut self.now;
                n.pitch_hz += 4.0 * k * (target.pitch_hz - n.pitch_hz);
                n.pressure += k * (target.pressure - n.pressure);
                n.vibrato_depth += k * (target.vibrato_depth - n.vibrato_depth);
                n.vibrato_hz = target.vibrato_hz;
                self.phase += n.vibrato_hz / RATE;
                self.phase -= self.phase.floor();

                self.noise ^= self.noise << 13;
                self.noise ^= self.noise >> 17;
                self.noise ^= self.noise << 5;
                let white = (self.noise as f32 / u32::MAX as f32) * 2.0 - 1.0;
                let vib = 1.0 + n.vibrato_depth * (std::f32::consts::TAU * self.phase).sin();
                let breath = n.pressure * vib * (1.0 + spec.noise * white);

                let w = std::f32::consts::TAU * n.pitch_hz / RATE;
                // The round trip is one period; the bell filter's lag comes off it.
                let length = (RATE / n.pitch_hz - Loss::lag_at(spec.bright, w)).max(2.0);
                let upper_len = (spec.cone * length).clamp(1.0, max);
                let lower_len = ((1.0 - spec.cone) * length).clamp(1.0, max);

                let bell = -self
                    .loss
                    .step(self.lower.read(lower_len), spec.loss, spec.bright);
                let bore = bell - self.upper.read(upper_len);
                let dp = breath - bore;
                self.upper.write(bell);
                self.lower
                    .write(breath - dp * reed_reflection(dp, spec.rest, spec.stiffness) - bell);
                sum += bore;
            }
            *y = sum / OVERSAMPLE as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reed_saturates() {
        assert!(reed_reflection(0.0, 0.7, 0.4) < reed_reflection(0.5, 0.7, 0.4));
        assert_eq!(reed_reflection(10.0, 0.7, 0.4), 1.0);
        assert_eq!(reed_reflection(-10.0, 0.7, 0.4), -1.0);
    }
}
