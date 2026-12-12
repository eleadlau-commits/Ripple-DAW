//! The bowing arm: how a string player starts, joins and ends notes. Between the written part
//! (pitches, lengths, levels, articulations) and the string's [`Gesture`]: it writes the bow's
//! speed, force and place and the finger's pitch for every moment, and the string's friction
//! ([`crate::friction`]) makes the sound of it. No sound is pasted on: a scratchy start, a
//! whistly one, the hiccup of a bow change and the ring after a lift all come out of the
//! string meeting these curves.
//!
//! What the curves follow, from measurements of real playing:
//!
//! - **A start from silence** (Guettler, "On the creation of the Helmholtz motion in bowed
//!   strings", Acta Acustica 2002, and Guettler and Askenfelt's listening tests, JASA 1997): the
//!   bow lands or sits on the string, and force and speed build over tens of milliseconds. Their
//!   ratio decides the start: bow acceleration too low for the force gives a raucous, creaky
//!   start (prolonged periods); too high for the force gives several slips a period (a loose,
//!   whistly start) before Helmholtz motion takes over. The "Guettler diagram" is the wedge of
//!   acceleration against force where the start is clean at once. Players start inside it, but
//!   not always in the middle: every note here gets its own balance ([`NoteBow::balance`]),
//!   most near clean, some a little scratchy, some a little loose, and a few further out.
//! - **Martelé** (Galamian's *Principles of Violin Playing and Teaching*; Schoonderwaldt's
//!   bowing measurements, "Mechanics and acoustics of violin bowing", KTH 2009): weight first,
//!   on a stopped bow (the "pinch"), then a fast release of the bow with the weight let off as
//!   it moves: a bite, then the tone. The bow stops on the string between notes.
//! - **Détaché**: one quick bow change, the speed through zero in a few milliseconds, a fresh
//!   stroke a little faster at its start. The string sticks to the bow at the turn and has to
//!   build its Helmholtz motion again in the other direction: the small hiccup.
//! - **Legato** bow changes: a longer, gentler turn, the weight relaxed a little through it.
//! - **Slurs**: the bow carries on (a small dip in speed); the finger moves, a quick glide.
//!   Fingers lead the bow at a bow change by a few milliseconds.
//! - **Releases** (Schoonderwaldt; Askenfelt's bow-motion measurements, JASA 1989): the bow
//!   slows and leaves the string while still moving, and the string rings on through the body.
//!
//! Everything is a pure function of the seed, the part and the time, like
//! [`crate::human::Player`], which plays on top of it (wander, vibrato, settling, phrasing).
//! Every note's start differs a little, the same way every time from the same seed.

use crate::body::Body;
use crate::bowed::{Bowed, Gesture};
use crate::human::{mix, smooth, Note, Phrase, Player};
use crate::section::Rng;
use crate::SAMPLE_RATE;

/// Samples between readings of the arm's curves when rendering: a third of a millisecond, so
/// a bow change's few milliseconds through zero are drawn, not stepped.
pub const STEP: usize = 16;

/// How a note begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Articulation {
    /// From silence: the bow lands on the string, or starts from resting on it.
    Enter,
    /// A smooth bow change.
    Legato,
    /// A quick bow change.
    Detache,
    /// Weight first on a stopped bow, then a fast stroke: an accent with a bite.
    Martele,
    /// Same bow: only the finger changes.
    Slur,
}

/// One note of the part as the bowing arm reads it. `start` and `len` in seconds; `level` 0
/// (pianissimo) to 1 (fortissimo). With `lift` the bow leaves the string at the note's end
/// and the string rings on until the next note.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BowNote {
    pub pitch_hz: f32,
    pub start: f32,
    pub len: f32,
    pub level: f32,
    pub how: Articulation,
    pub lift: bool,
    /// The bow as planned for this note ([`distribute`]): when set it replaces what `level`
    /// alone would write.
    pub plan: Option<Stroke>,
}

/// One note's bow as the player plans it: speed (m/s, at the note's middle), force (N) and
/// place (share of the string from the bridge), and how the speed leans through the note
/// (`slope`: the speed runs from `1 − slope/2` to `1 + slope/2` of `speed`, force with it, so a
/// swell is made with the bow, the way players make it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub speed: f32,
    pub force: f32,
    pub position: f32,
    pub slope: f32,
}

