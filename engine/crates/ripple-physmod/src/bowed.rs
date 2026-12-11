//! A bowed string: two waveguide segments (bow to nut, bow to bridge) joined at the bow by the
//! friction law. Clean tone, crunch at too much force and whistle at too little all come from
//! [`crate::friction::junction`]; nothing here fakes them.

use crate::friction::{junction, Heat, Rosin};
use crate::waveguide::{Delay, Loss};
use crate::SAMPLE_RATE;

/// What the player does, held for a block and smoothed inside. These few curves are the whole
/// performance; everything else is the instrument.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gesture {
    /// The stopped string's pitch, Hz (the finger's place).
    pub pitch_hz: f32,
    /// Bow speed, m/s. Its sign is the bow's direction: a bow change passes through 0.
    pub bow_speed: f32,
    /// Bow force on the string, N.
    pub bow_force: f32,
    /// Where the bow touches, as a share of the string from the bridge: about 0.04 (sul
    /// ponticello) to 0.2 (sul tasto).
    pub bow_position: f32,
    /// Vibrato rate, Hz, and depth, cents either side.
    pub vibrato_hz: f32,
    pub vibrato_cents: f32,
}

impl Default for Gesture {
    fn default() -> Self {
        Self {
            pitch_hz: 440.0,
            bow_speed: 0.0,
            bow_force: 0.0,
            bow_position: 0.12,
            vibrato_hz: 5.5,
            vibrato_cents: 0.0,
        }
    }
}

/// The string and its playing feel: what stays fixed for one instrument.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StringSpec {
    /// Wave impedance, kg/s: heavier strings resist the bow more.
    pub z: f32,
    /// Gain per reflection at the bridge (the string's losses, lumped).
    pub loss: f32,
    /// How bright the bridge reflection is, 0 to 1.
    pub bright: f32,
    pub rosin: Rosin,
    /// How fast friction heat softens the rosin (0 turns heat off), and how fast it cools.
    pub heat_gain: f32,
    pub heat_cool: f32,
    /// Bow-hair noise, heard while the string slips (after the loop: it doesn't drive it).
    pub hair_noise: f32,
}

impl StringSpec {
    /// A violin's A string, roughly: 50 N tension on 0.6 g/m gives about 0.17 kg/s.
    pub fn violin() -> Self {
        Self {
            z: 0.17,
            loss: 0.97,
            bright: 0.75,
            rosin: Rosin::default(),
            heat_gain: 2e-4,
            heat_cool: 2e-3,
            hair_noise: 0.02,
        }
    }
}

/// The string runs this many times faster than the output. Below about 4 the bow can only let
/// go on a sample, and high notes (a few samples from bow to bridge) pull out of tune.
pub const OVERSAMPLE: usize = 4;

/// The string's own sample rate.
const RATE: f32 = SAMPLE_RATE * OVERSAMPLE as f32;

/// Time for the gesture's smoothing, s.
const SMOOTH: f32 = 0.004;

/// One bowed string. Made on the control side; [`Bowed::process`] never allocates.
pub struct Bowed {
    pub spec: StringSpec,
    nut: Delay,
    bridge: Delay,
    loss: Loss,
    heat: Heat,
    now: Gesture,
    phase: f32,
    noise: u32,
    hp: f32,
    /// The last block's mean slip speed (m/s) and how much of it the bow stuck, for meters/tests.
    pub slip: f32,
    pub stuck: f32,
}

impl Bowed {
    /// A string that can play down to `lowest_hz`.
    pub fn new(spec: StringSpec, lowest_hz: f32) -> Self {
        let max = (RATE / lowest_hz.max(20.0)).ceil() as usize + 4;
        Self {
            spec,
            nut: Delay::new(max),
            bridge: Delay::new(max),
            loss: Loss::default(),
            heat: Heat::default(),
            now: Gesture::default(),
            phase: 0.0,
            noise: 0x1234_5678,
            hp: 0.0,
            slip: 0.0,
            stuck: 0.0,
        }
    }

    /// Starts the next note from this gesture, with no glide from the last.
    pub fn jump(&mut self, g: &Gesture) {
        self.now = *g;
    }

