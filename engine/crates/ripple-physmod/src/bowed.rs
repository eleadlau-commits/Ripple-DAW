//! A bowed string: waveguide segments (bow to bridge, bow to nut) joined at the bow by the
//! friction law. Clean tone, crunch at too much force and whistle at too little all come from
//! [`crate::friction::junction`]; nothing here fakes them.
//!
//! The same string can be touched lightly by a finger ([`Touch`]: natural and artificial
//! harmonics) and plucked ([`Pluck`]: pizzicato). The bridge's loss is a linear-phase filter
//! ([`LinearLoss`]), so a dull string's partials stay harmonic and it plays in tune.

use crate::friction::{junction, Heat, Rosin};
use crate::waveguide::Delay;
use crate::SAMPLE_RATE;

/// A finger resting on the string: `position` as a share of the (stopped) string from the
/// bridge, like `bow_position`; `pressure` 0 (not touching) to 1 (pressed right down: a full
/// stop there). About 0.5 is the light touch of a harmonic: it soaks up most of each wave that
/// passes, so every partial without a node under the finger dies within a few periods, and the
/// ones with a node there ring on. Touch at 1/2, 1/3 or 1/4 of an open string for natural
/// harmonics; stop a note (`pitch_hz`) and touch at 3/4 of it (a fourth above the stop) for the
/// artificial harmonic two octaves up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    pub position: f32,
    pub pressure: f32,
}

impl Default for Touch {
    fn default() -> Self {
        Self {
            position: 0.5,
            pressure: 0.0,
        }
    }
}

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
    /// A light finger on the string, for harmonics.
    pub touch: Touch,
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
            touch: Touch::default(),
        }
    }
}

/// A pizzicato: where the finger pulls the string (share of the string from the bridge), how
/// far (`strength`, the string's speed just after it lets go, m/s: 0.5 is a firm mezzo-forte),
/// and how wide the finger's pad is (share of the string, about 0.03 for a fingertip to 0.12
/// for a soft, flat pad): a wider finger lets go more gently and the pluck is darker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pluck {
    pub position: f32,
    pub strength: f32,
    pub width: f32,
}