/// Usable hair on a violin bow, m (about 65 cm of hair; players keep a little at each end).
pub const BOW_LENGTH: f32 = 0.6;
/// The slowest bow a player draws a steady tone with, m/s, and the nearest the bridge they go
/// (share of the string) before the tone turns glassy.
pub const SLOWEST: f32 = 0.04;
pub const NEAREST: f32 = 0.045;

/// The sounding point for a bow at `speed` to give the loudness the written bow (`written`
/// speed at `written_place`) gives: the string's amplitude goes as speed over distance from the
/// bridge (Cremer; Schelleng), so a slower bow moves towards the bridge by the same share. Not
/// nearer than [`NEAREST`], and never further out than written.
pub fn sounding_point(speed: f32, written: f32, written_place: f32) -> f32 {
    (written_place * speed / written.max(1e-6)).clamp(NEAREST, written_place)
}

/// The force for a bow at `speed` and `place`, given the written force at the written speed
/// and place: Schelleng's window runs from a force going as speed / place² (below it the
/// string slips twice a period) to one going as speed / place (above it, raucous). Keeping the
/// force at the same spot in the window (in log terms) scales it as speed / place^1.5.
pub fn window_force(force: f32, (speed, place): (f32, f32), (ws, wp): (f32, f32)) -> f32 {
    force * (speed / ws.max(1e-6)) * (wp / place.max(1e-6)).powf(1.5)
}

/// Plans the bow for `notes` the way a player distributes it: each stroke (a note and the
/// notes slurred to it) has at most [`BOW_LENGTH`] of bow for its whole length, so long
/// strokes are drawn slower than the level alone would ask, and the sounding point moves
/// towards the bridge (and the weight follows Schelleng's window) to keep the loudness. Within
/// a stroke the bow is shared by length and level, at one sounding point. A long note leaning towards a louder (or
/// softer) next note swells (or fades) with the bow's speed. Allocates nothing; writes each
/// note's [`BowNote::plan`].
pub fn distribute(bowing: &Bowing, notes: &mut [BowNote]) {
    let mut k = 0;
    while k < notes.len() {
        let mut end = k + 1;
        while end < notes.len() && notes[end].how == Articulation::Slur && !notes[end - 1].lift {
            end += 1;
        }
        let used: f32 = notes[k..end]
            .iter()
            .map(|n| bowing.written(n.level).0 * n.len)
            .sum();
        let share = (BOW_LENGTH / used.max(1e-6)).min(1.0);
        // The sounding point is set for the stroke (from its mean level, by length): within a
        // slur the level moves with the bow's speed and weight, not by sliding along the
        // string from note to note.
        let dur: f32 = notes[k..end].iter().map(|n| n.len).sum();
        let mean = notes[k..end].iter().map(|n| n.level * n.len).sum::<f32>() / dur.max(1e-6);
        let (ms, _, mp) = bowing.written(mean);
        let place = sounding_point((ms * share).max(SLOWEST), ms, mp);
        for i in k..end {
            let (ws, wf, wp) = bowing.written(notes[i].level);
            let speed = (ws * share).max(SLOWEST);
            let force = window_force(wf, (speed, place), (ws, wp));
            // A long note swells into a louder next note, or fades into a softer one.
            let next = notes.get(i + 1).filter(|_| !notes[i].lift);
            let slope = match next {
                Some(m) if notes[i].len > 0.8 => {
                    (0.8 * (m.level - notes[i].level) / notes[i].level.max(0.1)).clamp(-0.5, 0.5)
                }
                _ => 0.0,
            };
            notes[i].plan = Some(Stroke {
                speed,
                force,
                position: place,
                slope,
            });
        }
        k = end;
    }
}

/// The instrument's bowing: what speed, force and place the levels mean.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BowSpec {
    /// Bow speed, m/s, at level 0 and at level 1.
    pub speed: (f32, f32),
    /// Bow force, N, at level 0 and at level 1.
    pub force: (f32, f32),
    /// Bow place (share of the string from the bridge) at level 0 and at level 1: louder
    /// playing moves towards the bridge.
    pub position: (f32, f32),
    /// The vibrato as written (full depth): the [`crate::human::Player`] brings it in.
    pub vibrato_hz: f32,
    pub vibrato_cents: f32,
}

