//! How a wind player starts, joins and ends notes, and breathes between phrases.
//!
//! What a real player does at a note's start (Fletcher & Rossing, The Physics of Musical
//! Instruments, ch. 15 and 16; Scavone, "An acoustic analysis of single-reed woodwind
//! instruments", and his and Hirschberg's work on tonguing transients; Verge, Fabre and
//! Hirschberg on the flue's attack transient; Krautgartner's and Li's studies of tonguing):
//!
//! - **Tongued** ("t" hard, "d" soft): the tongue rests on the reed (or behind the lips for the
//!   flute) while the lungs build the mouth pressure behind it, usually a little above what the
//!   note will need. The tongue comes off in about a millisecond ("t") or a few ("d"): a brief
//!   broadband puff of air, then turbulent air while the reed or jet is still finding its
//!   oscillation, which grows over 20 to 100 ms. The extra pressure relaxes as the note settles.
//! - **Breath** ("h"): no tongue. The breath itself rises, air is heard first, and the tone
//!   grows out of it more slowly, usually starting a little flat.
//! - **Slurred**: the fingers change, not the breath. The old standing wave meets the new bore
//!   for a moment: a small dip and a little air, not a new attack.
//! - **Release**: the breath falls away over 50 to 150 ms; the pitch droops a few cents with it,
//!   and the air goes on a little after the tone has stopped. Between tongued notes in one
//!   breath, the tongue simply stops the reed and the pressure is held behind it.
//! - **Breathing**: between phrases, an inhale through the mouth (200 to 500 ms of soft,
//!   band-limited noise) before the tongue sets for the next note.
//!
//! Every one of those differs a little each time. [`Line`] is the score side: given the written
//! notes and a seed it says, at any time, what the breath, the tongue and the pitch are doing
//! (a pure function of time, so it sits inside the renders' `Fn(f32)`). The instruments take the
//! tongue's position as a target and move it themselves sample by sample ([`Tongue`]), so its
//! puff and the air after it are injected into the reed's or the jet's loop, where the bore
//! shapes them. [`Inhale`] is the inhale's sound, added dry at a low level.

use crate::human::{mix, smooth};
use crate::section::Rng;
use crate::SAMPLE_RATE;
use std::f32::consts::{PI, TAU};

/// How a note starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Articulation {
    /// Tongued, hard: "t".
    Hard,
    /// Tongued, soft: "d".
    Soft,
    /// A breath attack, no tongue: "h".
    Breath,
    /// Slurred from the note before: the fingers change, the breath carries on.
    Slur,
}

impl Articulation {
    pub fn tongued(self) -> bool {
        matches!(self, Self::Hard | Self::Soft)
    }
}

/// One note's attack as the player makes it this time: fixed by the articulation and a key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Attack {
    pub art: Articulation,
    /// How long the tongue holds the air before the note when starting from silence, s.
    pub build: f32,
    /// The mouth pressure behind the tongue, a share above the written level (below it for a
    /// soft "d", which then grows into the note), and how fast the difference goes after the
    /// release, s.
    pub overshoot: f32,
    pub settle: f32,
    /// How fast the breath arrives on a breath attack (or the dip lasts on a slur), s.
    pub rise: f32,
    /// How sharply the tongue comes off, 0 (a soft "d") to 1 (a hard "t"): the instruments turn
    /// it into the release's speed and the size of its puff.
    pub hardness: f32,
    /// Where the pitch starts, cents, and how fast it comes to the note, s.
    pub scoop: f32,
    pub scoop_tau: f32,
    /// A slur's dip in the breath, a share.
    pub dip: f32,
}

/// The range `(lo, hi)` at `x` (0 to 1).
fn lerp((lo, hi): (f32, f32), x: f32) -> f32 {
    lo + (hi - lo) * x
}

impl Attack {
    pub fn new(art: Articulation, key: u64) -> Self {
        let mut r = Rng::new(mix(key ^ 0xA77A_C4ED));
        let mut u = || r.unit();
        let (overshoot, hardness, scoop, rise) = match art {
            Articulation::Hard => ((0.05, 0.22), (0.7, 1.0), (-8.0, -2.0), (0.004, 0.008)),
            Articulation::Soft => ((-0.15, 0.0), (0.15, 0.45), (-6.0, -1.0), (0.008, 0.016)),
            Articulation::Breath => ((0.0, 0.0), (0.0, 0.0), (-24.0, -8.0), (0.04, 0.1)),
            Articulation::Slur => ((0.0, 0.0), (0.0, 0.0), (-6.0, 4.0), (0.012, 0.03)),
        };
        Self {
            art,
            build: lerp((0.06, 0.14), u()),
            overshoot: lerp(overshoot, u()),
            settle: lerp((0.025, 0.07), u()),
            rise: lerp(rise, u()),
            hardness: lerp(hardness, u()),
            scoop: lerp(scoop, u()),
            scoop_tau: lerp((0.012, 0.035), u()),
            dip: lerp((0.04, 0.12), u()),
        }
    }
}

