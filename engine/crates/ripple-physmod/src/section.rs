//! A string section: one part in, a section out. A section is N individually modelled players,
//! never copies of one voice: identical copies phase-lock into one loud, comb-filtered
//! instrument. Each player follows the section leader's [`Gesture`] with small deviations of its
//! own that stay fixed for that player (tuning, timing, vibrato, bow force and speed, its own
//! body), plus slow drift, and sits in its own seat (pan, distance, a short pre-delay). A simple
//! shared early reflection puts them in one room.
//!
//! The ensemble ideas follow the chorus-effect literature (the spread of tuning and timing in real
//! sections, Ternström's choir measurements and Meyer's "Acoustics and the Performance of Music")
//! and distance cues from Smith's Physical Audio Signal Processing (air absorption, propagation
//! delay); the numbers are placeholders by ear.

use crate::body::{Body, Mode, VIOLIN};
use crate::bowed::{Bowed, Gesture, StringSpec};
use crate::{BLOCK, SAMPLE_RATE};

/// A small deterministic random source (SplitMix64), seeded per player so a section always
/// sounds the same from the same seed.
#[derive(Debug, Clone, Copy)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform in [−1, 1).
    pub fn signed(&mut self) -> f32 {
        2.0 * self.unit() - 1.0
    }

    /// Roughly normal with standard deviation 1 (the sum of four uniforms), bounded to ±3.5.
    pub fn bell(&mut self) -> f32 {
        let s: f32 = (0..4).map(|_| self.unit()).sum();
        (s - 2.0) * 3f32.sqrt()
    }
}

/// Constant-power pan: −1 hard left, 0 centre, 1 hard right. Returns `(left, right)` gains.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (a.cos(), a.sin())
}

/// What a seat `distance` metres away does to a player: level (1 at 2 m, falling as 1/√r: the
/// direct sound falls as 1/r but the room's share of it hardly does), a
/// one-pole lowpass coefficient (the highs fade with distance as the direct sound weakens
/// against the absorbed, scattered sound), and the pre-delay in samples (sound at 343 m/s).
pub fn seat(distance: f32) -> (f32, f32, f32) {
    let d = distance.max(0.5);
    let gain = (2.0 / d).sqrt().min(2.0);
    let cutoff = 20_000.0 / (1.0 + d / 4.0);
    let lp = 1.0 - (-std::f32::consts::TAU * cutoff / SAMPLE_RATE).exp();
    let delay = d / 343.0 * SAMPLE_RATE;
    (gain, lp, delay)
}

/// One step of a slow drift: a value wanders smoothly in about −1 to 1, picking a new place to
/// head for about every `hold` seconds and gliding there over about `glide` seconds. Called once
/// per control step of `dt` seconds; `pick` and `place` are fresh uniforms (0..1, −1..1).
pub fn drift(x: &mut f32, target: &mut f32, pick: f32, place: f32, hold: f32, glide: f32, dt: f32) {
    if pick < dt / hold {
        *target = place;
    }
    *x += (1.0 - (-dt / glide).exp()) * (*target - *x);
}

/// A DC blocker: a one-pole high-pass, `y = x − x₁ + r·y₁`. The bowed string's bridge signal
/// carries a slow offset that follows the bow's speed and flips at each bow change; one player
/// hides it under their tone, but it adds up in step across a whole section (the tone does not)
/// into a thump at every bow change, so the section takes it out.
#[derive(Debug, Clone, Copy, Default)]
pub struct DcBlock {
    x1: f32,
    y1: f32,
}

impl DcBlock {
    /// The pole for a corner of `hz`.
    pub fn pole(hz: f32) -> f32 {
        1.0 - std::f32::consts::TAU * hz / SAMPLE_RATE
    }