impl BowSpec {
    /// A violin: the levels round three's examples use.
    pub fn violin() -> Self {
        Self {
            speed: (0.12, 0.27),
            force: (0.22, 0.62),
            position: (0.12, 0.09),
            vibrato_hz: 5.6,
            vibrato_cents: 20.0,
        }
    }

    /// A cello: the force scaled with the heavier string's impedance (the Schelleng window
    /// scales with it), a slightly slower vibrato.
    pub fn cello() -> Self {
        let z = crate::section::Kind::Cello.string().z / crate::bowed::StringSpec::violin().z;
        let v = Self::violin();
        Self {
            force: (v.force.0 * z, v.force.1 * z),
            vibrato_hz: 5.2,
            vibrato_cents: 16.0,
            ..v
        }
    }
}

/// How one note is played this time: drawn from the seed and the note's number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteBow {
    /// The start's balance of force against acceleration, about −1 to 1: 0 is the middle of
    /// Guettler's wedge; above it the weight comes too early for the bow's acceleration (a
    /// short scratch), below it too late (a few loose, whistly slips).
    pub balance: f32,
    /// A scale for every rise time (0.8 to 1.25).
    pub pace: f32,
    /// This note's speed and force, a share of the written (about ±6 %).
    pub speed: f32,
    pub force: f32,
    /// The bow place, a share of the written (±5 %).
    pub position: f32,
    /// Bow change: how long the old stroke takes to stop and the new one to get going, s.
    pub stop: f32,
    pub go: f32,
    /// A détaché or martelé stroke's extra speed at its start (share) and how long it lasts, s.
    pub push: f32,
    pub push_tau: f32,
    /// Martelé: the weight on the stopped bow (times the note's force), how long it is held
    /// before the bow moves, s, and how fast it comes off once moving, s.
    pub bite: f32,
    pub pinch: f32,
    /// Martelé: how long the bow rests stopped on the string before the pinch, s.
    pub hold: f32,
    pub bite_tau: f32,
    /// How much the weight relaxes through a legato bow change, and the speed dips on a slur.
    pub relax: f32,
    pub dip: f32,
    /// The finger: how long a slur's glide takes, s, and how far ahead of a bow change the
    /// finger moves, s.
    pub glide: f32,
    pub lead: f32,
    /// Release: how long the weight takes to come off, s, and how far the bow slows first.
    pub lift: f32,
    pub slow: f32,
}

/// The speed share `x` (0 to 1) of the way through a rise from rest: the bow's acceleration
/// starts at its most and falls to nothing, `x (2 − x)`. Guettler's starts are constant
/// acceleration; a hand eases off as it reaches the speed it wants.
pub fn accelerate(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * (2.0 - x)
}

/// A bow landing's bounce: the stick and hair spring back once or twice, at `hz`, dying over
/// `tau` s. A share of the force, `t` s after landing.
pub fn bounce(t: f32, hz: f32, tau: f32) -> f32 {
    if t < 0.0 {
        return 0.0;
    }
    (-t / tau).exp() * (std::f32::consts::TAU * hz * t).sin()
}

/// How long a release tapers, s: 80 ms on a short note, growing with the note's length to
/// 250 ms, a little longer for a player who lifts slowly ([`NoteBow::lift`]). Never more than
/// 60 % of the note.
pub fn taper(len: f32, h: &NoteBow) -> f32 {
    let t = (0.08 + 0.1 * len).min(0.25) * (0.8 + 4.0 * h.lift).min(1.3);
    t.min(0.6 * len).max(0.01)
}

/// A bump 0 → 1 → 0 over `width` s centred on 0 (raised cosine).
pub fn bump(t: f32, width: f32) -> f32 {
    let x = t / width.max(1e-4);
    if x.abs() >= 0.5 {
        0.0
    } else {
        0.5 + 0.5 * (std::f32::consts::TAU * x).cos()
    }
}

/// Log-frequency blend from `a` to `b` Hz, `x` of the way (smoothly).
pub fn glide(a: f32, b: f32, x: f32) -> f32 {
    a * (b / a).powf(smooth(x))
}

/// The bowing arm: one player's habits, fixed by a seed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bowing {
    pub seed: u64,
    pub spec: BowSpec,
    /// This player's lean: their starts' balance sits here on average (−0.3 to 0.3).
    pub lean: f32,
}

