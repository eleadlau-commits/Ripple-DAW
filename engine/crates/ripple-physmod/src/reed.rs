//! A reed instrument: a reed valve on a conical bore, shared by the oboe and the saxophone.
//!
//! The reed is a pressure-controlled valve with the quasi-static flow law of Fletcher, Hirschberg
//! and Kergomard: the flow through the slit is its opening times the square root of the pressure
//! across it, and the pressure pushes the reed shut. In the dimensionless form of Kergomard and
//! Guillemain ("Real-time synthesis of clarinet-like instruments using digital impedance models",
//! JASA 2005) the mouth pressure `γ` is a share of the pressure that closes the reed, and
//! `ζ` sets how much the reed lets through: the note speaks from `γ` ≈ 1/3, the reed starts to
//! beat shut at about 1/2 (where the tone turns bright), and chokes towards 1. Because the
//! oscillation grows from nothing at the threshold, breath maps to a real dynamic range, not the
//! on/off of a clipped reflection table. The reed has a little mass: its opening follows the
//! pressure through a damped two-pole resonance, and the flow is solved exactly each sample from
//! the opening it had (Guillemain's explicit scheme, re-derived in [`reed_flow`]).
//!
//! The bore is a truncated cone. Its input admittance is that of an open cylinder as long as the
//! cone in parallel with a short open cylinder as long as the missing tip (Benade's "cylindrical
//! saxophone"; Dalmont and Kergomard), so the reed drives the junction of two open tubes whose
//! lengths add up to half the period. That gives a cone's whole harmonic series and its square
//! pressure pulse whose width is the tip's share of the length.
//!
//! Dynamics come from the embouchure as much as the breath: to play softly a player pinches the
//! reed nearly shut, which lowers the pressure that closes it, so the whole sound scales with the
//! reed's opening while the breath, as a share of that pressure, carries the tone from round to
//! buzzing (see [`ReedSpec::open_lo`]).

use crate::breath::{Mouth, Noise, Tongue};
use crate::waveguide::{Delay, Loss};
use crate::SAMPLE_RATE;

/// What the player does: pitch (the fingering), breath, vibrato and growl.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Breath {
    pub pitch_hz: f32,
    /// Breath, 0 to 1: the note speaks pianissimo from about 0.05, about 20 dB below its
    /// fortissimo at 1, brightening as it grows.
    pub pressure: f32,
    /// Breath vibrato: rate, Hz, and depth, a share of the pressure.
    pub vibrato_hz: f32,
    pub vibrato_depth: f32,
    /// Growl: the player hums into the horn, which beats the breath at the hum's pitch (about 30
    /// to 80 Hz) and roughens it. `growl` is its depth, 0 (none) to 1.
    pub growl_hz: f32,
    pub growl: f32,
}

impl Default for Breath {
    fn default() -> Self {
        Self {
            pitch_hz: 440.0,
            pressure: 0.0,
            vibrato_hz: 5.0,
            vibrato_depth: 0.0,
            growl_hz: 50.0,
            growl: 0.0,
        }
    }
}