    pub fn step(&mut self, x: f32, r: f32) -> f32 {
        let y = x - self.x1 + r * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Which instrument the section plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Violin,
    Viola,
    Cello,
}

impl Kind {
    /// The string: heavier strings for the lower instruments (impedance √(tension · mass per
    /// length): viola about 70 N on 1.2 g/m, cello about 180 N on 1.6 g/m), so they need more
    /// bow force for the same tone.
    pub fn string(self) -> StringSpec {
        let v = StringSpec::violin();
        match self {
            Kind::Violin => v,
            Kind::Viola => StringSpec {
                z: 0.29,
                bright: 0.7,
                ..v
            },
            Kind::Cello => StringSpec {
                z: 0.55,
                loss: 0.975,
                bright: 0.65,
                ..v
            },
        }
    }

    /// The lowest note, Hz (with a little room under the open bottom string).
    pub fn lowest_hz(self) -> f32 {
        match self {
            Kind::Violin => 190.0,
            Kind::Viola => 125.0,
            Kind::Cello => 62.0,
        }
    }

    /// How much smaller the body's low (air and main wood) modes are than the violin's: a viola
    /// body's air mode sits near 230 Hz, a cello's near 100 Hz.
    pub fn body_scale(self) -> f32 {
        match self {
            Kind::Violin => 1.0,
            Kind::Viola => 0.82,
            Kind::Cello => 0.38,
        }
    }

    /// A good starting bow force for a clean tone at 0.2 m/s near β = 0.12, N (the Schelleng
    /// window scales with the string's impedance).
    pub fn force(self) -> f32 {
        0.4 * self.string().z / StringSpec::violin().z
    }
}

/// The violin's body scaled down for a larger instrument: modes below 800 Hz by `scale`, the
/// bridge hill above by √scale (it moves less than the plate modes), ringing a little longer.
pub fn scaled_body(scale: f32) -> [Mode; VIOLIN.len()] {
    let mut m = VIOLIN;
    for mode in &mut m {
        let s = if mode.hz < 800.0 { scale } else { scale.sqrt() };
        mode.hz *= s;
        mode.t60 /= scale.sqrt();
    }
    m
}

/// The same modes, each moved a few percent: no two instruments in a section are the same box.
pub fn body_variant(modes: &[Mode; VIOLIN.len()], rng: &mut Rng) -> [Mode; VIOLIN.len()] {
    let mut m = *modes;
    for mode in &mut m {
        mode.hz *= 1.0 + 0.03 * rng.signed();
        mode.t60 *= 1.0 + 0.12 * rng.signed();
        mode.gain *= 1.0 + 0.15 * rng.signed();
    }
    m
}

/// Where a section sits: pan centre and spread, and nearest and farthest desks, metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seating {
    pub pan: f32,
    pub width: f32,
    pub near: f32,
    pub far: f32,
}

impl Seating {
    /// First violins, on the conductor's left.
    pub fn violins() -> Self {
        Self {
            pan: -0.5,
            width: 0.5,
            near: 2.5,
            far: 9.0,
        }
    }

    /// Violas, centre right.
    pub fn violas() -> Self {
        Self {
            pan: 0.25,
            width: 0.35,
            near: 3.0,
            far: 8.0,
        }
    }

    /// Cellos, on the right.
    pub fn cellos() -> Self {
        Self {
            pan: 0.55,
            width: 0.35,
            near: 3.0,
            far: 7.5,
        }
    }

    /// Centre, for a solo or a test.
    pub fn centre() -> Self {
        Self {
            pan: 0.0,
            width: 0.4,
            near: 2.5,
            far: 8.0,
        }
    }
}

/// The leader's gestures kept, one per block: the most a player can lag, in blocks (85 ms).
const HISTORY: usize = 32;
/// Pre-delay line per player, samples (a power of two, 42 ms: 14 m at most).
const PRE: usize = 2048;
/// The shared early reflection's line, samples (85 ms).
const ER: usize = 4096;
/// Players control their strings this many times a block (vibrato and drift move smoothly).
const STEPS: usize = 4;
/// Early reflection taps: (ms, gain) to the left, then to the right.
const TAPS_L: [(f32, f32); 3] = [(12.1, 0.30), (27.3, 0.20), (41.9, 0.14)];
const TAPS_R: [(f32, f32); 3] = [(14.7, 0.30), (23.5, 0.20), (46.3, 0.13)];