impl Bowing {
    pub fn new(spec: BowSpec, seed: u64) -> Self {
        let mut rng = Rng::new(mix(seed ^ 0xB0_5EED));
        Self {
            seed,
            spec,
            lean: 0.15 * rng.signed(),
        }
    }

    /// How note `index` is played: the same every time for one seed.
    pub fn habits(&self, index: usize, how: Articulation) -> NoteBow {
        let mut r = Rng::new(mix(self.seed ^ mix(0xA27C ^ index as u64)));
        // Most starts near clean, some further out (a bell, a little wider than a player's
        // lean), now and then a clear miss either way.
        let mut balance = self.lean + 0.3 * r.bell();
        if r.unit() < 0.12 {
            balance += 0.5 * r.signed().signum();
        }
        let quick = matches!(how, Articulation::Detache | Articulation::Martele);
        NoteBow {
            balance: balance.clamp(-1.2, 1.2),
            pace: 0.8 + 0.45 * r.unit(),
            speed: 1.0 + 0.06 * r.signed(),
            force: 1.0 + 0.06 * r.signed(),
            position: 1.0 + 0.05 * r.signed(),
            stop: if quick {
                0.008 + 0.008 * r.unit()
            } else {
                0.02 + 0.015 * r.unit()
            },
            go: if quick {
                0.012 + 0.012 * r.unit()
            } else {
                0.025 + 0.02 * r.unit()
            },
            push: if quick {
                0.12 + 0.18 * r.unit()
            } else {
                0.03 * r.unit()
            },
            push_tau: 0.06 + 0.08 * r.unit(),
            bite: 1.5 + 0.6 * r.unit(),
            pinch: 0.025 + 0.025 * r.unit(),
            hold: 0.03 + 0.04 * r.unit(),
            bite_tau: 0.02 + 0.025 * r.unit(),
            relax: 0.12 + 0.15 * r.unit(),
            dip: 0.04 + 0.08 * r.unit(),
            glide: 0.01 + 0.015 * r.unit(),
            lead: 0.004 + 0.016 * r.unit(),
            lift: 0.03 + 0.04 * r.unit(),
            slow: 0.2 + 0.25 * r.unit(),
        }
    }

    /// The planned speed, force and place for `n` at `t`, or the written ones for its level.
    fn bow_for(&self, n: &BowNote, t: f32) -> (f32, f32, f32) {
        match n.plan {
            Some(p) => {
                let x = ((t - n.start) / n.len.max(1e-3)).clamp(0.0, 1.0);
                let lean = 1.0 + p.slope * (smooth(x) - 0.5);
                (p.speed * lean, p.force * lean, p.position)
            }
            None => self.written(n.level),
        }
    }

    /// The written speed, force and place for `level`.
    pub fn written(&self, level: f32) -> (f32, f32, f32) {
        let l = level.clamp(0.0, 1.2);
        let s = self.spec;
        (
            s.speed.0 + (s.speed.1 - s.speed.0) * l,
            s.force.0 + (s.force.1 - s.force.0) * l,
            s.position.0 + (s.position.1 - s.position.0) * l.min(1.0),
        )
    }

    /// Which note is sounding (or last sounded) at `t`.
    pub fn note_at(notes: &[BowNote], t: f32) -> usize {
        notes.iter().rposition(|n| n.start <= t).unwrap_or(0)
    }

    /// The bow's direction on note `i`: 1 down, −1 up. The first stroke is a down-bow; every
    /// note that isn't slurred is a new stroke the other way.
    pub fn direction(notes: &[BowNote], i: usize) -> f32 {
        let strokes = notes[..=i.min(notes.len() - 1)]
            .iter()
            .filter(|n| n.how != Articulation::Slur)
            .count();
        if strokes % 2 == 1 {
            1.0
        } else {
            -1.0
        }
    }

