//! A flute: an air jet across the embouchure hole, striking the edge, driving a cylindrical bore
//! open at both ends.
//!
//! The structure is Cook's flute (Cook, "A meta-wind-instrument physical model", ICMC 1992, and
//! the Synthesis ToolKit's `Flute`, permissive licence; re-derived here, no code copied): a bore
//! delay line closed into a loop through the reflection at its open ends, and a jet delay line
//! carrying the bore's sound across the mouth hole to a saturating jet nonlinearity whose output
//! feeds the bore again. What is our own:
//!
//! - The jet's travel time comes from the jet's length over its speed, as in Fletcher & Rossing
//!   (The Physics of Musical Instruments, ch. 16) and de la Cuadra's jet measurements: speed goes
//!   as the square root of the blowing pressure, so blowing harder shortens the jet delay. The
//!   note speaks best with the jet delay near half a period; down at about a quarter period the
//!   octave takes over (and holds until the jet is back to about 0.3), which is how a flautist
//!   overblows: a harder breath, and the lips forward for a shorter jet.
//! - The jet's sigmoid is centred slightly off the edge (`offset`), giving the even harmonics a
//!   real flute has.
//! - Its strength grows with pressure, so the jet saturates harder when blown harder: louder and
//!   brighter together.
//! - The tone is heard through the open end, which passes what it does not reflect: the
//!   radiation is the complement of the end's lowpass (Smith, Physical Audio Signal Processing,
//!   "Open-ended pipes"), so the highs come out stronger than they ring inside.
//! - The bore's length is solved per block so the note stays in tune however the jet pulls its
//!   phase (a describing-function estimate of the loop at the fundamental).
//! - Breath turbulence goes in at the jet and into the bore, inside the loop: the bore's
//!   resonances shape it into the airy, pitched hiss of a real flute.

use crate::breath::{Inhale, Mouth, Noise, Tongue};
use crate::waveguide::{Delay, Loss};
use crate::{BLOCK, SAMPLE_RATE};
use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

/// What the player does: the fingering, the breath, the lips, the tongue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Breath {
    /// The fingered note's pitch (its fundamental, whatever the lips do).
    pub pitch_hz: f32,
    /// Blowing pressure, 0 to 2 (normal playing 0.3 to 1). Speaks from about 0.2; the tone
    /// grows as its square, about 25 dB from 0.3 to 1.
    pub pressure: f32,
    /// Jet length as a share of the fingered note's period, at a pressure of 0.5 (the jet's
    /// travel time shrinks as the breath grows). About 0.5 is a relaxed embouchure; at about
    /// 0.35 a hard breath (about 1 and up) flips the note up an octave. See [`mode`].
    pub jet_ratio: f32,
    /// Breath vibrato: rate, Hz, and depth, a share of the pressure.
    pub vibrato_hz: f32,
    pub vibrato_depth: f32,
    /// The tongue: 0 lets the air through, 1 stops it. Releasing it gives the note a chiff.
    pub tongue: f32,
}

impl Default for Breath {
    fn default() -> Self {
        Self {
            pitch_hz: 880.0,
            pressure: 0.0,
            jet_ratio: 0.5,
            vibrato_hz: 5.0,
            vibrato_depth: 0.0,
            tongue: 0.0,
        }
    }
}

/// The instrument: fixed for one flute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluteSpec {
    /// Reflection at the open ends, round trip: gain and brightness (see [`Loss`]).
    pub loss: f32,
    pub bright: f32,
    /// How hard the jet drives the bore per unit pressure.
    pub jet_gain: f32,
    /// The jet's half-width in deflection, at pressure 1: a deflection this big (times the
    /// square root of the pressure) swings the jet fully across the edge. The loop's
    /// small-signal gain goes as `jet_gain * pressure^1.5 / width`, so the harder the breath the
    /// deeper the jet saturates: a soft note is nearly a sine, a loud one rich.
    pub width: f32,
    /// Where the jet stops following the bore, as a multiple of the note's frequency: it damps
    /// the high modes, so the note settles on the fundamental (or the octave when overblown).
    pub jet_cutoff: f32,
    /// How far the jet sits off the edge (gives the even harmonics).
    pub offset: f32,
    /// Breath turbulence (it grows as pressure^1.5): into the jet, and into the bore.
    pub noise_jet: f32,
    pub noise_bore: f32,
    /// The puff of the tongue's release, a share of the breath behind it, into the jet.
    pub puff: f32,
    /// How much shorter the jet runs in the air just after a hard release, a share: the fast
    /// first air leans the jet towards the octave for a moment (the chiff's upper flicker).
    pub flicker: f32,
    /// The air of the fingers moving under a running breath (a slur), as a share of a
    /// tongue's release: a quick key change lets a little turbulence through. A cantabile
    /// player keeps it small.
    pub finger_air: f32,
}