/// The reed and bore: fixed for one instrument.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReedSpec {
    /// Mouth pressure (`γ`, a share of the reed's closing pressure) at `pressure` 0 and 1.
    pub gamma_lo: f32,
    pub gamma_hi: f32,
    /// The embouchure: the reed's opening at `pressure` 0, a share of its opening at 1. Players
    /// pinch the reed nearly shut to play softly and let it open to play loud. The closing
    /// pressure is the reed's stiffness times its opening, so the whole sound scales with the
    /// opening, and `ζ` (how much the reed lets through) with its square root: soft is also dark.
    pub open_lo: f32,
    /// `ζ` with the reed fully open.
    pub zeta: f32,
    /// The reed's own resonance, Hz, and its damping (share of critical) at `pressure` 0 and 1.
    /// More damping at soft breath is the lower lip muting the reed: the saxophone's subtone.
    pub reed_hz: f32,
    pub damping_lo: f32,
    pub damping_hi: f32,
    /// The cone's missing tip as a share of the whole length (the reed and staple or the
    /// mouthpiece stand in for it). The pressure pulse at the reed is this share of the period
    /// wide, so it shapes the spectrum. On a real instrument the tip is a fixed length and its
    /// share grows up the range; held fixed here because shares below about 0.2 let the bore's
    /// second resonance win and the low notes jump the octave.
    pub tip: f32,
    /// Bell reflection gain and brightness (as [`Loss::step`]); a wider bell is duller.
    pub loss: f32,
    pub bright: f32,
    /// The length the reed adds to the bore, in samples at twice the output rate: `lag` plus
    /// `lag_zeta · ζ`, rising as `(1 − (f / reed_hz)²)^−lag_rise`. See [`reed_lag`].
    pub lag: f32,
    pub lag_zeta: f32,
    pub lag_rise: f32,
    /// Air heard around the reed at soft breath (subtone's breathiness), a share of the sound.
    pub air: f32,
    /// Breath noise, a share of the mouth pressure. Inside the loop, so the bore shapes it.
    pub noise: f32,
    /// Turbulence of the flow through the reed's slit, a share of the flow, into the bore. It
    /// is what is heard before the reed locks into its oscillation and after it stops.
    pub turbulence: f32,
    /// The puff of the tongue's release, a share of the mouth pressure, into the bore.
    pub puff: f32,
    /// Wall losses on the low notes while a note finds its register: the bell's reflection held
    /// under a lowpass at `wall` times the note's frequency (0 for none), a multiple that grows
    /// as the square of the pitch above `wall_hz` so it fades out up the range. See [`bell`].
    pub wall: f32,
    pub wall_hz: f32,
}

impl ReedSpec {
    /// The oboe: a small, stiff double reed on a narrow cone; bright and nasal.
    pub fn oboe() -> Self {
        Self {
            gamma_lo: 0.40,
            gamma_hi: 0.54,
            open_lo: 0.08,
            zeta: 0.4,
            reed_hz: 4500.0,
            damping_lo: 0.35,
            damping_hi: 0.25,
            tip: 0.3,
            loss: 0.96,
            bright: 0.25,
            lag: 0.59,
            lag_zeta: 2.33,
            lag_rise: 0.5,
            air: 0.0,
            noise: 0.025,
            turbulence: 0.08,
            puff: 0.5,
            wall: 4.0,
            wall_hz: 400.0,
        }
    }

    /// The alto saxophone: a single reed on a wide cone; warmer, louder, a darker bell.
    pub fn saxophone() -> Self {
        Self {
            gamma_lo: 0.40,
            gamma_hi: 0.56,
            open_lo: 0.08,
            zeta: 0.5,
            reed_hz: 2600.0,
            damping_lo: 0.55,
            damping_hi: 0.25,
            tip: 0.3,
            loss: 0.97,
            bright: 0.17,
            lag: 1.77,
            lag_zeta: 1.81,
            lag_rise: 2.75,
            air: 0.05,
            noise: 0.04,
            turbulence: 0.1,
            puff: 0.6,
            wall: 4.0,
            wall_hz: 300.0,
        }
    }
}

/// The reed's flow and the bore's pressure at the reed, both as shares of the closing pressure.
/// `gamma` is the mouth pressure, `incoming` the sum of the waves arriving at the reed, `open`
/// the reed's opening times `ζ` (0 when shut). Solves `u = open · sign(Δ) · √|Δ|` with
/// `Δ = gamma − (incoming + u)` exactly: with `x = √|Δ|` it is the quadratic `x² + open·x = |v|`.
pub fn reed_flow(gamma: f32, incoming: f32, open: f32) -> (f32, f32) {
    let v = gamma - incoming;
    let a = open.max(0.0);
    let x = 0.5 * ((a * a + 4.0 * v.abs()).sqrt() - a);
    let u = (a * x).copysign(v);
    (u, incoming + u)
}