    pub fn clear(&mut self) {
        self.nut.clear();
        self.bridge.clear();
        self.loss.clear();
        self.heat = Heat::default();
        self.hp = 0.0;
    }

    /// Plays one block towards `target`, writing the bridge's signal (m/s) into `out`.
    pub fn process(&mut self, target: &Gesture, out: &mut [f32]) {
        let k = 1.0 - (-1.0 / (SMOOTH * RATE)).exp();
        let spec = self.spec;
        let max = self.nut.max();
        let (mut slip_sum, mut stuck) = (0.0, 0usize);
        for y in out.iter_mut() {
            let mut sum = 0.0;
            for _ in 0..OVERSAMPLE {
                let n = &mut self.now;
                n.pitch_hz += k * (target.pitch_hz - n.pitch_hz);
                n.bow_speed += k * (target.bow_speed - n.bow_speed);
                n.bow_force += k * (target.bow_force - n.bow_force);
                n.bow_position += k * (target.bow_position - n.bow_position);
                n.vibrato_cents += k * (target.vibrato_cents - n.vibrato_cents);
                n.vibrato_hz = target.vibrato_hz;

                self.phase += n.vibrato_hz / RATE;
                self.phase -= self.phase.floor();
                let cents = n.vibrato_cents * (std::f32::consts::TAU * self.phase).sin();
                let hz = n.pitch_hz * (cents / 1200.0).exp2();
                let period = RATE / hz;
                let lag = Loss::lag_at(spec.bright, std::f32::consts::TAU * hz / RATE);
                let beta = n.bow_position.clamp(0.02, 0.5);
                let to_bridge = (beta * period - lag).clamp(1.0, max);
                let to_nut = ((1.0 - beta) * period).clamp(1.0, max);

                let from_nut = -0.999 * self.nut.read(to_nut);
                let from_bridge =
                    -self
                        .loss
                        .step(self.bridge.read(to_bridge), spec.loss, spec.bright);

                let rosin = spec.rosin.softened(self.heat.soft);
                let force = n.bow_force.max(0.0);
                let c = junction(n.bow_speed, from_nut + from_bridge, force, spec.z, &rosin);
                if spec.heat_gain > 0.0 {
                    self.heat
                        .step(c.force * c.slip, spec.heat_gain, spec.heat_cool);
                }
                self.nut.write(from_bridge + c.delta);
                self.bridge.write(from_nut + c.delta);

                // Hair noise: white noise, high-passed, as loud as the slipping.
                self.noise ^= self.noise << 13;
                self.noise ^= self.noise >> 17;
                self.noise ^= self.noise << 5;
                let white = (self.noise as f32 / u32::MAX as f32) * 2.0 - 1.0;
                let hiss = white - self.hp;
                self.hp += 0.1 * hiss;
                sum += from_bridge + spec.hair_noise * hiss * c.slip * force.sqrt();

                slip_sum += c.slip;
                stuck += (c.slip == 0.0) as usize;
            }
            *y = sum / OVERSAMPLE as f32;
        }
        let len = (out.len() * OVERSAMPLE).max(1) as f32;
        self.slip = slip_sum / len;
        self.stuck = stuck as f32 / len;
    }
}

/// The Schelleng limits for bow force (N): above `max` the string can't release cleanly
/// (raucous crunch); below `min` it slips more than once a period (whistly surface sound).
/// `r` is the bridge's resistance (kg/s), larger for a stiffer bridge. From Schelleng (1973).
pub fn schelleng(z: f32, rosin: &Rosin, bow_speed: f32, beta: f32, r: f32) -> (f32, f32) {
    let dm = (rosin.mu_s - rosin.mu_d).max(1e-3);
    let v = bow_speed.abs();
    let max = 2.0 * z * v / (beta * dm);
    let min = z * z * v / (2.0 * r * beta * beta * dm);
    (min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn force_window_narrows_near_the_bridge() {
        let r = Rosin::default();
        let (lo_far, hi_far) = schelleng(0.17, &r, 0.2, 0.15, 10.0);
        let (lo_near, hi_near) = schelleng(0.17, &r, 0.2, 0.05, 10.0);
        assert!(lo_far < hi_far);
        assert!(hi_near / lo_near < hi_far / lo_far);
    }
}