/// How a breath ends: the time constant of the breath's fall, s, how long before the written
/// end it starts, s, and how far the pitch droops with it, cents.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Release {
    pub tau: f32,
    pub early: f32,
    pub droop: f32,
}

impl Release {
    pub fn new(key: u64) -> Self {
        let mut r = Rng::new(mix(key ^ 0x0E1E_A5E5));
        Self {
            tau: lerp((0.045, 0.13), r.unit()),
            early: lerp((0.04, 0.12), r.unit()),
            droop: lerp((-12.0, -3.0), r.unit()),
        }
    }

    /// The breath's share `s` after the fall starts: an exponential, faded smoothly to nothing
    /// by five time constants so it ends.
    pub fn fall(&self, s: f32) -> f32 {
        if s <= 0.0 {
            1.0
        } else {
            (-s / self.tau).exp() * (1.0 - smooth(s / (5.0 * self.tau)))
        }
    }
}

/// What the mouth does apart from the breath's level, read once a block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mouth {
    /// The tongue: 1 on the reed (or stopping the air), 0 off. A target: the instrument moves
    /// the tongue towards it at a speed set by `hardness`.
    pub tongue: f32,
    /// How sharply the tongue comes off, 0 to 1 (see [`Attack::hardness`]).
    pub hardness: f32,
    /// The inhale's level, 0 to 1.
    pub inhale: f32,
}

impl Default for Mouth {
    fn default() -> Self {
        Self {
            tongue: 0.0,
            hardness: 0.5,
            inhale: 0.0,
        }
    }
}

/// A written note for a [`Line`]: when it starts and how long it is, s, its level (the breath,
/// as the instrument takes it), and how it starts. Pitch is the caller's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Written {
    pub start: f32,
    pub len: f32,
    pub level: f32,
    pub art: Articulation,
}

/// The breath at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blow {
    /// The breath (the written level with the attack and release on it).
    pub pressure: f32,
    /// Pitch offset, cents: the attack's scoop and the release's droop.
    pub cents: f32,
    pub mouth: Mouth,
    /// The note being fingered (its pitch should sound), if any yet.
    pub note: Option<usize>,
}

/// A rest at least this long, s, is a breath: the player lets the air go and breathes in.
/// Shorter, they hold it behind the tongue.
pub const BREATH_GAP: f32 = 0.25;
/// The tongue's stop between notes in one breath, s, at most this share of the note before.
pub const STOP: (f32, f32) = (0.025, 0.05);
pub const STOP_SHARE: f32 = 0.3;

/// A written line as one player breathes it. Holds the notes by reference; [`Line::at`] is a
/// pure function of time.
#[derive(Debug, Clone, Copy)]
pub struct Line<'a> {
    pub notes: &'a [Written],
    pub seed: u64,
}

impl<'a> Line<'a> {
    pub fn new(notes: &'a [Written], seed: u64) -> Self {
        Self { notes, seed }
    }

    fn key(&self, i: usize, what: u64) -> u64 {
        mix(self.seed ^ mix((i as u64) << 4 | what))
    }

    pub fn attack(&self, i: usize) -> Attack {
        Attack::new(self.notes[i].art, self.key(i, 1))
    }

    pub fn release(&self, i: usize) -> Release {
        Release::new(self.key(i, 2))
    }

    /// Whether note `i` ends a breath: it is the last, or a rest of [`BREATH_GAP`] follows.
    pub fn ends_breath(&self, i: usize) -> bool {
        match self.notes.get(i + 1) {
            None => true,
            Some(n) => n.start - (self.notes[i].start + self.notes[i].len) >= BREATH_GAP,
        }
    }

    /// How long the tongue stops the air before note `j`, s (0 for an untongued note).
    fn stop(&self, j: usize) -> f32 {
        let a = self.attack(j);
        if !a.art.tongued() {
            return 0.0;
        }
        if j == 0 || self.ends_breath(j - 1) {
            return a.build;
        }
        let prev = &self.notes[j - 1];
        let mut r = Rng::new(self.key(j, 3));
        lerp(STOP, r.unit()).min(STOP_SHARE * prev.len)
    }