impl FluteSpec {
    pub fn concert() -> Self {
        Self {
            loss: 0.96,
            bright: 0.75,
            jet_gain: 1.0,
            width: 1.0,
            jet_cutoff: 3.0,
            offset: 0.8,
            noise_jet: 0.1,
            noise_bore: 0.5,
            puff: 0.6,
            flicker: 0.25,
            finger_air: 0.5,
        }
    }
}

/// The jet striking the edge: a sigmoid in how far the jet is deflected (`x`), centred `offset`
/// off the edge and with the centre taken away (no steady flow into the bore). It falls as `x`
/// rises: in this loop's sign convention that is the jet pushing back into the bore.
pub fn jet(x: f32, offset: f32) -> f32 {
    -(soft_tanh(x + offset) - soft_tanh(offset))
}

/// tanh to within about 2 % (a rational fit), monotone and held to ±1. Cheap enough to run per
/// sample at twice the rate.
pub fn soft_tanh(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    (x * (27.0 + x2) / (27.0 + 9.0 * x2)).clamp(-1.0, 1.0)
}

/// Jet delay, samples: the jet's length (`jet_ratio` of a `period` at pressure 0.5) over its
/// speed, which goes as the square root of the pressure (Bernoulli).
pub fn jet_delay(period: f32, jet_ratio: f32, pressure: f32) -> f32 {
    jet_ratio * period * (0.5 / pressure.max(0.02)).sqrt()
}

/// Phase lag, radians, of the one-pole lowpass `y += c (x - y)` at `w` radians per sample.
pub fn one_pole_phase(c: f32, w: f32) -> f32 {
    let a = 1.0 - c;
    (a * w.sin()).atan2(1.0 - a * w.cos())
}

/// The jet's lowpass coefficient for a note at `w` radians per sample: the jet answers slow
/// wiggles and smears fast ones, cutting off at `ratio` times the note.
pub fn jet_pole(w: f32, ratio: f32) -> f32 {
    1.0 - (-(ratio * w).min(3.0)).exp()
}

/// Bore round-trip length, samples, so that mode `n` of the bore (1 the fundamental, 2 the
/// octave) sounds `n w` (`w` in radians per sample) when the end reflection is a one-pole of
/// `gain` and `bright` and the jet comes back `jet` samples later, through a lowpass `c` and a
/// falling sigmoid. A describing-function estimate: the jet's gain is whatever makes the loop's
/// gain exactly 1 at that frequency, and its phase then pulls the pitch, which the length takes
/// back.
pub fn bore_length(w: f32, n: f32, gain: f32, bright: f32, jet: f32, c: f32) -> f32 {
    let wn = n * w;
    let a = 1.0 - bright.clamp(0.05, 1.0);
    // The end's magnitude at wn.
    let (s, co) = wn.sin_cos();
    let h = gain * (1.0 - a) / ((1.0 - a * co).powi(2) + (a * s).powi(2)).sqrt();
    // The jet path relative to the direct one: g e^{i alpha}, with g solved so that
    // |1 + g e^{i alpha}| = 1 / h.
    let alpha = PI - wn * jet - one_pole_phase(c, wn);
    let (sa, ca) = alpha.sin_cos();
    let g = (-ca + (ca * ca - 1.0 + 1.0 / (h * h)).max(0.0).sqrt()).max(0.0);
    let psi = (g * sa).atan2(1.0 + g * ca);
    (TAU * n - wn * Loss::lag_at(bright, wn) + psi) / wn
}