    /// The start of note `k`'s stroke, as `(speed share, force share)` `t` s after it: what
    /// the arm does from the note's first moment, by its articulation. 1, 1 is the written
    /// stroke.
    pub fn stroke_in(&self, how: Articulation, h: &NoteBow, t: f32) -> (f32, f32) {
        let b = h.balance;
        match how {
            Articulation::Enter => {
                // The weight's rise and the speed's: their ratio is the start's balance.
                let tf = h.pace * 0.03 * (1.0 - 0.5 * b).clamp(0.3, 2.0);
                let tv = h.pace * 0.045 * (1.0 + 0.5 * b).clamp(0.3, 2.0);
                // Resting on the string already (weight early) or landing from the air.
                let pre = (0.08 + 0.3 * b.max(0.0)).min(0.6);
                let mut f = pre + (1.0 - pre) * smooth(t / tf);
                if b < 0.0 {
                    f *= 1.0 + 0.25 * (-b).min(1.0) * bounce(t, 24.0, 0.025);
                }
                (accelerate(t / tv), f)
            }
            Articulation::Legato | Articulation::Detache => {
                let go = h.go * (1.0 + 0.4 * b).clamp(0.5, 1.8);
                let v = accelerate(t / go) * (1.0 + h.push * (-t / h.push_tau).exp());
                // Legato relaxes the weight through the turn; détaché leans in a little,
                // more on a heavy start.
                let f = if how == Articulation::Legato {
                    1.0 - h.relax * (1.0 - smooth(t / (2.0 * go)))
                } else {
                    1.0 + 0.15 * b * (-t / 0.04).exp()
                };
                (v, f.max(0.0))
            }
            Articulation::Martele => {
                let go = h.go * 0.6;
                let v = accelerate(t / go) * (1.0 + 2.0 * h.push * (-t / h.push_tau).exp());
                let f = 0.9 + (h.bite - 0.9) * (-t / h.bite_tau).exp();
                (v, f)
            }
            Articulation::Slur => (1.0, 1.0),
        }
    }

    /// The end of a stroke `before` s ahead of the next note, which begins with `next` (`hn`
    /// its habits): `(speed share, force share)` of this note's.
    pub fn stroke_out(&self, next: Articulation, hn: &NoteBow, before: f32) -> (f32, f32) {
        match next {
            Articulation::Legato | Articulation::Detache => {
                let v = accelerate(before / hn.stop);
                let f = if next == Articulation::Legato {
                    1.0 - hn.relax * (1.0 - smooth(before / (2.0 * hn.stop)))
                } else {
                    1.0
                };
                (v, f)
            }
            // The bow stops on the string, the weight still on it, and rests before the pinch.
            Articulation::Martele => (accelerate((before - hn.pinch - hn.hold) / 0.04), 1.0),
            Articulation::Enter | Articulation::Slur => (1.0, 1.0),
        }
    }

    /// The bow leaving the string `before` s ahead of a lift on a note `len` s long (`(speed
    /// share, force share)`): a player tapers, they don't stop dead. The bow eases its speed
    /// down over [`taper`] (the sound fades with it), and the weight comes off over the taper's
    /// last part while the bow still moves, so the string rings on.
    pub fn release(h: &NoteBow, before: f32, len: f32) -> (f32, f32) {
        let span = taper(len, h);
        let x = (before / span).clamp(0.0, 1.0);
        let v = 1.0 - (0.45 + h.slow) * (1.0 - smooth(x));
        let off = (h.lift / span).clamp(0.2, 0.6) + 0.15;
        (v.max(0.1), smooth(x / off))
    }