/// Two-pole coefficients `(a1, a2, b)` for a resonance at `hz` with damping `q` (share of
/// critical) at `rate`, scaled to pass steady input at gain 1 (the reed's static stiffness).
pub fn reed_coefs(hz: f32, q: f32, rate: f32) -> (f32, f32, f32) {
    let w = std::f32::consts::TAU * hz / rate;
    let r = (-q * w).exp();
    let a1 = 2.0 * r * (w * (1.0 - q * q).max(0.0).sqrt()).cos();
    let a2 = -r * r;
    (a1, a2, 1.0 - a1 - a2)
}

/// Where `pressure` (0 to 1) falls between `lo` and `hi`.
fn between(lo: f32, hi: f32, pressure: f32) -> f32 {
    lo + (hi - lo) * pressure
}

/// The bore runs this many times faster than the output, for fine tuning and a well-sampled
/// reed resonance.
const OVERSAMPLE: usize = 2;
const RATE: f32 = SAMPLE_RATE * OVERSAMPLE as f32;
const SMOOTH: f32 = 0.01;
/// Output samples between working out the bore's lengths again.
const RETUNE: usize = 8;
/// How much louder the slit's turbulence is in the air just after the tongue's release (or a
/// slur's fingering), as a multiple.
const ONSET_AIR: f32 = 10.0;
/// How far the mouth pressure sags just after the tongue's release, a share.
const SAG: f32 = 0.3;
/// A pitch change bigger than this (a share, about 30 cents) under a running breath is a slur:
/// the fingers moved.
const SLUR: f32 = 0.0175;
/// A note starts when the pressure at the reed swings by less than this share of the mouth
/// pressure (silence) or the tongue is on the reed. The wall losses ([`bell`]) are in for
/// `WALL_HOLD` s from then, fade out over `WALL_FADE` s, and come back over `WALL_RISE` s.
const QUIET: f32 = 0.01;
const WALL_HOLD: f32 = 0.2;
const WALL_FADE: f32 = 0.1;
const WALL_RISE: f32 = 0.01;
/// Gain per reflection at the tip's open end (its losses, lumped).
const TIP_LOSS: f32 = 0.985;
/// Brightness of the tip's reflection (as [`Loss::step`]).
const TIP_BRIGHT: f32 = 0.6;

/// One reed voice. Made on the control side; [`Reed::process`] never allocates.
pub struct Reed {
    pub spec: ReedSpec,
    /// Round trips to the bell and to the cone's tip.
    bore: Delay,
    tip: Delay,
    /// The bell's reflection into the bore: a one-pole lowpass state (see [`bell`]); and the
    /// bell's own reflection, without the wall losses, from which what it radiates is found.
    bell: f32,
    radiate: Loss,
    /// How much of the wall losses is in (see [`bell`]), and the pressure's mean and swing at
    /// the reed (the oscillation's size).
    wall_mix: f32,
    /// How long since the note started (out of silence or off the tongue), s.
    since_start: f32,
    mean: f32,
    swing: f32,
    tip_loss: Loss,
    /// The reed's closing (a share of its opening) for the last two samples, and the pressure
    /// across it last sample.
    y1: f32,
    y2: f32,
    last_dp: f32,
    now: Breath,
    phase: f32,
    growl_phase: f32,
    noise: Noise,
    air_lp: f32,
    /// The slit's turbulence, lowpassed a little.
    hiss: f32,
    tongue: Tongue,
    /// Output DC blocker.
    dc_x: f32,
    dc_y: f32,
}

impl Reed {
    pub fn new(spec: ReedSpec, lowest_hz: f32) -> Self {
        let max = (RATE / lowest_hz.max(20.0)).ceil() as usize + 4;
        Self {
            spec,
            bore: Delay::new(max),
            tip: Delay::new(max),
            bell: 0.0,
            radiate: Loss::default(),
            wall_mix: 1.0,
            since_start: 0.0,
            mean: 0.0,
            swing: 0.0,
            tip_loss: Loss::default(),
            y1: 0.0,
            y2: 0.0,
            last_dp: 0.0,
            now: Breath::default(),
            phase: 0.0,
            growl_phase: 0.0,
            noise: Noise::new(0x9e37_79b9),
            air_lp: 0.0,
            hiss: 0.0,
            // Off the reed: [`Reed::process`] never tongues.
            tongue: Tongue::off(),
            dc_x: 0.0,
            dc_y: 0.0,
        }
    }