/// Which bore mode the jet drives (1 the fundamental, 2 the octave), given the one it drives
/// now and `r`, the jet delay as a share of the fingered period. Near half a period the
/// fundamental is best; a jet much shorter (or much longer) favours the octave. As in a real
/// flute the jump has hysteresis: a sounding fundamental holds until the jet is down to about a
/// quarter period, and once overblown the octave holds until it is back up to about 0.3.
/// Measured on this model's own loop, so the tuning follows the mode that actually sounds.
/// `now` 0 means silent: a note starting from rest takes the octave below 0.3.
pub fn mode(now: u8, r: f32) -> u8 {
    let low = match now {
        1 => 0.245,
        2 => 0.295,
        _ => 0.295,
    };
    let high = match now {
        1 => 0.68,
        _ => 0.62,
    };
    if r < low || r > high {
        2
    } else {
        1
    }
}

/// Cents the fundamental runs off what [`bore_length`] predicts, for a jet delay of `r`
/// periods, measured on this loop: the describing function ignores the jet's harmonics, whose
/// pull grows as the jet moves off its best delay, more so for low notes. Taken back off the
/// length. (Fitted from 262 Hz to 1.8 kHz, r 0.3 to 0.6.)
pub fn residual_cents(hz: f32, r: f32) -> f32 {
    93.0 * (262.0 / hz.max(20.0)).powf(0.45) * (r - 0.45)
}

/// The bore and jet run this many times faster than the output, for fine tuning.
pub const OVERSAMPLE: usize = 2;
const RATE: f32 = SAMPLE_RATE * OVERSAMPLE as f32;
/// Breath smoothing, s.
const SMOOTH: f32 = 0.012;
/// A pitch change bigger than this (a share, about 30 cents) under a running breath is a slur.
const SLUR: f32 = 0.0175;

/// One flute voice. Made on the control side; [`Jet::process`] never allocates.
pub struct Jet {
    pub spec: FluteSpec,
    bore: Delay,
    jet: Delay,
    end: Loss,
    now: Breath,
    /// Bore length, samples, smoothed towards the block's target.
    length: f32,
    /// The tongue; the air after its release is the chiff.
    tongue: Tongue,
    /// The bore mode sounding (0 silent, 1 fundamental, 2 octave).
    mode: u8,
    /// The jet's lowpassed deflection.
    smear: f32,
    phase: f32,
    noise: Noise,
    /// Lowpassed turbulence (a breath is not white).
    hiss: f32,
    /// DC blocker on the output.
    dc_x: f32,
    dc_y: f32,
}

impl Jet {
    pub fn new(spec: FluteSpec, lowest_hz: f32) -> Self {
        let max = (RATE / lowest_hz.max(20.0)).ceil() as usize + 8;
        Self {
            spec,
            bore: Delay::new(max),
            jet: Delay::new(max),
            end: Loss::default(),
            now: Breath {
                tongue: 1.0,
                ..Breath::default()
            },
            length: 0.0,
            tongue: Tongue::new(),
            smear: 0.0,
            mode: 0,
            phase: 0.0,
            noise: Noise::new(0x2545_f491),
            hiss: 0.0,
            dc_x: 0.0,
            dc_y: 0.0,
        }
    }

    /// Plays one block (at most [`BLOCK`] samples) towards `target`, writing the radiated sound
    /// into `out`.
    pub fn process(&mut self, target: &Breath, out: &mut [f32]) {
        self.play(target, &Mouth::default(), out);
    }