    /// The inhale before note `j` (which starts a breath): `(start, length)`, s, or `None` when
    /// there is no room for one.
    fn inhale_window(&self, j: usize) -> Option<(f32, f32)> {
        let n = &self.notes[j];
        let mut r = Rng::new(self.key(j, 4));
        let len = lerp((0.2, 0.5), r.unit());
        let hold = lerp((0.03, 0.1), r.unit());
        let end = n.start - self.stop(j).max(0.02) - hold;
        // After the last breath's tail has gone.
        let free = if j == 0 {
            0.0
        } else {
            let p = &self.notes[j - 1];
            let rel = self.release(j - 1);
            p.start + p.len - rel.early + 3.0 * rel.tau
        };
        let len = len.min(end - free);
        (len >= 0.15).then_some((end - len, len))
    }

    /// The breath through note `i` alone at `t` (s from the line's start), before it hands on
    /// to the next note: its attack, its level, and its release if it ends a breath.
    fn sustain(&self, i: usize, t: f32) -> (f32, f32) {
        let n = &self.notes[i];
        let a = self.attack(i);
        let local = t - n.start;
        let shape = match a.art {
            Articulation::Hard | Articulation::Soft => {
                1.0 + a.overshoot * (-local.max(0.0) / a.settle).exp()
            }
            Articulation::Breath => {
                let x = (local / a.rise).clamp(0.0, 1.0);
                (1.0 - (-4.0 * x).exp()) / (1.0 - (-4.0f32).exp())
            }
            Articulation::Slur => {
                let x = (local / a.rise).clamp(0.0, 1.0);
                1.0 - a.dip * (PI * x).sin()
            }
        };
        // A slur glides from the last note's level over its dip.
        let level = if a.art == Articulation::Slur && i > 0 {
            let prev = self.notes[i - 1].level;
            prev + (n.level - prev) * smooth(local / a.rise.max(1e-3))
        } else {
            n.level
        };
        let mut cents = a.scoop * (-local.max(0.0) / a.scoop_tau).exp();
        let mut p = level * shape;
        if self.ends_breath(i) {
            let r = self.release(i);
            let s = t - (n.start + n.len - r.early);
            p *= r.fall(s);
            if s > 0.0 {
                cents += r.droop * (1.0 - (-s / r.tau).exp());
            }
        }
        (p, cents)
    }

    /// What the player is doing at `t`, s from the line's start.
    pub fn at(&self, t: f32) -> Blow {
        let notes = self.notes;
        let i = notes.iter().rposition(|n| n.start <= t);
        let j = i.map_or(0, |i| i + 1);
        let mut b = Blow {
            pressure: 0.0,
            cents: 0.0,
            mouth: Mouth::default(),
            note: i,
        };
        if let Some(i) = i {
            (b.pressure, b.cents) = self.sustain(i, t);
            b.mouth.hardness = self.attack(i).hardness;
        }
        let Some(next) = notes.get(j) else {
            return b;
        };
        let a = self.attack(j);
        let starts_breath = j == 0 || self.ends_breath(j - 1);
        // The tongue sets on the reed and the pressure builds behind it; the fingers are
        // already on the next note.
        let stop = self.stop(j);
        let from = next.start - stop;
        if a.art.tongued() && t >= from {
            let x = smooth((t - from) / stop.max(1e-3));
            let goal = next.level * (1.0 + a.overshoot);
            let held = if starts_breath { 0.0 } else { b.pressure };
            b.pressure = held + (goal - held) * x;
            b.mouth.tongue = 1.0;
            b.mouth.hardness = a.hardness;
            b.cents = a.scoop;
            b.note = Some(j);
        }
        if starts_breath {
            if let Some((s, len)) = self.inhale_window(j) {
                let u = (t - s) / len;
                if (0.0..1.0).contains(&u) {
                    // Swells, and is cut off a little more quickly than it starts.
                    let mut r = Rng::new(self.key(j, 5));
                    let level = lerp((0.5, 1.0), r.unit());
                    b.mouth.inhale = level * (PI * u.powf(1.3)).sin().powf(0.8);
                }
            }
        }
        b
    }
}

/// A white noise source (xorshift32): deterministic from its seed, never allocates.
#[derive(Debug, Clone, Copy)]
pub struct Noise(u32);