    /// The gesture at `t` for the part `notes` (in time order, not overlapping). Before the
    /// first note and after a lift the bow is off the string.
    pub fn gesture(&self, notes: &[BowNote], t: f32) -> Gesture {
        let s = self.spec;
        let silent = |hz: f32| Gesture {
            pitch_hz: hz,
            bow_speed: 0.0,
            bow_force: 0.0,
            vibrato_hz: s.vibrato_hz,
            vibrato_cents: s.vibrato_cents,
            ..Default::default()
        };
        if notes.is_empty() {
            return silent(440.0);
        }
        let i = Self::note_at(notes, t);
        let n = notes[i];
        let next = notes.get(i + 1);
        // A martelé from silence sets the bow down and weighs in before it moves.
        let pinch = |m: &BowNote, idx: usize, hz: f32| {
            let hm = self.habits(idx, m.how);
            let before = m.start - t;
            if m.how == Articulation::Martele && before < hm.pinch {
                let x = smooth((hm.pinch - before) / (0.6 * hm.pinch));
                return Some(Gesture {
                    bow_force: self.bow_for(m, m.start).1 * hm.force * hm.bite * x,
                    bow_position: (self.bow_for(m, m.start).2 * hm.position).clamp(0.03, 0.25),
                    ..silent(hz)
                });
            }
            None
        };
        if t < n.start {
            return pinch(&n, i, n.pitch_hz).unwrap_or(silent(n.pitch_hz));
        }
        let local = t - n.start;
        let h = self.habits(i, n.how);
        let hn = next.map(|m| {
            let mut hn = self.habits(i + 1, m.how);
            // A martelé's stop and pinch take at most 40 % of the note before it.
            let room = (0.4 * n.len - 0.04).max(0.0);
            let total = hn.hold + hn.pinch;
            if m.how == Articulation::Martele && total > room {
                hn.hold *= room / total;
                hn.pinch *= room / total;
            }
            hn
        });
        let ends = n.lift || next.is_none();

        // The finger: a slur glides in; at a bow change it moves a little ahead of the bow;
        // after a lift it waits until just before the next note.
        let mut hz = n.pitch_hz;
        if n.how == Articulation::Slur && i > 0 && local < h.glide {
            hz = glide(notes[i - 1].pitch_hz, n.pitch_hz, local / h.glide);
        }
        if let (Some(m), Some(hn)) = (next, hn) {
            let before = m.start - t;
            let ahead = match m.how {
                Articulation::Slur => 0.0,
                Articulation::Enter => 0.06,
                _ => hn.lead,
            };
            if before < ahead && m.how != Articulation::Slur {
                hz = glide(n.pitch_hz, m.pitch_hz, (ahead - before) / 0.004);
            }
        }

        if ends && local >= n.len {
            // The bow is off: the string rings at the finger's pitch.
            return next.and_then(|m| pinch(m, i + 1, hz)).unwrap_or(silent(hz));
        }

        // The stroke this note belongs to began at note `k`.
        let mut k = i;
        while k > 0 && notes[k].how == Articulation::Slur {
            k -= 1;
        }
        let hk = if k == i {
            h
        } else {
            self.habits(k, notes[k].how)
        };
        let (mut v, mut f) = self.stroke_in(notes[k].how, &hk, t - notes[k].start);
        // A slurred note eases to its own level and dips the bow a little as the finger
        // moves.
        let (ws, wf, wp) = self.bow_for(&n, t);
        let (speed, force, place) = if i > k {
            let (ps, pf, pp) = self.bow_for(&notes[i - 1], notes[i - 1].start + notes[i - 1].len);
            let x = smooth(local / 0.06);
            let d = 1.0 - h.dip * bump(local, 2.0 * h.glide + 0.02);
            v *= d;
            (ps + (ws - ps) * x, pf + (wf - pf) * x, pp + (wp - pp) * x)
        } else {
            (ws, wf, wp)
        };
        let mut force = force * h.force;
        // Into the next note.
        if ends {
            let (rv, rf) = Self::release(&h, n.len - local, n.len);
            v *= rv;
            f *= rf;
        } else if let (Some(m), Some(hn)) = (next, hn) {
            let before = m.start - t;
            let (ov, of) = self.stroke_out(m.how, &hn, before);
            v *= ov;
            f *= of;
            if m.how == Articulation::Martele && before < hn.pinch {
                // The pinch: the weight moves to the coming note's bite on the stopped bow.
                let target = self.bow_for(m, m.start).1 * hn.force * hn.bite;
                let x = smooth((hn.pinch - before) / (0.6 * hn.pinch));
                force = force * f + (target - force * f) * x;
                f = 1.0;
            }
        }
        Gesture {
            pitch_hz: hz,
            bow_speed: Self::direction(notes, i) * speed * h.speed * v,
            bow_force: (force * f).max(0.0),
            bow_position: (place * h.position).clamp(0.03, 0.25),
            vibrato_hz: s.vibrato_hz,
            vibrato_cents: s.vibrato_cents,
            touch: Default::default(),
        }
    }
}