    /// Starts the next note at this breath's pitch, with no glide from the last.
    pub fn jump(&mut self, b: &Breath) {
        self.now.pitch_hz = b.pitch_hz;
    }

    /// The round trips `(bore, tip)` in samples at the bore's rate for `hz`: together one period
    /// less the bell filter's lag and the reed's (its compliance adds a little length).
    fn lengths(&self, hz: f32, zeta: f32) -> (f32, f32) {
        let s = &self.spec;
        let w = std::f32::consts::TAU * hz / RATE;
        let period = RATE / hz - reed_lag(s, hz, zeta);
        let share = s.tip;
        // Each branch's filter lag comes off its own length, so the two stay in step.
        let tip = (share * period - Loss::lag_at(TIP_BRIGHT, w)).max(1.0);
        let lag = one_pole_lag(bell(s, hz, self.wall_mix).1, w);
        let bore = ((1.0 - share) * period - lag).max(2.0);
        (bore, tip)
    }

    /// Plays one block towards `target` with the tongue off, writing the radiated sound into
    /// `out`.
    pub fn process(&mut self, target: &Breath, out: &mut [f32]) {
        self.play(target, &Mouth::default(), out);
    }

    /// Plays one block towards `target`, the tongue as `mouth` has it (its inhale is the
    /// instrument's to add), writing the radiated sound into `out`. With the tongue on the reed
    /// the reed is held shut while the breath builds behind it; when it comes off, the
    /// pressure rushes through the opening slit (the attack's puff and air go into the bore
    /// with it) and the oscillation grows out of that.
    pub fn play(&mut self, target: &Breath, mouth: &Mouth, out: &mut [f32]) {
        let k = 1.0 - (-1.0 / (SMOOTH * RATE)).exp();
        let spec = self.spec;
        self.tongue.prepare(mouth.hardness, RATE);
        // The fingers moving under a running breath: a slur's transition.
        let moved = (target.pitch_hz / self.now.pitch_hz.max(1.0)).ln().abs() > SLUR;
        if moved && self.now.pressure > 0.05 && self.tongue.pos < 0.5 {
            self.tongue.finger(0.5);
        }
        // Per block: the reed's resonance at this breath (damping moves with it).
        let p = target.pressure.clamp(0.0, 1.0);
        let (a1, a2, b) = reed_coefs(
            spec.reed_hz,
            between(spec.damping_lo, spec.damping_hi, p),
            RATE,
        );
        let (mut bore_len, mut tip_len) = (0.0, 0.0);
        let (mut bell_gain, mut bell_bright) = (spec.loss, spec.bright);
        // The wall losses act while a note is finding its register (that is when they choose
        // it) and fade once it has: from each start out of silence or off the tongue.
        let gamma_now = between(
            spec.gamma_lo,
            spec.gamma_hi,
            self.now.pressure.clamp(0.0, 1.0),
        );
        let block = out.len() as f32 / SAMPLE_RATE;
        let quiet = self.swing < QUIET * gamma_now || self.now.pressure < 0.02;
        self.since_start = if quiet || self.tongue.pos > 0.5 {
            0.0
        } else {
            self.since_start + block
        };
        let (goal, fade) = if self.since_start > WALL_HOLD {
            (0.0, WALL_FADE)
        } else {
            (1.0, WALL_RISE)
        };
        self.wall_mix += (1.0 - (-block / fade).exp()) * (goal - self.wall_mix);
        let mix = self.wall_mix;
        for (i, y) in out.iter_mut().enumerate() {
            let mut sum = 0.0;
            for _ in 0..OVERSAMPLE {
                let n = &mut self.now;
                n.pitch_hz += 4.0 * k * (target.pitch_hz - n.pitch_hz);
                n.pressure += k * (target.pressure.clamp(0.0, 1.2) - n.pressure);
                n.vibrato_depth += k * (target.vibrato_depth - n.vibrato_depth);
                n.growl += k * (target.growl.clamp(0.0, 1.0) - n.growl);
                n.vibrato_hz = target.vibrato_hz;
                n.growl_hz = target.growl_hz;
                self.phase += n.vibrato_hz / RATE;
                self.phase -= self.phase.floor();
                self.growl_phase += n.growl_hz / RATE;
                self.growl_phase -= self.growl_phase.floor();

                let white = self.noise.white();
                let tongue = self.tongue.step(mouth.tongue);
                let pr = n.pressure.max(0.0);
                let vib = 1.0 + n.vibrato_depth * (std::f32::consts::TAU * self.phase).sin();
                // The hum: a sine at the hum's pitch, roughened with noise.
                let hum = (std::f32::consts::TAU * self.growl_phase).sin();
                let growl = 1.0 + n.growl * (0.5 * hum + 0.06 * hum.abs() * white);
                let onset = (pr * 20.0).min(1.0);
                let gamma = onset
                    * between(spec.gamma_lo, spec.gamma_hi, pr.min(1.0))
                    * vib
                    * growl
                    * (1.0 + spec.noise * white)
                    // The mouth empties a little as the air starts to flow, and the lungs catch
                    // it up over the next few tens of ms.
                    * (1.0 - SAG * self.tongue.air * (1.0 - tongue));
                // The hum shakes the jaw too, so the embouchure beats with it.
                let opening = between(spec.open_lo, 1.0, pr.min(1.0)) * (1.0 + 0.3 * n.growl * hum);
                let zeta = spec.zeta * opening.sqrt();

                // The lengths move slowly: work them out every few samples.
                if i % RETUNE == 0 {
                    let hz = n.pitch_hz;
                    (bore_len, tip_len) = self.lengths(hz, zeta);
                    (bell_gain, bell_bright) = bell(&spec, hz, mix);
                }
                let from_bell = self.bore.read(bore_len);
                self.bell += bell_bright * (from_bell - self.bell);
                let back_bell = -bell_gain * self.bell;
                let t = self.tip.read(tip_len);
                let back_tip = -self.tip_loss.step(t, TIP_LOSS, TIP_BRIGHT);

                // The reed closes as the pressure across it pushes (no further than shut).
                let closing = (a1 * self.y1 + a2 * self.y2 + b * self.last_dp).min(1.0);
                self.y2 = self.y1;
                self.y1 = closing;
                // The tongue holds the tip shut, whatever the reed would do.
                let open = zeta * (1.0 - closing).max(0.0) * (1.0 - tongue);
                let (u, pressure) = reed_flow(gamma, back_bell + back_tip, open);
                self.last_dp = gamma - pressure;
                // How far the pressure swings about its mean: the oscillation's size.
                self.mean += 0.002 * (pressure - self.mean);
                self.swing += 0.002 * ((pressure - self.mean).abs() - self.swing);
                // The jet through the slit is turbulent, the more so just after the release;
                // the release's puff is broadband.
                self.hiss += 0.6 * (white - self.hiss);
                let t = &self.tongue;
                let turb = spec.turbulence * u.abs() * self.hiss * (1.0 + ONSET_AIR * t.air)
                    + spec.puff * t.puff * gamma * white * (1.0 - tongue);
                let pressure = pressure + turb;
                self.bore.write(pressure - back_bell);
                self.tip.write(pressure - back_tip);

                // Air rushing past a reed held nearly shut: soft, so heard only quietly.
                self.air_lp += 0.3 * (white - self.air_lp);
                let air = spec.air * gamma * (1.0 - pr.min(1.0)) * self.air_lp;
                // What leaves the bell: the arriving wave less what it reflects. Everything is in
                // shares of the closing pressure, which scales with the reed's opening.
                let kept = self.radiate.step(from_bell, spec.loss, spec.bright);
                sum += opening * (from_bell - kept + air);
            }
            let x = sum / OVERSAMPLE as f32;
            self.dc_y = x - self.dc_x + 0.995 * self.dc_y;
            self.dc_x = x;
            *y = self.dc_y;
        }
    }
}

