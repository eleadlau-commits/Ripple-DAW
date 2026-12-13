//! Transient Shaper: makes the attacks of a sound sharper or softer and its sustain longer or
//! shorter, whatever its level, with the "differential envelope" method of the SPL Transient
//! Designer (published in its manual and in the literature; no code copied):
//! * attacks: a fast envelope follower and one that rises more slowly (`speed`), both falling
//!   alike; while a sound starts the fast one runs ahead, and the gap between them (in dB) is
//!   the attack;
//! * sustain: two followers that rise together, one falling slowly (`length`) and one fast;
//!   after a peak the slow one stays up, and the gap between them is the sustain;
//! * the gain is `attack` times the attack gap plus `sustain` times the sustain gap (in dB),
//!   so it does not depend on the level, unlike a compressor's (J. D. Reiss and A. P.
//!   McPherson, *Audio Effects: Theory, Implementation and Application*, CRC Press 2014,
//!   ch. 6; U. Zölzer (ed.), *DAFX*, 2nd ed., Wiley 2011, ch. 4, on envelope followers).
//!
//! The followers are one-pole peak followers (separate rise and fall coefficients) on the
//! louder channel, so both sides get the same gain and the image holds. With `lookahead` the
//! sound is delayed a little ([`LOOKAHEAD`] frames) while the followers hear it early, so a
//! boost or a cut lands on the very first cycle of a hit (the device reports the latency for
//! delay compensation). With a **sidechain** (the track's sidechain its last number names, as
//! a compressor's) the followers hear that sound instead of the device's own, so another
//! track's hits shape this one (a kick's attack opening up a pad, say): the gain still moves
//! this track's sound. Nothing is allocated: the delay line lives in the device.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, fast_db, fast_gain};
use crate::instrument::InstrumentInfo;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs (`core/devices/transient-shaper.js` has the same).
/// Never change it.
pub const CODE: u16 = 92;
/// Its settings, then the track sidechain it hears (`1 +` its index, 0 its own sound).
pub const FLOATS: usize = TRANSIENT_FLOATS + 1;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/transientShaper.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 92,
    key: "transientShaper",
    name: "Transient Shaper",
    role: crate::chain::Role::Audio,
    about: "Makes attacks sharper or softer, and the sustain after them longer or shorter, whatever the level. A 2 ms lookahead lets it catch the very start of a hit. With a sidechain it listens to other tracks and shapes this one by their hits.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("attack", "Transient attack", -1.0, 1.0, 0.0, "")
            .param("Transient attack"),
        Field::linear("sustain", "Transient sustain", -1.0, 1.0, 0.0, "")
            .param("Transient sustain"),
        Field::log("speed", "Transient speed", 1.0, 100.0, 20.0, "ms")
            .param("Transient speed"),
        Field::log("length", "Transient length", 20.0, 2000.0, 300.0, "ms")
            .param("Transient length"),
        Field::flag("lookahead", "Lookahead", false),
        Field::linear("output", "Transient output", -24.0, 24.0, 0.0, "dB")
            .param("Transient output"),
        Field::linear("mix", "Transient dry/wet", 0.0, 1.0, 1.0, "%")
            .param("Transient dry/wet"),
    ],
    presets: &[
        ("Punchy Drums", &[("attack", Value::Num(0.6)), ("sustain", Value::Num(-0.2))]),
        ("Tight Room", &[("sustain", Value::Num(-0.7)), ("length", Value::Num(200.0))]),
        ("Soft Attack", &[("attack", Value::Num(-0.6)), ("speed", Value::Num(30.0))]),
        ("Long Sustain", &[("sustain", Value::Num(0.6)), ("length", Value::Num(800.0))]),
        ("Snap (lookahead)", &[("attack", Value::Num(0.8)), ("speed", Value::Num(10.0)), ("lookahead", Value::Flag(true))]),
    ],
    check: Check {
        card: "transient",
        heard: &[("attack", Value::Num(-1.0)), ("sustain", Value::Num(-1.0)), ("output", Value::Num(-12.0))],
    },
    round_trip: Some(|v| TransientSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

/// Its kind, with its row in the bench and the speed gate.
pub const KINDS: &[KindInfo] = &[KindInfo::new(
    CODE,
    "transientShaper",
    FLOATS,
    Role::Audio,
    |m| Box::new(TransientUnit(TransientShaper::at_rate(m.sample_rate), None)),
)
.manifest(&MANIFEST)
.bench("Transient Shaper (attack and sustain, lookahead)", || {
    TransientSettings {
        attack: 0.6,
        sustain: -0.4,
        lookahead: true,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// How the free chain runs it. Nothing here allocates, locks or blocks.
#[derive(Default)]
pub struct TransientUnit(TransientShaper, Option<usize>);

impl Unit for TransientUnit {
    fn set(&mut self, v: &[f32]) {
        let v = clean::<FLOATS>(v);
        self.0.set(&TransientSettings::from_floats(&v));
        self.1 = crate::chain::key_at(&v, TRANSIENT_FLOATS);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process_keyed(l, r, ctx.key(self.1));
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.settings().on {
            self.0.latency() as u64 + 2400
        } else {
            0
        }
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
}

// ---- The DSP ----

/// How many numbers [`TransientSettings::from_floats`] reads.
pub const TRANSIENT_FLOATS: usize = 8;
/// The lookahead, frames (2 ms).
pub const LOOKAHEAD: usize = 96;
/// The delay ring (a power of two above the lookahead).
const RING: usize = 128;
/// The most the gain moves either way, dB.
pub const MAX_DB: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransientSettings {
    pub on: bool,
    /// -1 (softer attacks) .. 1 (sharper).
    pub attack: f32,
    /// -1 (shorter sustain, drier) .. 1 (longer, more room).
    pub sustain: f32,
    /// How slowly the slow attack follower rises, ms (1..100): longer catches longer attacks.
    pub speed_ms: f32,
    /// How slowly the sustain follower falls, ms (20..2000).
    pub length_ms: f32,
    pub lookahead: bool,
    /// dB after (-24..24); dry 0 .. wet 1.
    pub output_db: f32,
    pub mix: f32,
}

impl Default for TransientSettings {
    fn default() -> Self {
        Self {
            on: true,
            attack: 0.0,
            sustain: 0.0,
            speed_ms: 20.0,
            length_ms: 300.0,
            lookahead: false,
            output_db: 0.0,
            mix: 1.0,
        }
    }
}

impl TransientSettings {
    /// on, attack, sustain, speed (ms), length (ms), lookahead, output (dB), mix.
    pub fn to_floats(&self) -> [f32; TRANSIENT_FLOATS] {
        [
            if self.on { 1.0 } else { 0.0 },
            self.attack,
            self.sustain,
            self.speed_ms,
            self.length_ms,
            if self.lookahead { 1.0 } else { 0.0 },
            self.output_db,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> TransientSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        TransientSettings {
            on: at(0) >= 0.5,
            attack: at(1).clamp(-1.0, 1.0),
            sustain: at(2).clamp(-1.0, 1.0),
            speed_ms: at(3).clamp(1.0, 100.0),
            length_ms: at(4).clamp(20.0, 2000.0),
            lookahead: at(5) >= 0.5,
            output_db: at(6).clamp(-24.0, 24.0),
            mix: at(7).clamp(0.0, 1.0),
        }
    }
}

/// A one-pole follower's coefficient for a time constant, ms: y += c (x - y).
pub fn follower(ms: f32) -> f32 {
    follower_at(ms, crate::SAMPLE_RATE as f32)
}

/// [`follower`] at sample rate `fs`.
pub fn follower_at(ms: f32, fs: f32) -> f32 {
    1.0 - (-1.0 / (ms.max(0.01) * 0.001 * fs)).exp()
}

/// One step of a peak follower that rises at `up` and falls at `down`.
#[inline]
pub fn follow(y: f32, x: f32, up: f32, down: f32) -> f32 {
    y + if x > y { up } else { down } * (x - y)
}

/// The shaper's gain in dB from its followers (linear levels): `attack` times how far the fast
/// attack follower is over the slow one, plus `sustain` times how far the slow-falling sustain
/// follower is over the fast-falling one; held to ±[`MAX_DB`].
#[inline]
pub fn shaper_db(attack: f32, sustain: f32, att: [f32; 2], sus: [f32; 2]) -> f32 {
    let a = (fast_db(att[0] + 1e-6) - fast_db(att[1] + 1e-6)).max(0.0);
    let s = (fast_db(sus[0] + 1e-6) - fast_db(sus[1] + 1e-6)).max(0.0);
    (attack * a + sustain * s).clamp(-MAX_DB, MAX_DB)
}

#[derive(Debug, Clone)]
pub struct TransientShaper {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: TransientSettings,
    output: f32,
    /// Coefficients: the fast rise, the slow rise, the shared fall of the attack pair, the
    /// sustain's slow fall and its fast fall.
    fast_up: f32,
    slow_up: f32,
    att_down: f32,
    sus_slow: f32,
    sus_fast: f32,
    /// Followers: attack (fast, slow), sustain (slow fall, fast fall).
    att: [f32; 2],
    sus: [f32; 2],
    ring: [[f32; RING]; 2],
    write: usize,
    /// The gain of the last frame, dB (for the meter).
    last_db: f32,
}

impl Default for TransientShaper {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl TransientShaper {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut t = Self {
            fs,
            s: TransientSettings::default(),
            output: 1.0,
            fast_up: 0.0,
            slow_up: 0.0,
            att_down: 0.0,
            sus_slow: 0.0,
            sus_fast: 0.0,
            att: [0.0; 2],
            sus: [0.0; 2],
            ring: [[0.0; RING]; 2],
            write: 0,
            last_db: 0.0,
        };
        t.set(&TransientSettings::default());
        t
    }

    pub fn set(&mut self, s: &TransientSettings) {
        self.s = *s;
        self.output = db_to_gain(s.output_db);
        let fs = self.fs;
        self.fast_up = follower_at(0.2, fs);
        self.slow_up = follower_at(s.speed_ms, fs);
        self.att_down = follower_at(s.speed_ms * 4.0 + 20.0, fs);
        self.sus_slow = follower_at(s.length_ms, fs);
        self.sus_fast = follower_at(15.0, fs);
    }

    pub fn settings(&self) -> &TransientSettings {
        &self.s
    }

    /// Frames the lookahead makes the sound late.
    pub fn latency(&self) -> usize {
        if self.s.on && self.s.lookahead {
            LOOKAHEAD
        } else {
            0
        }
    }

    /// The gain applied to the last frame, dB.
    pub fn gain_db(&self) -> f32 {
        self.last_db
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_keyed(left, right, None);
    }

    /// As [`TransientShaper::process`], its followers hearing `key` (a sidechain's left and
    /// right, at least as long as the block) in place of its own sound when there is one.
    pub fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<(&[f32], &[f32])>,
    ) {
        if !self.s.on {
            self.last_db = 0.0;
            return;
        }
        let n = left.len().min(right.len());
        let s = self.s;
        let late = self.latency();
        let idle = s.attack == 0.0 && s.sustain == 0.0;
        let mut db = 0.0;
        for i in 0..n {
            let (l, r) = (left[i], right[i]);
            let x = match key {
                Some((kl, kr)) => kl.get(i).map_or(0.0, |v| v.abs()).max(kr.get(i).map_or(0.0, |v| v.abs())),
                None => l.abs().max(r.abs()),
            };
            self.att[0] = follow(self.att[0], x, self.fast_up, self.att_down);
            self.att[1] = follow(self.att[1], x, self.slow_up, self.att_down);
            self.sus[0] = follow(self.sus[0], x, self.fast_up, self.sus_slow);
            self.sus[1] = follow(self.sus[1], x, self.fast_up, self.sus_fast);
            let w = self.write;
            self.ring[0][w] = l;
            self.ring[1][w] = r;
            let at = (w + RING - late) & (RING - 1);
            let (dl, dr) = (self.ring[0][at], self.ring[1][at]);
            self.write = (w + 1) & (RING - 1);
            let g = if idle {
                self.output
            } else {
                db = shaper_db(s.attack, s.sustain, self.att, self.sus);
                fast_gain(db) * self.output
            };
            left[i] = dl + s.mix * (dl * g - dl);
            right[i] = dr + s.mix * (dr * g - dr);
        }
        for y in self.att.iter_mut().chain(self.sus.iter_mut()) {
            if !y.is_finite() || *y < 1e-20 {
                *y = 0.0;
            }
        }
        self.last_db = db;
    }
}

#[cfg(test)]
const FS: f32 = crate::SAMPLE_RATE as f32;

#[cfg(test)]
mod tests {
    use super::*;

    /// Decaying 200 Hz hits every quarter second.
    fn hits(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = (i % 12_000) as f32 / FS;
                0.8 * (-t * 12.0).exp() * (std::f32::consts::TAU * 200.0 * t).sin()
            })
            .collect()
    }

    fn run(s: TransientSettings, x: &[f32]) -> (Vec<f32>, TransientShaper) {
        let mut t = TransientShaper::default();
        t.set(&s);
        let mut l = x.to_vec();
        let mut r = x.to_vec();
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            t.process(bl, br);
        }
        (l, t)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// The level of the first 5 ms of each hit, and of 60..200 ms after it.
    fn head_and_tail(y: &[f32], late: usize) -> (f32, f32) {
        let (mut h, mut t) = (0.0, 0.0);
        for k in 1..4 {
            let s = k * 12_000 + late;
            h += rms(&y[s..s + 240]);
            t += rms(&y[s + 2880..s + 9600]);
        }
        (h, t)
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = TransientSettings {
            attack: 0.5,
            sustain: -0.25,
            lookahead: true,
            ..TransientSettings::default()
        };
        assert_eq!(TransientSettings::from_floats(&s.to_floats()), s);
        let w = TransientSettings::from_floats(&[1.0, 3.0, -3.0, 0.0, 1e6, f32::NAN]);
        assert_eq!((w.attack, w.sustain), (1.0, -1.0));
        assert_eq!((w.speed_ms, w.length_ms), (1.0, 2000.0));
        assert!(!w.lookahead);
    }

    #[test]
    fn the_gain_follows_the_gaps_and_is_held() {
        assert_eq!(shaper_db(1.0, 1.0, [0.5, 0.5], [0.5, 0.5]), 0.0);
        let g = shaper_db(1.0, 0.0, [1.0, 0.5], [0.5, 0.5]);
        assert!((g - 6.02).abs() < 0.05);
        assert!((shaper_db(-1.0, 0.0, [1.0, 0.5], [0.5, 0.5]) + 6.02).abs() < 0.05);
        assert_eq!(shaper_db(1.0, 0.0, [1.0, 1e-9], [0.0, 0.0]), MAX_DB);
        // A follower rises fast and falls slowly when told to.
        let up = follower(1.0);
        let down = follower(100.0);
        let y = follow(0.0, 1.0, up, down);
        assert!(y > 0.01);
        assert!(follow(1.0, 0.0, up, down) > 0.99);
    }

    #[test]
    fn neutral_settings_pass_the_sound_unchanged() {
        let x = hits(48_000);
        let (y, _) = run(TransientSettings::default(), &x);
        assert_eq!(x, y);
        let (y, t) = run(
            TransientSettings {
                on: false,
                attack: 1.0,
                lookahead: true,
                ..TransientSettings::default()
            },
            &x,
        );
        assert_eq!(x, y);
        assert_eq!(t.latency(), 0);
    }

    #[test]
    fn attack_sharpens_and_softens_the_start_of_hits() {
        let x = hits(60_000);
        let (h0, _) = head_and_tail(&x, 0);
        let (sharp, _) = run(
            TransientSettings {
                attack: 1.0,
                ..TransientSettings::default()
            },
            &x,
        );
        let (soft, _) = run(
            TransientSettings {
                attack: -1.0,
                ..TransientSettings::default()
            },
            &x,
        );
        let (hs, _) = head_and_tail(&sharp, 0);
        let (hf, _) = head_and_tail(&soft, 0);
        assert!(hs > h0 * 1.3, "{h0} {hs}");
        assert!(hf < h0 * 0.8, "{h0} {hf}");
    }

    #[test]
    fn sustain_lengthens_and_shortens_the_tails() {
        let x = hits(60_000);
        let (_, t0) = head_and_tail(&x, 0);
        let (long, _) = run(
            TransientSettings {
                sustain: 1.0,
                ..TransientSettings::default()
            },
            &x,
        );
        let (short, _) = run(
            TransientSettings {
                sustain: -1.0,
                ..TransientSettings::default()
            },
            &x,
        );
        let (_, tl) = head_and_tail(&long, 0);
        let (_, ts) = head_and_tail(&short, 0);
        assert!(tl > t0 * 1.5, "{t0} {tl}");
        assert!(ts < t0 * 0.6, "{t0} {ts}");
    }

    #[test]
    fn lookahead_delays_the_sound_and_catches_the_first_cycle() {
        let x = hits(60_000);
        let s = TransientSettings {
            attack: 1.0,
            lookahead: true,
            ..TransientSettings::default()
        };
        let (y, t) = run(s, &x);
        assert_eq!(t.latency(), LOOKAHEAD);
        // Fully dry is the input, delayed.
        let (dry, _) = run(TransientSettings { mix: 0.0, ..s }, &x);
        assert_eq!(dry[LOOKAHEAD + 500], x[500]);
        // The first millisecond is boosted more with lookahead than without.
        let (plain, _) = run(
            TransientSettings {
                lookahead: false,
                ..s
            },
            &x,
        );
        let first = |y: &[f32], late: usize| rms(&y[12_000 + late..12_000 + late + 48]);
        assert!(first(&y, LOOKAHEAD) > first(&plain, 0) * 1.1);
    }

    #[test]
    fn a_sidechain_shapes_the_sound_by_another_tracks_hits() {
        // A steady tone shaped by itself has no attacks to find: little changes.
        let tone: Vec<f32> = (0..60_000)
            .map(|i| 0.3 * (std::f32::consts::TAU * 330.0 * i as f32 / FS).sin())
            .collect();
        let s = TransientSettings {
            attack: 1.0,
            ..TransientSettings::default()
        };
        let (own, _) = run(s, &tone);
        let lift = |y: &[f32]| {
            let mut most = 0.0f32;
            for k in 1..4 {
                let at = k * 12_000;
                most = most.max(rms(&y[at..at + 240]) / rms(&tone[at..at + 240]));
            }
            most
        };
        let alone = lift(&own[..]);
        // Keyed by drum hits, the tone is lifted where each hit starts.
        let key = hits(60_000);
        let mut t = TransientShaper::default();
        t.set(&s);
        let (mut l, mut r) = (tone.clone(), tone.clone());
        for ((bl, br), k) in l.chunks_mut(128).zip(r.chunks_mut(128)).zip(key.chunks(128)) {
            t.process_keyed(bl, br, Some((k, k)));
        }
        assert!(lift(&l) > alone * 1.3, "{} {alone}", lift(&l));
        // The unit reads its sidechain from its last number.
        let mut u = TransientUnit::default();
        let mut v = s.to_floats().to_vec();
        v.push(2.0);
        u.set(&v);
        assert_eq!(u.1, Some(1));
        u.set(&s.to_floats());
        assert_eq!(u.1, None);
    }

    #[test]
    fn a_track_of_shaping_runs_fast_enough() {
        let mut t = TransientShaper::default();
        t.set(&TransientSettings {
            attack: 0.5,
            sustain: 0.5,
            lookahead: true,
            ..TransientSettings::default()
        });
        let x = hits(128);
        let (mut l, mut r) = (x.clone(), x);
        let start = std::time::Instant::now();
        for _ in 0..375 {
            t.process(&mut l, &mut r);
        }
        assert!(start.elapsed().as_secs_f64() < 1.0);
    }
}