/// One player: their own string, body, habits and seat.
struct Player {
    string: Bowed,
    body: Body,
    rng: Rng,
    /// How many blocks behind the leader they play (onsets and bow changes).
    lag: usize,
    cents: f32,
    vib_rate: f32,
    vib_depth: f32,
    vib_phase: f32,
    force: f32,
    speed: f32,
    position: f32,
    /// Slow drift of tuning, force and speed, and where each is heading.
    drift: [f32; 3],
    heading: [f32; 3],
    // The seat.
    left: f32,
    right: f32,
    lp: f32,
    lp_y: f32,
    pre: [f32; PRE],
    pre_pos: usize,
    pre_delay: usize,
}

impl Player {
    fn new(kind: Kind, seating: &Seating, index: usize, count: usize, seed: u64) -> Self {
        let mut rng = Rng::new(seed ^ (index as u64 + 1).wrapping_mul(0xA24B_AED4_963E_E407));
        let leader = index == 0;
        let base = scaled_body(kind.body_scale());
        let modes = if leader {
            base
        } else {
            body_variant(&base, &mut rng)
        };
        let mut string = Bowed::new(kind.string(), kind.lowest_hz() * 0.95);
        // Each Bowed seeds its hair noise the same; run them a different while in silence so no
        // two players hiss in step.
        let mut scratch = [0.0f32; BLOCK];
        let silent = Gesture {
            bow_speed: 0.0,
            bow_force: 0.0,
            ..Default::default()
        };
        for _ in 0..1 + (rng.next_u64() % 48) as usize {
            string.process(&silent, &mut scratch);
        }
        string.clear();

        // Desks of two, front to back; the two at a desk sit side by side.
        let desks = count.div_ceil(2).max(1);
        let desk = index / 2;
        let back = if desks > 1 {
            desk as f32 / (desks - 1) as f32
        } else {
            0.0
        };
        let side = if index.is_multiple_of(2) { -0.5 } else { 0.5 };
        let pan = seating.pan + seating.width * (0.35 * side + 0.25 * rng.signed());
        let distance = seating.near + (seating.far - seating.near) * back + 0.4 * rng.signed();
        let (gain, lp, delay) = seat(distance);
        let (l, r) = pan_gains(pan);
        let norm = 1.0 / (count as f32).sqrt();

        let block_ms = BLOCK as f32 / SAMPLE_RATE * 1000.0;
        let lag_ms = if leader { 0.0 } else { 4.0 + 30.0 * rng.unit() };
        let dev = |rng: &mut Rng, amount: f32| {
            if leader {
                1.0
            } else {
                1.0 + amount * rng.signed()
            }
        };
        Self {
            string,
            body: Body::modal(&modes, 0.15),
            lag: ((lag_ms / block_ms).round() as usize).min(HISTORY - 1),
            cents: if leader {
                0.0
            } else {
                (2.5 * rng.bell()).clamp(-6.0, 6.0)
            },
            vib_rate: dev(&mut rng, 0.08),
            vib_depth: dev(&mut rng, 0.3),
            vib_phase: rng.unit(),
            force: dev(&mut rng, 0.15),
            speed: dev(&mut rng, 0.1),
            position: dev(&mut rng, 0.1),
            drift: [0.0; 3],
            heading: [0.0; 3],
            left: l * gain * norm,
            right: r * gain * norm,
            lp,
            lp_y: 0.0,
            pre: [0.0; PRE],
            pre_pos: 0,
            pre_delay: (delay.round() as usize).clamp(1, PRE - 1),
            rng,
        }
    }