impl Bowing {
    /// The phrase note `i` belongs to: from the first note after a lift (or the part's start)
    /// to the next lift (or the part's end), peaking a little past its middle.
    pub fn phrase(notes: &[BowNote], i: usize) -> Phrase {
        let i = i.min(notes.len().saturating_sub(1));
        let mut a = i;
        while a > 0 && !notes[a - 1].lift {
            a -= 1;
        }
        let mut b = i;
        while b + 1 < notes.len() && !notes[b].lift {
            b += 1;
        }
        let (start, end) = match (notes.get(a), notes.get(b)) {
            (Some(x), Some(y)) => (x.start, y.start + y.len),
            _ => (0.0, 1.0),
        };
        Phrase {
            start,
            len: (end - start).max(1e-3),
            peak: 0.55,
        }
    }

    /// The arm's gesture at `t` as `player` plays it (wander, vibrato onset, settling,
    /// phrasing on top of the arm's strokes).
    pub fn play(&self, notes: &[BowNote], player: &Player, t: f32) -> Gesture {
        if notes.is_empty() {
            return self.gesture(notes, t);
        }
        let i = Self::note_at(notes, t);
        let n = notes[i];
        let note = Note {
            index: i as u32,
            start: n.start,
            len: n.len,
        };
        player.bowed(self.gesture(notes, t), note, &Self::phrase(notes, i), t)
    }

    /// Plays `notes` from `t0` (s) into `out` on `string` and `body`, reading the curves every
    /// [`STEP`] samples. Never allocates.
    pub fn process(
        &self,
        notes: &[BowNote],
        player: &Player,
        t0: f32,
        string: &mut Bowed,
        body: &mut Body,
        out: &mut [f32],
    ) {
        for (j, part) in out.chunks_mut(STEP).enumerate() {
            let t = t0 + (j * STEP) as f32 / SAMPLE_RATE;
            string.process(&self.play(notes, player, t), part);
            body.process(part);
        }
    }

