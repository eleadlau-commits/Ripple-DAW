//! A human player between the written part and the instrument. The examples' curves are clean:
//! straight ramps, a vibrato that starts on cue at one fixed rate and depth, every note attacked
//! alike. A real player is never that steady, and the unsteadiness is a large part of what makes
//! a recording sound alive. [`Player`] takes a clean curve value and the time and gives back the
//! value a person would play:
//!
//! - slow, correlated wander (pink-ish noise between about 0.5 and 8 Hz) on bow force and speed
//!   or breath pressure, a few per cent, and a cent or two of intonation drift;
//! - vibrato that comes in late and grows, sometimes not at all on a short note, whose rate
//!   drifts (within ±5 %) and whose depth breathes;
//! - a few cents of pitch settling at each note's start, gone within 50 to 150 ms, like a finger
//!   or embouchure finding the note;
//! - attacks that differ note to note (a small accent or a softer start, a quicker or slower
//!   ramp);
//! - phrase shaping: a lift towards the phrase's peak and a slight taper at its end.
//!
//! Everything is a pure function of the player's seed, the note and the time: no state, no
//! allocation, the same performance every time from the same seed, and it can sit inside the
//! `Fn(f32) -> Gesture` the renders take. The amounts follow measurements of real playing:
//! vibrato rate and extent and its onset (Prame, "Vibrato extent and intonation in professional
//! Western lyric singing", and Seashore's string and wind studies), the 1/f character of
//! performance fluctuations (Voss and Clarke, "1/f noise in music"; Hennig et al. on timing), and
//! intonation transients at note onsets (Sundberg's pitch-settling studies); the exact numbers
//! are by ear.

use crate::section::Rng;
use crate::{bowed, flute, reed};

/// The octaves of the wander, Hz, and their weights (amplitude falling as 1/√f: pink). The
/// weights sum to 1, so the wander stays within ±1.
const OCTAVES: [(f32, f32); 5] = [
    (0.5, 0.3204),
    (1.0, 0.2265),
    (2.0, 0.1602),
    (4.0, 0.1133),
    (8.0, 0.1796),
];

/// How far each curve wanders, as a share of its value (or cents for pitch).
pub const FORCE_WANDER: f32 = 0.04;
pub const SPEED_WANDER: f32 = 0.025;
pub const PRESSURE_WANDER: f32 = 0.03;
pub const POSITION_WANDER: f32 = 0.03;
pub const JET_WANDER: f32 = 0.01;
pub const INTONATION_CENTS: f32 = 1.5;
/// Vibrato rate drift (share either side) and depth drift.
pub const RATE_DRIFT: f32 = 0.05;
pub const DEPTH_DRIFT: f32 = 0.15;
/// The largest settling offset at a note's start, cents, and the range of its time constant, s
/// (three time constants, 60 to 150 ms, take it to under 5 %).
pub const SETTLE_CENTS: f32 = 7.0;
pub const SETTLE_TAU: (f32, f32) = (0.02, 0.05);
/// A note's attack accent: from this much softer to this much harder than written, at the very
/// start, decaying over the given range of time constants, s.
pub const ACCENT: (f32, f32) = (-0.06, 0.2);
pub const ACCENT_TAU: (f32, f32) = (0.025, 0.07);
/// How much a phrase's peak lifts above its start, and how much its end tapers.
pub const LIFT: f32 = 0.12;
pub const TAPER: f32 = 0.15;

/// Which wander each curve reads, so they move independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum Channel {
    Force = 1,
    Speed,
    Pressure,
    Position,
    Jet,
    Pitch,
    VibratoRate,
    VibratoDepth,
}

/// A note as the player sees it: its number in the part (each note gets its own attack,
/// settling and vibrato habits from it), when it starts and how long it lasts, s.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub index: u32,
    pub start: f32,
    pub len: f32,
}

/// A phrase: when it starts, how long it is, s, and where its peak is as a share of it (0.6 is
/// a little past the middle, where most phrases peak).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phrase {
    pub start: f32,
    pub len: f32,
    pub peak: f32,
}

/// One player's habits, fixed by a seed: the same seed always plays the same way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Player {
    pub seed: u64,
    /// How much of all of this to apply: 0 plays exactly as written, 1 as described above.
    pub amount: f32,
    /// This player's own vibrato rate lean, −1 to 1 (a share of [`RATE_DRIFT`]).
    pub rate_lean: f32,
    /// How often they start a note from below (the rest settle from above), 0 to 1.
    pub from_below: f32,
}

