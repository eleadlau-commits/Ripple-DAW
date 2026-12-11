//! The bow: how rosin grips the string. Pure arithmetic, no state but the rosin's heat.
//!
//! The friction law is the hyperbolic one from the bowed-string literature (McIntyre, Schumacher
//! and Woodhouse; Smith, *Physical Audio Signal Processing*): the friction coefficient falls from
//! its sticking value `mu_s` towards its sliding value `mu_d` as the string slips faster.
//! The bow meets the string at one point of a waveguide, so at each sample the string's velocity
//! there is the incoming waves' sum plus `f / 2Z` (the force spread both ways along the string).
//! [`junction`] finds the one velocity where that line meets the friction curve.
//!
//! Where both sticking and slipping would fit, the string sticks. That choice is what gives the
//! clean Helmholtz motion at a normal bow force and the grinding "raucous" motion above it.

/// The rosin's friction curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rosin {
    /// Friction coefficient while sticking (the most the bow can pull).
    pub mu_s: f32,
    /// Friction coefficient at very fast slipping.
    pub mu_d: f32,
    /// Slip speed, m/s, at which friction is halfway from `mu_s` to `mu_d`.
    pub v0: f32,
}

impl Default for Rosin {
    /// Values in the range the literature gives for rosin on gut or steel.
    fn default() -> Self {
        Self {
            mu_s: 0.8,
            mu_d: 0.3,
            v0: 0.1,
        }
    }
}

impl Rosin {
    /// The friction coefficient at slip speed `u` (m/s, 0 or above).
    pub fn mu(&self, u: f32) -> f32 {
        self.mu_d + (self.mu_s - self.mu_d) * self.v0 / (self.v0 + u)
    }

    /// The same rosin softened by heat: `soft` is 0 cold, towards 1 as it melts, and takes away
    /// that share of the grip above sliding friction.
    pub fn softened(&self, soft: f32) -> Rosin {
        let keep = 1.0 - soft.clamp(0.0, 0.9);
        Rosin {
            mu_s: self.mu_d + (self.mu_s - self.mu_d) * keep,
            ..*self
        }
    }
}

/// What the bow does to the string at one sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    /// Change in the string's velocity at the bow, m/s: `f / 2Z`, sent both ways down the string.
    pub delta: f32,
    /// How fast the string slips under the bow, m/s (0 while sticking).
    pub slip: f32,
    /// Friction force, N.
    pub force: f32,
}

/// The bow-string junction: bow speed `v_bow`, the incoming waves' velocity sum `v_h` at the bow
/// (both m/s), bow force `force` (N, 0 or above) and the string's wave impedance `z` (kg/s).
pub fn junction(v_bow: f32, v_h: f32, force: f32, z: f32, rosin: &Rosin) -> Contact {
    let stick = v_bow - v_h;
    let f_stick = 2.0 * z * stick;
    if f_stick.abs() <= rosin.mu_s * force {
        return Contact {
            delta: stick,
            slip: 0.0,
            force: f_stick,
        };
    }
    let s = stick.signum();
    let u = slip_speed(stick.abs(), force, z, rosin);
    let delta = stick - s * u;
    Contact {
        delta,
        slip: u,
        force: 2.0 * z * delta,
    }
}

/// The slip speed `u` where the string's line meets the friction curve, given `d = |v_bow - v_h|`
/// and that sticking can't hold. It is the positive root of
/// `2Z u² + (2Z v0 + F mu_d − 2Z d) u + v0 (F mu_s − 2Z d) = 0`.
pub fn slip_speed(d: f32, force: f32, z: f32, rosin: &Rosin) -> f32 {
    let a = 2.0 * z;
    let b = 2.0 * z * rosin.v0 + force * rosin.mu_d - 2.0 * z * d;
    let c = rosin.v0 * (force * rosin.mu_s - 2.0 * z * d);
    let root = (b * b - 4.0 * a * c).max(0.0).sqrt();
    // The form that avoids cancelling two near-equal numbers.
    let u = if b > 0.0 {
        -2.0 * c / (b + root)
    } else {
        (-b + root) / (2.0 * a)
    };
    u.clamp(0.0, d)
}