    /// Renders `seconds` of `notes`. For tests and examples: it allocates its output.
    pub fn render(
        &self,
        notes: &[BowNote],
        player: &Player,
        string: &mut Bowed,
        body: &mut Body,
        seconds: f32,
    ) -> Vec<f32> {
        let mut out = vec![0.0; (seconds * SAMPLE_RATE) as usize];
        self.process(notes, player, 0.0, string, body, &mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part() -> [BowNote; 4] {
        let n = |start, how, lift| BowNote {
            pitch_hz: 440.0,
            start,
            len: 0.5,
            level: 0.5,
            how,
            lift,
            plan: None,
        };
        [
            n(0.0, Articulation::Enter, false),
            n(0.5, Articulation::Detache, false),
            n(1.0, Articulation::Slur, false),
            n(1.5, Articulation::Martele, true),
        ]
    }

    #[test]
    fn phrases_run_between_lifts() {
        let mut p = part();
        p[1].lift = true;
        let a = Bowing::phrase(&p, 0);
        assert_eq!((a.start, a.len), (0.0, 1.0));
        let b = Bowing::phrase(&p, 3);
        assert_eq!((b.start, b.len), (1.0, 1.0));
    }

    #[test]
    fn acceleration_rises_and_settles() {
        assert_eq!(accelerate(0.0), 0.0);
        assert_eq!(accelerate(1.0), 1.0);
        assert_eq!(accelerate(2.0), 1.0);
        assert!(accelerate(0.5) > 0.5);
    }

    #[test]
    fn bump_and_bounce_are_bounded() {
        assert_eq!(bump(0.0, 0.1), 1.0);
        assert_eq!(bump(0.06, 0.1), 0.0);
        assert_eq!(bounce(-1.0, 20.0, 0.02), 0.0);
        for i in 0..100 {
            assert!(bounce(i as f32 * 0.001, 24.0, 0.025).abs() <= 1.0);
        }
    }

    #[test]
    fn bows_alternate_except_slurs() {
        let p = part();
        let d: Vec<f32> = (0..4).map(|i| Bowing::direction(&p, i)).collect();
        assert_eq!(d, [1.0, -1.0, -1.0, 1.0]);
    }

    #[test]
    fn a_bow_change_goes_through_zero_speed() {
        let b = Bowing::new(BowSpec::violin(), 1);
        let p = part();
        let at = |t: f32| b.gesture(&p, t).bow_speed;
        assert!(at(0.3) > 0.1);
        assert!(at(0.4999).abs() < 0.02, "{}", at(0.4999));
        assert!(at(0.5001).abs() < 0.02);
        assert!(at(0.7) < -0.1);
    }

    #[test]
    fn martele_weighs_in_before_it_moves() {
        let b = Bowing::new(BowSpec::violin(), 2);
        let p = part();
        let h = b.habits(3, Articulation::Martele);
        let pinch = b.gesture(&p, 1.5 - 0.2 * h.pinch);
        assert!(pinch.bow_speed.abs() < 1e-3, "{}", pinch.bow_speed);
        let held = b.gesture(&p, 1.3);
        assert!(pinch.bow_force > 1.3 * held.bow_force);
    }

    #[test]
    fn the_bow_lifts_and_stays_off() {
        let b = Bowing::new(BowSpec::violin(), 3);
        let p = part();
        assert!(b.gesture(&p, 1.97).bow_force > 0.0);
        assert_eq!(b.gesture(&p, 2.0).bow_force, 0.0);
        assert_eq!(b.gesture(&p, 3.0).bow_force, 0.0);
        assert_eq!(b.gesture(&p, -0.1).bow_force, 0.0);
    }

    #[test]
    fn every_start_differs_and_repeats() {
        let b = Bowing::new(BowSpec::violin(), 4);
        let x: Vec<f32> = (0..16)
            .map(|i| b.habits(i, Articulation::Enter).balance)
            .collect();
        assert!(x.windows(2).all(|w| w[0] != w[1]));
        assert_eq!(
            b.habits(5, Articulation::Enter),
            b.habits(5, Articulation::Enter)
        );
    }

    #[test]
    fn a_slur_glides_to_its_pitch() {
        let b = Bowing::new(BowSpec::violin(), 5);
        let mut p = part();
        p[2].pitch_hz = 660.0;
        let h = b.habits(2, Articulation::Slur);
        let mid = b.gesture(&p, 1.0 + 0.5 * h.glide).pitch_hz;
        assert!(mid > 440.0 && mid < 660.0, "{mid}");
        assert_eq!(b.gesture(&p, 1.2).pitch_hz, 660.0);
    }

    #[test]
    fn a_slower_bow_moves_to_the_bridge_and_keeps_the_window() {
        // Half the speed: half the distance from the bridge, so speed over distance holds.
        let place = sounding_point(0.1, 0.2, 0.1);
        assert!((place - 0.05).abs() < 1e-6, "{place}");
        assert_eq!(sounding_point(0.01, 0.2, 0.1), NEAREST);
        assert_eq!(sounding_point(0.4, 0.2, 0.1), 0.1);
        // Same spot in Schelleng's window: the force goes as speed / place^1.5.
        let f = window_force(0.4, (0.1, 0.05), (0.2, 0.1));
        assert!((f - 0.4 * 0.5 * 2f32.powf(1.5)).abs() < 1e-5, "{f}");
    }

    #[test]
    fn long_strokes_get_a_slower_bow_short_ones_as_written() {
        let arm = Bowing::new(BowSpec::violin(), 1);
        let n = |start, len, how| BowNote {
            pitch_hz: 440.0,
            start,
            len,
            level: 0.8,
            how,
            lift: false,
            plan: None,
        };
        let mut p = [
            n(0.0, 0.5, Articulation::Enter),
            n(0.5, 4.0, Articulation::Legato),
            n(4.5, 2.0, Articulation::Legato),
            n(6.5, 2.0, Articulation::Slur),
        ];
        distribute(&arm, &mut p);
        let (ws, _, wp) = arm.written(0.8);
        let plan = |i: usize| p[i].plan.unwrap();
        assert!((plan(0).speed - ws).abs() < 1e-6);
        assert!((plan(0).position - wp).abs() < 1e-6);
        // Four seconds on one bow: at most a bow's length, nearer the bridge.
        assert!(plan(1).speed * 4.0 <= BOW_LENGTH + 1e-4, "{:?}", plan(1));
        assert!(plan(1).position < wp && plan(1).force > 0.0);
        // The slurred pair shares one bow.
        assert!((plan(2).speed + plan(3).speed) * 2.0 <= BOW_LENGTH + 1e-4);
        // The long note swells into nothing louder: no lean.
        assert_eq!(plan(1).slope, 0.0);
        // The gesture follows the plan.
        let g = arm.gesture(&p, 2.5);
        assert!(g.bow_speed.abs() < 1.1 * plan(1).speed * arm.habits(1, p[1].how).speed);
    }
}