    /// This player's version of the leader's gesture `g`, `dt` seconds on.
    fn follow(&mut self, g: &Gesture, dt: f32) -> Gesture {
        for i in 0..3 {
            let (pick, place) = (self.rng.unit(), self.rng.signed());
            drift(
                &mut self.drift[i],
                &mut self.heading[i],
                pick,
                place,
                1.5,
                0.8,
                dt,
            );
        }
        self.vib_phase += g.vibrato_hz * self.vib_rate * dt;
        self.vib_phase -= self.vib_phase.floor();
        let vib = g.vibrato_cents * self.vib_depth * (std::f32::consts::TAU * self.vib_phase).sin();
        let cents = self.cents + 1.5 * self.drift[0] + vib;
        Gesture {
            pitch_hz: g.pitch_hz * (cents / 1200.0).exp2(),
            bow_speed: g.bow_speed * self.speed * (1.0 + 0.05 * self.drift[2]),
            bow_force: g.bow_force * self.force * (1.0 + 0.08 * self.drift[1]),
            bow_position: g.bow_position * self.position,
            vibrato_hz: g.vibrato_hz,
            // The vibrato is in the pitch above, with this player's own rate and phase.
            vibrato_cents: 0.0,
            ..*g
        }
    }
}

/// A section of one instrument. Made on the control side; [`Section::process`] never allocates.
pub struct Section {
    pub kind: Kind,
    players: Vec<Player>,
    history: [Gesture; HISTORY],
    now: usize,
    mono: [f32; BLOCK],
    bus: [f32; BLOCK],
    er: Vec<f32>,
    er_pos: usize,
    er_lp: f32,
    taps_l: [(usize, f32); 3],
    taps_r: [(usize, f32); 3],
    /// Two DC blockers in a row on each side (left, left, right, right).
    dc: [DcBlock; 4],
}

impl Section {
    /// `count` players (at least one; the first leads and plays the part as written).
    pub fn new(kind: Kind, count: usize, seating: Seating, seed: u64) -> Self {
        let count = count.max(1);
        let ms = |t: f32| (t * SAMPLE_RATE / 1000.0) as usize;
        let taps = |t: [(f32, f32); 3]| t.map(|(m, g)| (ms(m), g));
        Self {
            kind,
            players: (0..count)
                .map(|i| Player::new(kind, &seating, i, count, seed))
                .collect(),
            history: [Gesture::default(); HISTORY],
            now: 0,
            mono: [0.0; BLOCK],
            bus: [0.0; BLOCK],
            er: vec![0.0; ER],
            er_pos: 0,
            er_lp: 0.0,
            taps_l: taps(TAPS_L),
            taps_r: taps(TAPS_R),
            dc: [DcBlock::default(); 4],
        }
    }

    pub fn players(&self) -> usize {
        self.players.len()
    }

    /// One block (at most [`BLOCK`] samples) of the leader's gesture `g`, written (not added)
    /// into `left` and `right`.
    pub fn process(&mut self, g: &Gesture, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len()).min(BLOCK);
        let (left, right) = (&mut left[..n], &mut right[..n]);
        left.fill(0.0);
        right.fill(0.0);
        self.now = (self.now + 1) % HISTORY;
        self.history[self.now] = *g;
        let bus = &mut self.bus[..n];
        bus.fill(0.0);
        let step = n.div_ceil(STEPS).max(1);
        let dt = step as f32 / SAMPLE_RATE;

        for p in &mut self.players {
            let lead = self.history[(self.now + HISTORY - p.lag) % HISTORY];
            let mono = &mut self.mono[..n];
            for chunk in mono.chunks_mut(step) {
                let mine = p.follow(&lead, dt);
                p.string.process(&mine, chunk);
            }
            p.body.process(mono);
            for (i, &x) in mono.iter().enumerate() {
                p.lp_y += p.lp * (x - p.lp_y);
                p.pre_pos = (p.pre_pos + 1) & (PRE - 1);
                p.pre[p.pre_pos] = p.lp_y;
                let y = p.pre[(p.pre_pos + PRE - p.pre_delay) & (PRE - 1)];
                left[i] += p.left * y;
                right[i] += p.right * y;
                bus[i] += (p.left + p.right) * 0.5 * y;
            }
        }