/// SplitMix64's finaliser: a well-mixed 64 bits from any 64.
pub fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A value in [−1, 1) from a hash.
pub fn signed(h: u64) -> f32 {
    (h >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

/// Quintic smoothstep: 0 at 0, 1 at 1, flat at both ends (so the noise has no kinks).
pub fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * x * (x * (6.0 * x - 15.0) + 10.0)
}

/// Value noise at `hz`: a random value in [−1, 1] at every 1/`hz` s, smoothly joined. `key`
/// picks the sequence.
pub fn value_noise(key: u64, hz: f32, t: f32) -> f32 {
    let x = t * hz;
    let i = x.floor();
    let f = x - i;
    let at = |n: f32| {
        signed(mix(
            key ^ (n as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ))
    };
    let (a, b) = (at(i), at(i + 1.0));
    a + (b - a) * smooth(f)
}

/// Pink-ish wander in [−1, 1]: [`value_noise`] at octaves from 0.5 to 8 Hz, weighted as 1/√f.
pub fn wander(seed: u64, channel: Channel, t: f32) -> f32 {
    let mut sum = 0.0;
    for (k, &(hz, w)) in OCTAVES.iter().enumerate() {
        let key = mix(seed ^ mix((channel as u64) << 8 | k as u64));
        // Each octave's lattice starts somewhere different, so their knots don't line up.
        let offset = (key >> 48) as f32 / 65536.0;
        sum += w * value_noise(key, hz, t + offset / hz);
    }
    sum.clamp(-1.0, 1.0)
}

/// The settling offset, cents, `local` s into a note that starts `cents` off: an exponential
/// decay with time constant `tau`.
pub fn settle(cents: f32, tau: f32, local: f32) -> f32 {
    if local < 0.0 {
        0.0
    } else {
        cents * (-local / tau).exp()
    }
}

/// Vibrato depth's share, `local` s into a note: nothing for `delay`, then growing over `grow`
/// (smoothly) to full.
pub fn onset(delay: f32, grow: f32, local: f32) -> f32 {
    smooth((local - delay) / grow.max(1e-3))
}

/// A phrase's level, a share of the written one, `u` of the way through (0 to 1) with its peak
/// at `peak`: a little under at the start, rising smoothly to `1 + lift / 2` at the peak, easing
/// back, and tapering by `taper` over the last eighth.
pub fn phrase_shape(u: f32, peak: f32, lift: f32, taper: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    let peak = peak.clamp(0.05, 0.95);
    let arch = if u < peak {
        smooth(u / peak)
    } else {
        1.0 - 0.5 * smooth((u - peak) / (1.0 - peak))
    };
    let end = taper * smooth((u - 0.875) / 0.125);
    (1.0 - lift / 2.0 + lift * arch) * (1.0 - end)
}

/// The range `(lo, hi)` at `x` (0 to 1).
fn between((lo, hi): (f32, f32), x: f32) -> f32 {
    lo + (hi - lo) * x
}

/// What a player does differently on one note: fixed by the seed and the note's number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteHabits {
    /// Settling: where the pitch starts, cents, and how fast it settles, s.
    pub settle_cents: f32,
    pub settle_tau: f32,
    /// The attack: accent (share, + harder) and how fast it fades, s; and a scale for the
    /// written attack ramp's length (0.75 to 1.35).
    pub accent: f32,
    pub accent_tau: f32,
    pub attack_scale: f32,
    /// Vibrato: wait, grow, s, and a depth scale (0 on a short note played straight).
    pub vib_delay: f32,
    pub vib_grow: f32,
    pub vib_scale: f32,
}

impl Player {
    pub fn new(seed: u64) -> Self {
        let mut rng = Rng::new(mix(seed ^ 0x5EED));
        Self {
            seed,
            amount: 1.0,
            rate_lean: rng.signed(),
            from_below: 0.55 + 0.3 * rng.unit(),
        }
    }

    /// The wander on `channel` at `t`, −1 to 1 (scaled by `amount`).
    pub fn wander(&self, channel: Channel, t: f32) -> f32 {
        self.amount.clamp(0.0, 1.0) * wander(self.seed, channel, t)
    }

    /// This player's habits for `note`.
    pub fn habits(&self, note: Note) -> NoteHabits {
        let mut rng = Rng::new(mix(self.seed ^ mix(0x00A7_7AC4 ^ note.index as u64)));
        let below = rng.unit() < self.from_below;
        let size = 0.3 + 0.7 * rng.unit();
        let settle_cents = if below { -size } else { size } * SETTLE_CENTS;
        let settle_tau = between(SETTLE_TAU, rng.unit());
        let accent = between(ACCENT, rng.unit());
        let accent_tau = between(ACCENT_TAU, rng.unit());
        let attack_scale = 0.75 + 0.6 * rng.unit();
        // Vibrato waits 0.1 to 0.3 s and grows over 0.25 to 0.6 s; on a short note it comes in
        // sooner and shallower, and half the time not at all.
        let (mut delay, mut grow) = (
            between((0.1, 0.3), rng.unit()),
            between((0.25, 0.6), rng.unit()),
        );
        let straight = rng.unit();
        let mut vib_scale = 1.0;
        if note.len < 0.45 {
            vib_scale = if straight < 0.5 { 0.0 } else { 0.5 };
            delay = delay.min(0.3 * note.len);
            grow = grow.min(0.5 * note.len);
        }
        NoteHabits {
            settle_cents,
            settle_tau,
            accent,
            accent_tau,
            attack_scale,
            vib_delay: delay,
            vib_grow: grow,
            vib_scale,
        }
    }

    /// A scale for a written attack ramp's length on `note` (1 when `amount` is 0).
    pub fn attack_scale(&self, note: Note) -> f32 {
        1.0 + self.amount * (self.habits(note).attack_scale - 1.0)
    }

    /// The level's share of the written one at `t` from the note's attack and the phrase's
    /// shape: multiplies force, speed or pressure.
    pub fn level(&self, note: Note, phrase: &Phrase, t: f32) -> f32 {
        let a = self.amount.clamp(0.0, 1.0);
        let h = self.habits(note);
        let local = t - note.start;
        let accent = if local >= 0.0 {
            h.accent * (-local / h.accent_tau).exp()
        } else {
            0.0
        };
        let u = (t - phrase.start) / phrase.len.max(1e-3);
        let shape = phrase_shape(u, phrase.peak, LIFT, TAPER);
        (1.0 + a * accent) * (1.0 + a * (shape - 1.0))
    }

    /// Pitch offset at `t`, cents: settling into `note` plus slow intonation drift.
    pub fn cents(&self, note: Note, t: f32) -> f32 {
        let h = self.habits(note);
        self.amount.clamp(0.0, 1.0) * settle(h.settle_cents, h.settle_tau, t - note.start)
            + INTONATION_CENTS * self.wander(Channel::Pitch, t)
    }

    /// The vibrato `(rate, depth)` at `t` from a written `rate` and full `depth`: the depth
    /// arrives late and grows (or not at all), breathes by [`DEPTH_DRIFT`], and the rate drifts
    /// within ±[`RATE_DRIFT`] (part of it this player's own lean).
    pub fn vibrato(&self, note: Note, rate: f32, depth: f32, t: f32) -> (f32, f32) {
        let a = self.amount.clamp(0.0, 1.0);
        let h = self.habits(note);
        let lean = 0.4 * self.rate_lean + 0.6 * wander(self.seed, Channel::VibratoRate, t);
        let rate = rate * (1.0 + a * RATE_DRIFT * lean.clamp(-1.0, 1.0));
        let local = t - note.start;
        let shape = onset(h.vib_delay, h.vib_grow, local) * h.vib_scale;
        let breathe = 1.0 + DEPTH_DRIFT * self.wander(Channel::VibratoDepth, t);
        // With amount 0 the written depth stands; the onset blends in with amount.
        let depth = depth * (1.0 - a + a * shape) * breathe;
        (rate, depth)
    }

    /// A bowed `g` (written with its vibrato at full depth, no onset ramp) as this player bows
    /// it. The bow's direction, a silent bow (no speed or force) and the touch are kept.
    pub fn bowed(&self, g: bowed::Gesture, note: Note, phrase: &Phrase, t: f32) -> bowed::Gesture {
        let level = self.level(note, phrase, t);
        let force = 1.0 + FORCE_WANDER * self.wander(Channel::Force, t);
        // Bow speed follows the level a little (a louder bow is a faster one, too).
        let speed =
            (1.0 + 0.5 * (level - 1.0)) * (1.0 + SPEED_WANDER * self.wander(Channel::Speed, t));
        let position = 1.0 + POSITION_WANDER * self.wander(Channel::Position, t);
        let (vibrato_hz, vibrato_cents) = self.vibrato(note, g.vibrato_hz, g.vibrato_cents, t);
        bowed::Gesture {
            pitch_hz: g.pitch_hz * (self.cents(note, t) / 1200.0).exp2(),
            bow_speed: g.bow_speed * speed,
            bow_force: g.bow_force.max(0.0) * level * force,
            bow_position: (g.bow_position * position).clamp(0.02, 0.3),
            vibrato_hz,
            vibrato_cents,
            touch: g.touch,
        }
    }

    /// A reed `b` (vibrato at full depth) as this player blows it; pressure stays within 0 to 1.
    pub fn reed(&self, b: reed::Breath, note: Note, phrase: &Phrase, t: f32) -> reed::Breath {
        let level = self.level(note, phrase, t);
        let wander = 1.0 + PRESSURE_WANDER * self.wander(Channel::Pressure, t);
        let (vibrato_hz, vibrato_depth) = self.vibrato(note, b.vibrato_hz, b.vibrato_depth, t);
        reed::Breath {
            pitch_hz: b.pitch_hz * (self.cents(note, t) / 1200.0).exp2(),
            pressure: (b.pressure * level * wander).clamp(0.0, 1.0),
            vibrato_hz,
            vibrato_depth,
            ..b
        }
    }

    /// A flute `b` (vibrato at full depth) as this player blows it; pressure stays within 0 to
    /// 2 and the lips wander a little ([`JET_WANDER`]). The tongue is kept as written.
    pub fn flute(&self, b: flute::Breath, note: Note, phrase: &Phrase, t: f32) -> flute::Breath {
        let level = self.level(note, phrase, t);
        let wander = 1.0 + PRESSURE_WANDER * self.wander(Channel::Pressure, t);
        let lips = 1.0 + JET_WANDER * self.wander(Channel::Jet, t);
        let (vibrato_hz, vibrato_depth) = self.vibrato(note, b.vibrato_hz, b.vibrato_depth, t);
        flute::Breath {
            pitch_hz: b.pitch_hz * (self.cents(note, t) / 1200.0).exp2(),
            pressure: (b.pressure * level * wander).clamp(0.0, 2.0),
            jet_ratio: b.jet_ratio * lips,
            vibrato_hz,
            vibrato_depth,
            tongue: b.tongue,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octave_weights_sum_to_one() {
        let s: f32 = OCTAVES.iter().map(|o| o.1).sum();
        assert!((s - 1.0).abs() < 1e-3, "{s}");
    }

    #[test]
    fn smooth_runs_zero_to_one() {
        assert_eq!(smooth(0.0), 0.0);
        assert_eq!(smooth(1.0), 1.0);
        assert!((smooth(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(smooth(-1.0), 0.0);
    }

    #[test]
    fn value_noise_is_bounded_and_continuous() {
        let mut last = value_noise(7, 4.0, 0.0);
        for i in 1..48_000 {
            let v = value_noise(7, 4.0, i as f32 / 48_000.0);
            assert!((-1.0..=1.0).contains(&v));
            assert!((v - last).abs() < 0.01, "jump at {i}");
            last = v;
        }
    }

    #[test]
    fn phrase_peaks_where_asked_and_tapers() {
        let at = |u| phrase_shape(u, 0.6, LIFT, TAPER);
        assert!((at(0.0) - (1.0 - LIFT / 2.0)).abs() < 1e-6);
        assert!((at(0.6) - (1.0 + LIFT / 2.0)).abs() < 1e-6);
        assert!(at(0.6) > at(0.3) && at(0.6) > at(0.85));
        assert!(at(1.0) < at(0.85) * (1.0 - TAPER) + 1e-6);
    }

    #[test]
    fn settle_decays() {
        assert_eq!(settle(5.0, 0.03, -0.1), 0.0);
        assert_eq!(settle(5.0, 0.03, 0.0), 5.0);
        assert!(settle(5.0, 0.03, 0.15).abs() < 0.05);
    }

    #[test]
    fn amount_zero_plays_as_written() {
        let p = Player {
            amount: 0.0,
            ..Player::new(3)
        };
        let note = Note {
            index: 2,
            start: 1.0,
            len: 1.0,
        };
        let phrase = Phrase {
            start: 0.0,
            len: 4.0,
            peak: 0.6,
        };
        let g = bowed::Gesture {
            bow_speed: 0.2,
            bow_force: 0.5,
            vibrato_cents: 20.0,
            ..Default::default()
        };
        for i in 0..100 {
            let t = 1.0 + i as f32 * 0.01;
            let h = p.bowed(g, note, &phrase, t);
            assert!((h.bow_force - 0.5).abs() < 1e-5);
            assert!((h.vibrato_hz - g.vibrato_hz).abs() < 1e-5);
            assert!((h.vibrato_cents - 20.0).abs() < 1e-4);
            assert!((h.pitch_hz - g.pitch_hz).abs() < 1e-3);
        }
    }
}