/// The bell's reflection `(gain, bright)` (as [`Loss::step`]) for a note at `hz` with `mix`
/// (0 to 1) of the wall losses in.
///
/// A real bore's wall losses grow with frequency (as its square root: Fletcher & Rossing,
/// ch. 8), so each resonance is weaker than the one below and the fundamental speaks first.
/// The bell's lowpass alone barely tells the low notes' first two resonances apart, and a
/// breath that rises gently (or a tongue that comes off slowly) let the second win: the low
/// notes jumped the octave and stayed there. With the wall losses in, the reflection is held
/// under a lowpass at a few times the note, its gain made up so the fundamental loses no more
/// than before: the second resonance a few per cent weaker, which is enough. They are losses in
/// the bore, not at the bell, so what the bell radiates is still worked out from its own
/// reflection. Once a note has found its register they fade out ([`Reed::play`]).
pub fn bell(spec: &ReedSpec, hz: f32, mix: f32) -> (f32, f32) {
    let own = spec.bright.clamp(0.05, 1.0);
    if spec.wall <= 0.0 || mix <= 0.0 {
        return (spec.loss, own);
    }
    let multiple = spec.wall * (hz / spec.wall_hz).max(1.0).powi(2);
    let wall = 1.0 - (-std::f32::consts::TAU * multiple * hz / RATE).exp();
    let spec = ReedSpec {
        bright: own,
        ..*spec
    };
    let bright = spec.bright + mix.min(1.0) * (spec.bright.min(wall) - spec.bright);
    let w = std::f32::consts::TAU * hz / RATE;
    let mag = |b: f32| {
        let a = 1.0 - b;
        b / (1.0 - 2.0 * a * w.cos() + a * a).sqrt()
    };
    (
        (spec.loss * mag(spec.bright) / mag(bright)).min(0.999),
        bright,
    )
}