        // The shared early reflection: everyone into one line, dulled by the walls, tapped a
        // little differently on each side.
        for i in 0..n {
            self.er_lp += 0.35 * (bus[i] - self.er_lp);
            self.er_pos = (self.er_pos + 1) & (ER - 1);
            self.er[self.er_pos] = self.er_lp;
            let tap = |d: usize| self.er[(self.er_pos + ER - d) & (ER - 1)];
            left[i] += self.taps_l.iter().map(|&(d, g)| g * tap(d)).sum::<f32>();
            right[i] += self.taps_r.iter().map(|&(d, g)| g * tap(d)).sum::<f32>();
        }
        let r = DcBlock::pole(25.0);
        let [a, b, c, d] = &mut self.dc;
        for (l, rr) in left.iter_mut().zip(right.iter_mut()) {
            *l = b.step(a.step(*l, r), r);
            *rr = d.step(c.step(*rr, r), r);
        }
    }

    /// Renders `seconds` with the leader's gesture `at(time)` read once a block. For tests and
    /// examples: it allocates its output.
    pub fn render(&mut self, seconds: f32, at: impl Fn(f32) -> Gesture) -> (Vec<f32>, Vec<f32>) {
        let n = (seconds * SAMPLE_RATE) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        for (i, (bl, br)) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)).enumerate() {
            let t = (i * BLOCK) as f32 / SAMPLE_RATE;
            self.process(&at(t), bl, br);
        }
        (l, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_numbers() {
        let (mut a, mut b) = (Rng::new(3), Rng::new(3));
        for _ in 0..10 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut c = Rng::new(4);
        let u: Vec<f32> = (0..1000).map(|_| c.unit()).collect();
        assert!(u.iter().all(|x| (0.0..1.0).contains(x)));
        let mean = u.iter().sum::<f32>() / 1000.0;
        assert!((mean - 0.5).abs() < 0.05);
    }

    #[test]
    fn pan_keeps_power() {
        for p in [-1.0, -0.3, 0.0, 0.7, 1.0] {
            let (l, r) = pan_gains(p);
            assert!((l * l + r * r - 1.0).abs() < 1e-5);
        }
        assert!(pan_gains(-1.0).1.abs() < 1e-6);
    }

    #[test]
    fn farther_is_quieter_duller_later() {
        let (g1, lp1, d1) = seat(2.0);
        let (g2, lp2, d2) = seat(10.0);
        assert!((g1 - 1.0).abs() < 1e-6 && g2 < g1);
        assert!(lp2 < lp1);
        assert!((d2 - d1 - 8.0 / 343.0 * SAMPLE_RATE).abs() < 1.0);
    }

    #[test]
    fn drift_stays_bounded_and_moves() {
        let mut rng = Rng::new(9);
        let (mut x, mut t) = (0.0, 0.0);
        let mut moved = 0.0f32;
        for _ in 0..100_000 {
            drift(&mut x, &mut t, rng.unit(), rng.signed(), 1.5, 0.8, 0.001);
            assert!(x.abs() <= 1.0);
            moved = moved.max(x.abs());
        }
        assert!(moved > 0.3);
    }

    #[test]
    fn dc_blocker_removes_offset_keeps_tone() {
        let mut d = DcBlock::default();
        let r = DcBlock::pole(25.0);
        let (mut last, mut peak) = (0.0f32, 0.0f32);
        for i in 0..48_000 {
            let tone = (std::f32::consts::TAU * 440.0 * i as f32 / SAMPLE_RATE).sin();
            last = d.step(1.0 + tone, r);
            if i > 40_000 {
                peak = peak.max(last.abs());
            }
        }
        assert!((peak - 1.0).abs() < 0.05, "{peak} {last}");
    }

    #[test]
    fn bigger_bodies_ring_lower() {
        let cello = scaled_body(Kind::Cello.body_scale());
        assert!(cello[0].hz < 110.0 && cello[0].hz > 95.0);
        assert!(cello.iter().all(|m| m.hz > 0.0 && m.t60 > 0.0));
    }
}