impl Noise {
    pub fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }

    /// Uniform in [−1, 1].
    pub fn white(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// How long the tongue takes to come off, s, from soft (`hardness` 0) to hard (1), and to go on.
pub const TONGUE_OFF: (f32, f32) = (0.012, 0.001);
pub const TONGUE_ON: f32 = 0.004;
/// How long the puff of the tongue's release lasts, s (hard to soft), and the air after it.
pub const PUFF: (f32, f32) = (0.006, 0.0025);
pub const AIR: f32 = 0.035;

/// The tongue inside an instrument, moved sample by sample: its position, the puff when it comes
/// off, and the turbulent air that follows while the oscillation finds itself.
#[derive(Debug, Clone, Copy)]
pub struct Tongue {
    /// 1 on the reed, 0 off.
    pub pos: f32,
    /// The release's puff, 1 at release, decaying in a few ms.
    pub puff: f32,
    /// The air after the release (or a slur's fingering), decaying over [`AIR`].
    pub air: f32,
    /// How hard the last release was.
    pub hardness: f32,
    k_off: f32,
    k_on: f32,
    k_puff: f32,
    k_air: f32,
}

impl Tongue {
    /// A tongue resting on the reed.
    pub fn new() -> Self {
        Self {
            pos: 1.0,
            puff: 0.0,
            air: 0.0,
            hardness: 0.5,
            k_off: 0.0,
            k_on: 0.0,
            k_puff: 0.0,
            k_air: 0.0,
        }
    }

    /// A tongue off the reed.
    pub fn off() -> Self {
        Self {
            pos: 0.0,
            ..Self::new()
        }
    }

    /// Per block: the speeds for this `hardness` at `rate` samples a second.
    pub fn prepare(&mut self, hardness: f32, rate: f32) {
        let h = hardness.clamp(0.0, 1.0);
        let pole = |s: f32| 1.0 - (-1.0 / (s * rate)).exp();
        self.k_off = pole(lerp(TONGUE_OFF, h));
        self.k_on = pole(TONGUE_ON);
        self.k_puff = (-1.0 / (lerp(PUFF, h) * rate)).exp();
        self.k_air = (-1.0 / (AIR * rate)).exp();
        self.hardness = h;
    }

    /// One sample towards `target` (1 on, 0 off). Returns the position.
    pub fn step(&mut self, target: f32) -> f32 {
        let was = self.pos;
        let k = if target < self.pos {
            self.k_off
        } else {
            self.k_on
        };
        self.pos += k * (target.clamp(0.0, 1.0) - self.pos);
        if was >= 0.5 && self.pos < 0.5 {
            self.puff = 0.3 + 0.7 * self.hardness;
            self.air = 1.0;
        }
        self.puff *= self.k_puff;
        self.air *= self.k_air;
        self.pos
    }

    /// The fingers changed under a running breath: a little air, no puff.
    pub fn finger(&mut self, amount: f32) {
        self.air = self.air.max(amount);
    }
}

impl Default for Tongue {
    fn default() -> Self {
        Self::new()
    }
}

/// An inhale through the mouth: noise through the vocal tract's broad resonance (about 1 to
/// 3 kHz, rising as the air speeds up) and a gentle lowpass, at `gain` times the level asked.
#[derive(Debug, Clone, Copy)]
pub struct Inhale {
    pub gain: f32,
    noise: Noise,
    lp: f32,
    /// The bandpass's last two inputs and outputs.
    x: [f32; 2],
    y: [f32; 2],
    level: f32,
}

impl Inhale {
    pub fn new(gain: f32, seed: u32) -> Self {
        Self {
            gain,
            noise: Noise::new(seed),
            lp: 0.0,
            x: [0.0; 2],
            y: [0.0; 2],
            level: 0.0,
        }
    }

    /// Adds one block of inhale at `level` (0 to 1, read once a block) into `out`.
    pub fn add(&mut self, level: f32, out: &mut [f32]) {
        if level <= 0.0 && self.level < 1e-5 {
            self.level = 0.0;
            return;
        }
        // The resonance rises with the inhale's strength: from 1.1 to 2.4 kHz.
        let hz = 1100.0 + 1300.0 * level.clamp(0.0, 1.0);
        let (b0, a1, a2) = bandpass(hz, 1.4, SAMPLE_RATE);
        let k = 1.0 - (-1.0 / (0.004 * SAMPLE_RATE)).exp();
        for y in out.iter_mut() {
            self.level += k * (level - self.level);
            let w = self.noise.white();
            self.lp += 0.35 * (w - self.lp);
            let v = b0 * (w - self.x[1]) + a1 * self.y[0] + a2 * self.y[1];
            self.x = [w, self.x[0]];
            self.y = [v, self.y[0]];
            *y += self.gain * self.level * (0.8 * v + 0.25 * self.lp);
        }
    }
}

/// A constant-peak bandpass at `hz` with quality `q`: `(b0, a1, a2)` for
/// `y = b0 (x − x2) + a1 y1 + a2 y2` (RBJ's cookbook, peak gain 1).
pub fn bandpass(hz: f32, q: f32, rate: f32) -> (f32, f32, f32) {
    let w = TAU * hz / rate;
    let alpha = w.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    (alpha / a0, 2.0 * w.cos() / a0, -(1.0 - alpha) / a0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> [Written; 5] {
        let w = |start, len, art| Written {
            start,
            len,
            level: 0.5,
            art,
        };
        [
            w(0.6, 0.5, Articulation::Breath),
            w(1.1, 0.3, Articulation::Hard),
            w(1.4, 0.4, Articulation::Slur),
            w(1.8, 0.6, Articulation::Soft),
            w(3.0, 0.5, Articulation::Hard),
        ]
    }

    #[test]
    fn attacks_differ_note_to_note_but_repeat_from_a_seed() {
        let a = Attack::new(Articulation::Hard, 1);
        let b = Attack::new(Articulation::Hard, 2);
        assert_ne!(a, b);
        assert_eq!(a, Attack::new(Articulation::Hard, 1));
        assert!(a.hardness > Attack::new(Articulation::Soft, 1).hardness);
        assert_eq!(Attack::new(Articulation::Breath, 3).overshoot, 0.0);
    }

    #[test]
    fn pressure_builds_behind_the_tongue() {
        let notes = line();
        let l = Line::new(&notes, 7);
        // Just before the last note (from silence): tongue on, pressure nearly built.
        let b = l.at(2.999);
        assert_eq!(b.mouth.tongue, 1.0);
        assert!(b.pressure > 0.5, "{}", b.pressure);
        assert_eq!(b.note, Some(4));
        // Just after: tongue off, pressure above the written level.
        let b = l.at(3.003);
        assert_eq!(b.mouth.tongue, 0.0);
        assert!(b.pressure > 0.5);
        // Settled.
        assert!((l.at(3.3).pressure - 0.5).abs() < 0.01);
    }

    #[test]
    fn tongued_notes_in_one_breath_hold_the_air() {
        let notes = line();
        let l = Line::new(&notes, 7);
        // Just before the second note the tongue stops the first, the air still there.
        let b = l.at(1.099);
        assert_eq!(b.mouth.tongue, 1.0);
        assert!(b.pressure > 0.4);
        // A slur never tongues.
        for k in 0..40 {
            let b = l.at(1.4 + k as f32 * 0.005);
            assert_eq!(b.mouth.tongue, 0.0);
            assert!(b.pressure > 0.4);
        }
    }

    #[test]
    fn breath_attack_rises_and_release_falls_to_nothing() {
        let notes = line();
        let l = Line::new(&notes, 7);
        assert!(l.at(0.605).pressure < 0.2);
        assert!(l.at(0.605).cents < -3.0);
        assert!(l.at(0.9).pressure > 0.45);
        // The fourth note ends a breath: gone well before the next.
        assert!(l.at(2.75).pressure < 1e-3);
        assert!(l.at(2.42).cents < 0.0);
    }

    #[test]
    fn inhales_between_phrases_only() {
        let notes = line();
        let l = Line::new(&notes, 7);
        let heard = |a: f32, b: f32| {
            (0..((b - a) * 1000.0) as usize).any(|k| l.at(a + k as f32 * 0.001).mouth.inhale > 0.1)
        };
        assert!(heard(0.0, 0.6), "before the first note");
        assert!(heard(2.4, 3.0), "in the rest");
        assert!(!heard(0.6, 2.4), "not within the phrase");
    }

    #[test]
    fn tongue_puffs_once_when_released() {
        let mut t = Tongue::new();
        t.prepare(1.0, 96_000.0);
        let mut puffs = 0;
        for _ in 0..2000 {
            let was = t.puff;
            t.step(0.0);
            if t.puff > was {
                puffs += 1;
            }
        }
        assert_eq!(puffs, 1);
        assert!(t.pos < 0.01 && t.puff < 0.01);
        // Hard comes off faster than soft.
        let off = |h| {
            let mut t = Tongue::new();
            t.prepare(h, 96_000.0);
            (0..).take_while(|_| t.step(0.0) > 0.5).count()
        };
        assert!(off(1.0) < off(0.0) / 4);
    }

    #[test]
    fn inhale_is_bounded_and_silent_when_off() {
        let mut i = Inhale::new(1.0, 9);
        let mut out = [0.0f32; 128];
        i.add(0.0, &mut out);
        assert!(out.iter().all(|&v| v == 0.0));
        for _ in 0..100 {
            out.fill(0.0);
            i.add(1.0, &mut out);
        }
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 3.0));
        assert!(out.iter().any(|&v| v != 0.0));
    }
}