    /// Plays one block towards `target` with the tongue as `mouth` has it too (the tongue is on
    /// if either has it on; the inhale is the instrument's to add). The breath behind the
    /// tongue rushes out when it comes off: a puff and a burst of turbulence into the jet and
    /// the bore, the jet running fast and short for a moment (the chiff), the tone growing out
    /// of that.
    pub fn play(&mut self, target: &Breath, mouth: &Mouth, out: &mut [f32]) {
        debug_assert!(out.len() <= BLOCK);
        let spec = self.spec;
        let k = 1.0 - (-1.0 / (SMOOTH * RATE)).exp();
        self.tongue.prepare(mouth.hardness, RATE);
        let tongue_goal = target.tongue.max(mouth.tongue).clamp(0.0, 1.0);
        let max = self.bore.max();
        let hz = target.pitch_hz.clamp(20.0, RATE / 8.0);
        let w = TAU * hz / RATE;
        let period = RATE / hz;
        let p_target = target.pressure.clamp(0.0, 2.0);
        // The block's tuned length, from the steady breath (vibrato and transients aside).
        let c = jet_pole(w, spec.jet_cutoff);
        let steady_jet = jet_delay(period, target.jet_ratio, p_target.max(0.1));
        let r = steady_jet / period;
        let sounding = self.now.pressure * (1.0 - self.tongue.pos) >= 0.05;
        // The fingers moving under a running breath: a slur's transition.
        if sounding && (hz / self.now.pitch_hz.max(1.0)).ln().abs() > SLUR {
            self.tongue.finger(spec.finger_air);
        }
        self.mode = if !sounding {
            mode(0, r)
        } else {
            mode(self.mode, r)
        };
        let n = self.mode as f32;
        let mut goal = bore_length(w, n, spec.loss, spec.bright, steady_jet, c);
        if self.mode == 1 {
            goal *= (residual_cents(hz, r) / 1200.0).exp2();
        }
        let goal = goal.clamp(2.0, max);
        if self.length == 0.0 {
            self.length = goal;
            self.now.pitch_hz = hz;
        }
        for y in out.iter_mut() {
            let mut sum = 0.0;
            for _ in 0..OVERSAMPLE {
                let n = &mut self.now;
                n.pitch_hz += 4.0 * k * (hz - n.pitch_hz);
                n.pressure += k * (p_target - n.pressure);
                n.jet_ratio += k * (target.jet_ratio - n.jet_ratio);
                n.vibrato_depth += k * (target.vibrato_depth - n.vibrato_depth);
                n.vibrato_hz = target.vibrato_hz;
                self.length += 4.0 * k * (goal - self.length);
                let tongue = self.tongue.step(tongue_goal);
                let (chiff, puff) = (self.tongue.air, self.tongue.puff);
                self.phase += n.vibrato_hz / RATE;
                self.phase -= self.phase.floor();

                let n = self.now;
                let vib = 1.0 + n.vibrato_depth * (TAU * self.phase).sin();
                let p = (n.pressure * vib * (1.0 - tongue)).max(0.0);
                let period = RATE / n.pitch_hz;
                // As jet_delay, sharing the one square root with the jet's reach below; shorter
                // in the chiff of a hard release.
                let root = p.max(0.02).sqrt();
                let flick = 1.0 - spec.flicker * self.tongue.hardness * chiff;
                let jet_len = (n.jet_ratio * period * FRAC_1_SQRT_2 / root * flick).clamp(1.0, max);

                // Turbulence: lowpassed white noise growing as pressure^1.5 (faster than the
                // tone near the threshold, so soft notes are the breathiest), stronger in the
                // chiff.
                let white = self.noise.white();
                self.hiss += 0.5 * (white - self.hiss);
                let turb = 2.0 * self.hiss * p * root * (1.0 + 4.0 * chiff);
                // The release's puff: the air behind the tongue, broadband.
                let puff = spec.puff * puff * n.pressure * white * (1.0 - tongue);

                // The wave arriving at the open end, and what it reflects back, dulled.
                let arrive = self.bore.read(self.length);
                let back = self.end.step(arrive, spec.loss, spec.bright);
                // The jet carries the bore's sound (and turbulence) across the mouth hole.
                self.jet.write(back + spec.noise_jet * turb + puff);
                self.smear += c * (self.jet.read(jet_len) - self.smear);
                let deflect = self.smear;
                // The jet's flow grows as the pressure; its reach across the edge as the
                // square root (its width over its speed), so a harder breath also saturates it
                // more deeply.
                let reach = spec.width * root;
                let drive = spec.jet_gain * p * p * jet(deflect / reach, spec.offset);
                self.bore
                    .write(back + drive + spec.noise_bore * turb * (1.0 + 2.0 * chiff));

                // What leaves the end: what it does not reflect (a highpass).
                sum += arrive - back;
            }
            let x = sum / OVERSAMPLE as f32;
            // Block DC (about 10 Hz).
            self.dc_y = x - self.dc_x + 0.9987 * self.dc_y;
            self.dc_x = x;
            *y = self.dc_y;
        }
    }
}

/// A concert flute in C: one jet voice. C4 (262 Hz) to C7 (2093 Hz).
pub struct Flute {
    pub voice: Jet,
    /// The player's inhale between phrases, heard dry.
    pub inhale: Inhale,
}

impl Default for Flute {
    fn default() -> Self {
        Self {
            voice: Jet::new(FluteSpec::concert(), 250.0),
            inhale: Inhale::new(0.05, 0xF1_07E1),
        }
    }
}