impl Default for Pluck {
    fn default() -> Self {
        // Pizzicato is plucked over the fingerboard's end, far from the bridge.
        Self {
            position: 0.25,
            strength: 0.5,
            width: 0.06,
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
    /// Bow-hair hiss (after the loop: it doesn't drive it), as loud as the slipping and a little
    /// with the bow's speed, growing with the force and nearer the bridge.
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

/// The pluck's push fades over this long (s) so the string isn't left with a steady force on
/// it: an ideal pluck in velocity waves is a step that lasts for ever (Smith, *Physical Audio
/// Signal Processing*, "Ideal plucked string"), and this keeps the step's sound while letting
/// the string come back to rest.
const PLUCK_FADE: f32 = 0.03;

/// The longest half-width of the bridge's loss filter, in samples.
pub const LOSS_HALF: usize = 12;

/// The loss filter's taps for brightness `bright` (0 dull to 1 no filtering): the centre tap
/// and the taps either side of it, and how many there are each side (its delay, in samples, at
/// every frequency). A symmetric kernel whose spread matches the one-pole lowpass
/// `y = (1 − a) x + a y` (a = 1 − bright) the string used before, so it sounds as dull: both
/// lose `w² · a / (1 − a)²` of power at low frequency `w`. Being symmetric it delays every
/// partial alike, so the string's partials stay harmonic.
///
/// Why it matters: the one-pole delays low partials more than high ones (2.3 samples at DC,
/// less higher up, for bright 0.3), which stretches the partials apart; the bow locks them into
/// one period anyway, at a compromise that ran up to 17 cents sharp at 2.6 kHz. A linear-phase
/// loop filter is Smith's remedy for loop-filter dispersion (*Physical Audio Signal Processing*,
/// "Loop filter design" in the Karplus-Strong chapters).
pub fn loss_kernel(bright: f32) -> ([f32; LOSS_HALF + 1], usize) {
    let a = 1.0 - bright.clamp(0.05, 1.0);
    let var = a / ((1.0 - a) * (1.0 - a));
    let mut taps = [0.0; LOSS_HALF + 1];
    if var <= 0.5 {
        // Three taps [c, 1 − 2c, c] have spread 2c: exact, and never below zero gain.
        let c = 0.5 * var;
        taps[0] = 1.0 - 2.0 * c;
        taps[1] = c;
        return (taps, if c > 0.0 { 1 } else { 0 });
    }
    // A sampled Gaussian, three spreads each side (capped: the dullest strings are a little
    // brighter than asked).
    let sigma = var.sqrt();
    let half = ((3.0 * sigma).ceil() as usize).min(LOSS_HALF);
    let mut sum = 0.0;
    for (k, t) in taps.iter_mut().enumerate().take(half + 1) {
        *t = (-0.5 * (k * k) as f32 / var).exp();
        sum += if k == 0 { *t } else { 2.0 * *t };
    }
    for t in &mut taps[..=half] {
        *t /= sum;
    }
    (taps, half)
}

/// The loss where the string meets the bridge: [`loss_kernel`]'s symmetric filter and a gain.
/// Its delay is a whole `half` samples at every frequency.
#[derive(Debug, Clone, Copy)]
pub struct LinearLoss {
    hist: [f32; 32],
    pos: usize,
    taps: [f32; LOSS_HALF + 1],
    half: usize,
    bright: f32,
}

impl Default for LinearLoss {
    fn default() -> Self {
        Self {
            hist: [0.0; 32],
            pos: 0,
            taps: [0.0; LOSS_HALF + 1],
            half: 0,
            // Not a brightness, so the first `tune` designs the filter.
            bright: f32::NAN,
        }
    }
}

impl LinearLoss {
    /// Designs the filter for `bright` if it changed (no allocation: a few `exp`s).
    pub fn tune(&mut self, bright: f32) {
        if bright != self.bright {
            (self.taps, self.half) = loss_kernel(bright);
            self.bright = bright;
        }
    }

    /// The filter's delay, samples.
    pub fn delay(&self) -> usize {
        self.half
    }

    /// One sample in, one out (`half` samples late), times `gain`.
    pub fn step(&mut self, x: f32, gain: f32) -> f32 {
        const MASK: usize = 31;
        self.pos = (self.pos + 1) & MASK;
        self.hist[self.pos] = x;
        let h = self.half;
        let mid = (self.pos + 32 - h) & MASK;
        let mut y = self.taps[0] * self.hist[mid];
        for k in 1..=h {
            y += self.taps[k] * (self.hist[(mid + k) & MASK] + self.hist[(mid + 32 - k) & MASK]);
        }
        gain * y
    }

    pub fn clear(&mut self) {
        self.hist = [0.0; 32];
    }
}

/// How much of a passing wave a finger of `pressure` (0 to 1) takes out, as a share `g` of the
/// waves meeting under it: the finger is a dashpot of resistance `R` on a string of impedance
/// `Z`, and `g = R / (R + 2Z)`. So `g` is the pressure itself, read as that ratio: 0 lets every
/// wave through, 1 reflects every wave (a rigid stop), and 0.5 (R = 2Z) absorbs the most
/// energy, half of each wave. Smith, *Physical Audio Signal Processing*, "Dashpot terminations"
/// and the loaded-string scattering junction.
pub fn touch_share(pressure: f32) -> f32 {
    pressure.clamp(0.0, 1.0)
}

/// The finger's scattering junction: the waves arriving from either side, `left` and `right`
/// (velocities, m/s), and the share `g` it takes. Returns the waves leaving (to the right, to
/// the left): each passes through, less `g` of the sum.
pub fn touch_junction(left: f32, right: f32, g: f32) -> (f32, f32) {
    let delta = -g * (left + right);
    (left + delta, right + delta)
}

/// Where the finger sits for the waveguide, which keeps it between the bow and the nut: a touch
/// between the bow and the bridge is mirrored to the same share from the nut, which has the
/// same nodes (a harmonic at 1/4 from the bridge is the harmonic at 3/4).
pub fn touch_place(touch: f32, beta: f32) -> f32 {
    let t = touch.clamp(0.0, 1.0);
    let t = if t < beta + 0.01 { 1.0 - t } else { t };
    t.clamp(beta + 0.01, 1.0)
}

/// One white noise sample in ±1 from the xorshift `state`.
pub fn white(state: &mut u32) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    (*state as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// The raised-cosine rise of a pluck's push, 0 to 1 over `len` samples.
pub fn pluck_rise(t: f32, len: f32) -> f32 {
    if t >= len {
        return 1.0;
    }
    0.5 - 0.5 * (std::f32::consts::PI * t.max(0.0) / len.max(1.0)).cos()
}

/// One bowed string. Made on the control side; [`Bowed::process`] never allocates.
pub struct Bowed {
    pub spec: StringSpec,
    /// Bow (or plucking finger) to the touching finger, and back: one way each.
    near_out: Delay,
    near_back: Delay,
    /// The touching finger to the nut and back.
    far: Delay,
    /// Bow to the bridge and back.
    bridge: Delay,
    loss: LinearLoss,
    heat: Heat,
    now: Gesture,
    /// Where the string meets the bow, or the plucking finger after a pluck while the bow is off.
    contact: f32,
    plucked: bool,
    pluck_t: f32,
    pluck_len: f32,
    pluck_amp: f32,
    pluck_env: f32,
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
        let max = (RATE / lowest_hz.max(20.0)).ceil() as usize + 2 * LOSS_HALF + 4;
        Self {
            spec,
            near_out: Delay::new(max),
            near_back: Delay::new(max),
            far: Delay::new(max),
            bridge: Delay::new(max),
            loss: LinearLoss::default(),
            heat: Heat::default(),
            now: Gesture::default(),
            contact: Gesture::default().bow_position,
            plucked: false,
            pluck_t: f32::INFINITY,
            pluck_len: 1.0,
            pluck_amp: 0.0,
            pluck_env: 0.0,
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
        if !self.plucked {
            self.contact = g.bow_position;
        }
    }

    /// Plucks the string (pizzicato) at the start of the next block. Leave the bow off
    /// (`bow_force` 0): until it comes back the string is held at the plucking point, not the
    /// bow's. Call [`Bowed::jump`] first to land the new note without a glide.
    pub fn pluck(&mut self, p: &Pluck) {
        self.contact = p.position.clamp(0.02, 0.5);
        self.plucked = true;
        let period = RATE / self.now.pitch_hz.max(20.0);
        // The finger's pad lets go over the time a wave takes to cross it, plus a little slip.
        self.pluck_len = (p.width.clamp(0.0, 0.5) * 0.5 * period + 0.0002 * RATE).max(1.0);
        self.pluck_amp = p.strength;
        self.pluck_t = 0.0;
        self.pluck_env = 1.0;
    }

    pub fn clear(&mut self) {
        self.near_out.clear();
        self.near_back.clear();
        self.far.clear();
        self.bridge.clear();
        self.loss.clear();
        self.heat = Heat::default();
        self.hp = 0.0;
        self.pluck_t = f32::INFINITY;
    }

    /// Plays one block towards `target`, writing the bridge's signal (m/s) into `out`.
    pub fn process(&mut self, target: &Gesture, out: &mut [f32]) {
        let k = 1.0 - (-1.0 / (SMOOTH * RATE)).exp();
        let spec = self.spec;
        self.loss.tune(spec.bright);
        let lag = self.loss.delay() as f32;
        let max = self.far.max();
        if target.bow_force > 0.0 {
            self.plucked = false;
        }
        let fade = (-1.0 / (PLUCK_FADE * RATE)).exp();
        let (mut slip_sum, mut stuck) = (0.0, 0usize);
        for y in out.iter_mut() {
            let mut sum = 0.0;
            for _ in 0..OVERSAMPLE {
                let n = &mut self.now;
                n.pitch_hz += k * (target.pitch_hz - n.pitch_hz);
                n.bow_speed += k * (target.bow_speed - n.bow_speed);
                n.bow_force += k * (target.bow_force - n.bow_force);
                n.vibrato_cents += k * (target.vibrato_cents - n.vibrato_cents);
                n.vibrato_hz = target.vibrato_hz;
                n.touch.position += k * (target.touch.position - n.touch.position);
                n.touch.pressure += k * (target.touch.pressure - n.touch.pressure);
                if !self.plucked {
                    self.contact += k * (target.bow_position - self.contact);
                }

                self.phase += n.vibrato_hz / RATE;
                self.phase -= self.phase.floor();
                let cents = n.vibrato_cents * (std::f32::consts::TAU * self.phase).sin();
                let hz = n.pitch_hz * (cents / 1200.0).exp2();
                let period = (RATE / hz).min(max);

                // The loop's whole delay is one period: the bridge filter's `lag` comes off the
                // bridge side, or off the nut side when the bow is too close to the bridge.
                let beta = self.contact.clamp(0.02, 0.5);
                let to_bridge = (beta * period - lag).max(1.0);
                let nut_side = (period - to_bridge - lag).max(3.0);
                let place = touch_place(n.touch.position, beta);
                let share = (place - beta) / (1.0 - beta);
                let near = (0.5 * share * nut_side).max(1.0);
                let far = (nut_side - 2.0 * near).max(1.0);

                // The nut side, through the touching finger.
                let from_nut = self.near_back.read(near);
                let (onward, back) = touch_junction(
                    self.near_out.read(near),
                    -0.999 * self.far.read(far),
                    touch_share(n.touch.pressure),
                );
                self.far.write(onward);
                self.near_back.write(back);

                let from_bridge = -self.loss.step(self.bridge.read(to_bridge), spec.loss);

                let rosin = spec.rosin.softened(self.heat.soft);
                let force = n.bow_force.max(0.0);
                let c = junction(n.bow_speed, from_nut + from_bridge, force, spec.z, &rosin);
                if spec.heat_gain > 0.0 {
                    self.heat
                        .step(c.force * c.slip, spec.heat_gain, spec.heat_cool);
                }
                // The plucking finger lets go: a step in the string's speed sent both ways.
                let mut delta = c.delta;
                if self.pluck_t < 10.0 * PLUCK_FADE * RATE {
                    let rise = pluck_rise(self.pluck_t, self.pluck_len);
                    delta += self.pluck_amp * rise * self.pluck_env;
                    self.pluck_env *= fade;
                    self.pluck_t += 1.0;
                }
                self.near_out.write(from_bridge + delta);
                self.bridge.write(from_nut + delta);

                // Hair noise: white noise, high-passed, as loud as the slipping (and a little
                // with the bow's own speed: hairs rub while the string sticks too), with the
                // weight, and louder nearer the bridge, where less string lies between.
                let hiss = white(&mut self.noise) - self.hp;
                self.hp += 0.1 * hiss;
                let rub = c.slip + 0.25 * n.bow_speed.abs();
                let near = (0.12 / beta).sqrt();
                sum += from_bridge + spec.hair_noise * hiss * rub * force.sqrt() * near;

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

    #[test]
    fn loss_kernel_is_symmetric_unit_gain_and_as_dull_as_the_one_pole() {
        for bright in [1.0, 0.9, 0.75, 0.5, 0.3, 0.2] {
            let (taps, half) = loss_kernel(bright);
            let dc: f32 = taps[0] + 2.0 * taps[1..=half].iter().sum::<f32>();
            assert!((dc - 1.0).abs() < 1e-5, "{bright}: {dc}");
            // Spread (variance) in samples², against the one-pole's a / (1 − a)².
            let var: f32 = (1..=half).map(|k| 2.0 * (k * k) as f32 * taps[k]).sum();
            let a = 1.0 - bright;
            let want = a / ((1.0 - a) * (1.0 - a));
            assert!(
                (var - want).abs() <= 0.05 * want + 1e-6,
                "{bright}: {var} vs {want}"
            );
        }
    }

    #[test]
    fn linear_loss_delays_by_half_its_length() {
        let mut l = LinearLoss::default();
        l.tune(0.3);
        let d = l.delay();
        let mut out = [0.0; 40];
        for (i, y) in out.iter_mut().enumerate() {
            *y = l.step(if i == 0 { 1.0 } else { 0.0 }, 1.0);
        }
        let peak = (0..40).max_by(|&i, &j| out[i].total_cmp(&out[j])).unwrap();
        assert_eq!(peak, d);
        assert!((out[d - 1] - out[d + 1]).abs() < 1e-7);
    }

    #[test]
    fn touch_passes_reflects_or_absorbs() {
        assert_eq!(touch_junction(1.0, 0.0, 0.0), (1.0, 0.0));
        // A full stop reflects, upside down.
        assert_eq!(touch_junction(1.0, 0.0, 1.0), (0.0, -1.0));
        // Half: half through, half back, half the energy gone.
        let (on, back) = touch_junction(1.0, 0.0, 0.5);
        assert!((on * on + back * back - 0.5).abs() < 1e-6);
    }

    #[test]
    fn touch_between_bow_and_bridge_mirrors() {
        assert_eq!(touch_place(0.5, 0.12), 0.5);
        assert!((touch_place(0.25, 0.12) - 0.25).abs() < 1e-6);
        assert!((touch_place(0.1, 0.12) - 0.9).abs() < 1e-6);
    }

    #[test]
    fn pluck_rises_smoothly() {
        assert_eq!(pluck_rise(0.0, 10.0), 0.0);
        assert!((pluck_rise(5.0, 10.0) - 0.5).abs() < 1e-6);
        assert_eq!(pluck_rise(20.0, 10.0), 1.0);
    }
}