/// Samples of delay at `w` radians per sample of the one-pole lowpass `y += b (x − y)` (as
/// [`Loss::lag_at`], without its floor on `b`).
pub fn one_pole_lag(b: f32, w: f32) -> f32 {
    let a = 1.0 - b.clamp(1e-3, 1.0);
    if w <= 1e-6 {
        return a / (1.0 - a);
    }
    (a * w.sin()).atan2(1.0 - a * w.cos()) / w
}

/// Samples (at the bore's rate) the reed adds to the round trip at `hz` with `zeta`: its
/// compliance and the flow it lets through act as a little extra volume at the bore's top, more
/// as the reed opens and as the note nears the reed's own resonance (a spring-mass system below
/// resonance). The form is physical; its three numbers are fitted to measurements across each
/// instrument's range and dynamics (`tests/reeds.rs` holds every note to 10 cents).
pub fn reed_lag(spec: &ReedSpec, hz: f32, zeta: f32) -> f32 {
    let r = (hz / spec.reed_hz).min(0.7);
    (spec.lag + spec.lag_zeta * zeta) / (1.0 - r * r).powf(spec.lag_rise)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_solves_its_equation() {
        for &(g, inc, open) in &[
            (0.5, 0.1, 0.3),
            (0.4, 0.9, 0.2),
            (0.6, -0.3, 0.0),
            (0.3, 0.3, 0.5),
        ] {
            let (u, p) = reed_flow(g, inc, open);
            let d: f32 = g - p;
            let want = open * d.abs().sqrt() * d.signum();
            assert!((u - want).abs() < 1e-5, "{g} {inc} {open}: {u} vs {want}");
            assert!((p - inc - u).abs() < 1e-6);
        }
        // A shut reed passes nothing.
        assert_eq!(reed_flow(0.7, 0.1, 0.0).0, 0.0);
    }

    #[test]
    fn reed_resonance_passes_steady_pressure() {
        let (a1, a2, b) = reed_coefs(2000.0, 0.3, RATE);
        let (mut y1, mut y2) = (0.0f32, 0.0f32);
        for _ in 0..10_000 {
            let y = a1 * y1 + a2 * y2 + b;
            y2 = y1;
            y1 = y;
        }
        assert!((y1 - 1.0).abs() < 1e-4);
    }
}