/// Heat in the rosin under the bow: rises with the power friction turns to heat, and cools.
/// Woodhouse's thermal model in its simplest form: one temperature for the contact.
#[derive(Debug, Clone, Copy, Default)]
pub struct Heat {
    /// How soft the rosin is now, 0 (cold) to 0.9.
    pub soft: f32,
}

impl Heat {
    /// One sample: `power` is friction force × slip speed (W), `gain` how much a watt softens it
    /// per sample, `cool` the share lost per sample.
    pub fn step(&mut self, power: f32, gain: f32, cool: f32) -> f32 {
        self.soft = (self.soft * (1.0 - cool) + gain * power.abs()).clamp(0.0, 0.9);
        self.soft
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z: f32 = 0.2;

    #[test]
    fn sticks_when_the_bow_can_hold_the_string() {
        let r = Rosin::default();
        let c = junction(0.2, 0.15, 1.0, Z, &r);
        assert_eq!(c.slip, 0.0);
        assert!((c.delta - 0.05).abs() < 1e-6);
    }

    #[test]
    fn slip_meets_the_friction_curve() {
        let r = Rosin::default();
        for &(vb, vh, f) in &[(0.2, -0.5, 0.3), (-0.3, 0.4, 0.2), (0.1, 1.2, 0.05)] {
            let c = junction(vb, vh, f, Z, &r);
            assert!(c.slip > 0.0);
            // The string's force on the bow equals the friction at that slip speed.
            let friction = f * r.mu(c.slip);
            assert!(
                (c.force.abs() - friction).abs() < 1e-4,
                "{} vs {friction}",
                c.force
            );
            // And the slip is the difference between bow and string speed at the bow.
            let v = vh + c.delta;
            assert!(((vb - v).abs() - c.slip).abs() < 1e-5);
        }
    }

    #[test]
    fn no_force_leaves_the_string_alone() {
        let c = junction(0.2, -0.3, 0.0, Z, &Rosin::default());
        assert!(c.delta.abs() < 1e-6);
    }

    #[test]
    fn release_jumps_to_the_slipping_branch() {
        // The friction curve falls faster than the string's line, so when sticking gives way the
        // string jumps straight to a fast slip: the "release" of every Helmholtz period.
        let r = Rosin::default();
        let f = 0.5;
        let edge = r.mu_s * f / (2.0 * Z);
        let held = junction(edge - 1e-4, 0.0, f, Z, &r);
        let slips = junction(edge + 1e-4, 0.0, f, Z, &r);
        assert_eq!(held.slip, 0.0);
        assert!(slips.slip > 0.1, "{}", slips.slip);
        assert!((slips.force.abs() - f * r.mu(slips.slip)).abs() < 1e-4);
    }

    #[test]
    fn symmetric_in_direction() {
        let r = Rosin::default();
        let a = junction(0.2, -0.6, 0.4, Z, &r);
        let b = junction(-0.2, 0.6, 0.4, Z, &r);
        assert!((a.delta + b.delta).abs() < 1e-6);
        assert!((a.slip - b.slip).abs() < 1e-6);
    }

    #[test]
    fn heat_softens_and_cools() {
        let mut h = Heat::default();
        for _ in 0..1000 {
            h.step(0.5, 1e-3, 1e-3);
        }
        assert!(h.soft > 0.1);
        let hot = h.soft;
        for _ in 0..1000 {
            h.step(0.0, 1e-3, 1e-3);
        }
        assert!(h.soft < hot);
        let r = Rosin::default().softened(0.5);
        assert!(r.mu_s < Rosin::default().mu_s && r.mu_s > r.mu_d);
    }
}