impl Flute {
    /// One block (at most [`BLOCK`] samples) towards `b`, into `out`.
    pub fn process(&mut self, b: &Breath, out: &mut [f32]) {
        self.voice.process(b, out);
    }

    /// One block with the tongue and the inhale as `m` has them (see [`Jet::play`]).
    pub fn play(&mut self, b: &Breath, m: &Mouth, out: &mut [f32]) {
        self.voice.play(b, m, out);
        self.inhale.add(m.inhale, out);
    }

    /// Renders `seconds` with the breath `at(time)` read once a block. For tests and examples:
    /// it allocates its output.
    pub fn render(&mut self, seconds: f32, at: impl Fn(f32) -> Breath) -> Vec<f32> {
        let n = (seconds * SAMPLE_RATE) as usize;
        let mut out = vec![0.0; n];
        for (i, block) in out.chunks_mut(BLOCK).enumerate() {
            let t = (i * BLOCK) as f32 / SAMPLE_RATE;
            self.process(&at(t), block);
        }
        out
    }

    /// As [`Self::render`], with the mouth too (allocates its output).
    pub fn render_with(&mut self, seconds: f32, at: impl Fn(f32) -> (Breath, Mouth)) -> Vec<f32> {
        let n = (seconds * SAMPLE_RATE) as usize;
        let mut out = vec![0.0; n];
        for (i, block) in out.chunks_mut(BLOCK).enumerate() {
            let (b, m) = at((i * BLOCK) as f32 / SAMPLE_RATE);
            self.play(&b, &m, block);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_tanh_is_close_and_bounded() {
        for i in -40..=40 {
            let x = i as f32 * 0.1;
            assert!((soft_tanh(x) - x.tanh()).abs() < 0.025, "{x}");
        }
        assert_eq!(soft_tanh(100.0), 1.0);
        assert_eq!(soft_tanh(-100.0), -1.0);
    }

    #[test]
    fn jet_falls_and_is_centred() {
        assert_eq!(jet(0.0, 0.25), 0.0);
        assert!(jet(0.5, 0.25) < 0.0 && jet(-0.5, 0.25) > 0.0);
        assert!(jet(10.0, 0.25).abs() <= 2.0);
    }

    #[test]
    fn harder_breath_shortens_the_jet() {
        assert!((jet_delay(100.0, 0.5, 0.5) - 50.0).abs() < 1e-4);
        assert!(jet_delay(100.0, 0.5, 1.0) < jet_delay(100.0, 0.5, 0.5));
    }

    #[test]
    fn bore_length_is_near_a_period_and_exact_with_no_pull() {
        let w = TAU / 100.0;
        // A jet of exactly half a period pulls nothing: only the end's lag comes off.
        let l = bore_length(w, 1.0, 0.96, 0.75, 50.0, 1.0);
        assert!((l - (100.0 - Loss::lag_at(0.75, w))).abs() < 1e-3, "{l}");
        // Other jets pull a little either way.
        let short = bore_length(w, 1.0, 0.96, 0.75, 35.0, 1.0);
        let long = bore_length(w, 1.0, 0.96, 0.75, 65.0, 1.0);
        assert!((short - l).abs() < 5.0 && (long - l).abs() < 5.0);
        assert!(short != long);
        // The octave's length is still about one fundamental period.
        let oct = bore_length(w, 2.0, 0.96, 0.75, 25.0, 1.0);
        assert!((oct - 100.0).abs() < 5.0, "{oct}");
    }

    #[test]
    fn a_short_jet_favours_the_octave() {
        let w = TAU / 100.0;
        assert_eq!(mode(0, 0.5), 1);
        assert_eq!(mode(0, 0.27), 2);
        // Hysteresis: a sounding fundamental holds at 0.27; the octave holds at 0.28.
        assert_eq!(mode(1, 0.27), 1);
        assert_eq!(mode(1, 0.2), 2);
        assert_eq!(mode(2, 0.28), 2);
        assert_eq!(mode(2, 0.35), 1);
        assert!(residual_cents(262.0, 0.3) < 0.0 && residual_cents(262.0, 0.6) > 0.0);
        assert!(one_pole_phase(0.5, w) > 0.0 && one_pole_phase(1.0, w).abs() < 1e-6);
    }
}
