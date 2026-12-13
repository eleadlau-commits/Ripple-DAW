//! Modulator devices ([`crate::chain::KINDS`] codes 84 to 86): an LFO, an Envelope Follower and
//! a Shaper. Each passes its sound on untouched and works out one value, 0..1, each block; its
//! mappings carry that value to parameters exactly as a rack's macro carries its own (a
//! modulator's [`crate::chain::RackLayout`] maps, macro 0 being its value; see
//! [`crate::chain::FreeChain::drive_over`]). So whatever a macro can reach (any device's numbers,
//! a plug-in's parameters, and whatever else the macro map learns to address), a modulator can
//! move too. The value set in one block moves its targets from the next.
//!
//! The arithmetic is textbook: LFO waves and their tempo sync are the Auto Filter's
//! ([`crate::effects::Shape`], [`crate::effects::synced_phase`]); the follower is a peak
//! detector with separate rise and fall times (one-pole smoothing, U. Zölzer, ed., *DAFX:
//! Digital Audio Effects*, 2nd ed., Wiley 2011, ch. 4 "Nonlinear processing: dynamics"); the
//! Shaper is a looped piecewise-linear curve through its breakpoints.

use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::{synced_phase, Shape};
use crate::fx2::Noise;
use crate::SAMPLE_RATE;

const FS: f32 = SAMPLE_RATE as f32;

pub const LFO: u16 = 84;
pub const FOLLOWER: u16 = 85;
pub const SHAPER: u16 = 86;

pub const LFO_N: usize = 10;
pub const FOLLOWER_N: usize = 6;
/// The Shaper's most breakpoints.
pub const SHAPER_POINTS: usize = 16;
pub const SHAPER_N: usize = 8 + 2 * SHAPER_POINTS;

/// Whether a kind is a modulator (its unit's value drives its mappings).
pub fn is_modulator(code: u16) -> bool {
    crate::chain::kind(code).is_some_and(|k| k.modulator)
}

/// The kinds this file makes (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[
    // Modulators (crate::modulators), codes 84..86.
    KindInfo::new(LFO, "lfo", LFO_N, Role::Audio, |_| {
        Box::<LfoUnit>::default()
    })
    .modulator(),
    KindInfo::new(FOLLOWER, "envFollower", FOLLOWER_N, Role::Audio, |_| {
        Box::<FollowerUnit>::default()
    })
    .modulator(),
    KindInfo::new(SHAPER, "shaper", SHAPER_N, Role::Audio, |_| {
        Box::<ShaperUnit>::default()
    })
    .modulator(),
];

fn clean<const N: usize>(v: &[f32]) -> [f32; N] {
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(v) {
        *o = if x.is_finite() { *x } else { 0.0 };
    }
    out
}

/// A free-running or tempo-synced phase, moved on by a block of `n` frames: where it is after.
fn advance(phase: f64, sync: bool, hz: f32, beats: f32, n: usize, ctx: &Ctx) -> f64 {
    if sync && ctx.clock.playing {
        // On the beat however playback got there: the position at the block's end.
        let quarters = ctx.clock.quarters + n as f64 / ctx.clock.frames_per_beat.max(1.0);
        synced_phase(quarters, beats)
    } else {
        let step = if sync {
            1.0 / (beats.max(1.0 / 64.0) as f64 * ctx.clock.frames_per_beat.max(1.0))
        } else {
            hz.max(0.0) as f64 / FS as f64
        };
        (phase + step * n as f64).rem_euclid(1.0)
    }
}

/// How much of the way a one-pole follower moves towards its target over `n` frames for a
/// time constant of `ms`.
pub fn smoothing(ms: f32, n: usize) -> f32 {
    smoothing_at(ms, n, FS)
}

/// [`smoothing`] at sample rate `fs`.
pub fn smoothing_at(ms: f32, n: usize, fs: f32) -> f32 {
    if ms <= 0.0 {
        1.0
    } else {
        1.0 - (-(n as f32) / (ms * 0.001 * fs)).exp()
    }
}

// ---- LFO ----

/// The LFO's waves: the Auto Filter's six, and a smooth random one.
pub const LFO_WAVES: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LfoSettings {
    pub on: bool,
    /// 0 sine, 1 triangle, 2 saw up, 3 saw down, 4 square, 5 random (stepped), 6 smooth random.
    pub wave: u32,
    pub sync: bool,
    pub hz: f32,
    pub beats: f32,
    /// How far it swings, 0..1 (1: across its mappings' whole ranges).
    pub amount: f32,
    /// Where in its cycle it starts, 0..1.
    pub offset: f32,
    /// Random wobble added to its rate each cycle, 0..1.
    pub jitter: f32,
    /// Glides its value, 0..1 (0 to 500 ms).
    pub smooth: f32,
    pub invert: bool,
}

impl Default for LfoSettings {
    fn default() -> Self {
        Self {
            on: false,
            wave: 0,
            sync: false,
            hz: 1.0,
            beats: 1.0,
            amount: 1.0,
            offset: 0.0,
            jitter: 0.0,
            smooth: 0.0,
            invert: false,
        }
    }
}

impl LfoSettings {
    /// on, wave, sync, rate (Hz), beats, amount, offset, jitter, smooth, invert.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < LFO_N {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            wave: (v[1].max(0.0) as u32).min(LFO_WAVES as u32 - 1),
            sync: v[2] != 0.0,
            hz: v[3].clamp(0.01, 40.0),
            beats: v[4].clamp(1.0 / 16.0, 64.0),
            amount: v[5].clamp(0.0, 1.0),
            offset: v[6].clamp(0.0, 1.0),
            jitter: v[7].clamp(0.0, 1.0),
            smooth: v[8].clamp(0.0, 1.0),
            invert: v[9] != 0.0,
        })
    }

    pub fn to_floats(&self) -> [f32; LFO_N] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            self.wave as f32,
            b(self.sync),
            self.hz,
            self.beats,
            self.amount,
            self.offset,
            self.jitter,
            self.smooth,
            b(self.invert),
        ]
    }
}

/// The LFO's wave at `phase` (0..1), -1..1; the random ones read their held levels (`from` the
/// last cycle's, `to` this one's).
pub fn lfo_wave(wave: u32, phase: f32, from: f32, to: f32) -> f32 {
    match wave {
        5 => to,
        6 => {
            // A cosine glide from the last level to this one over the cycle.
            let t = 0.5 - 0.5 * (std::f32::consts::PI * phase).cos();
            from + (to - from) * t
        }
        w => Shape::from_index(w).at(phase, to),
    }
}

/// The LFO's value 0..1 for a wave value -1..1.
pub fn lfo_value(s: &LfoSettings, wave: f32) -> f32 {
    let w = if s.invert { -wave } else { wave };
    (0.5 + 0.5 * s.amount * w).clamp(0.0, 1.0)
}

#[derive(Debug, Clone)]
pub struct LfoUnit {
    s: LfoSettings,
    phase: f64,
    held: [f32; 2],
    /// This cycle's rate factor (the jitter).
    wobble: f32,
    noise: Noise,
    value: f32,
}

impl Default for LfoUnit {
    fn default() -> Self {
        Self {
            s: LfoSettings::default(),
            phase: 0.0,
            held: [0.0; 2],
            wobble: 1.0,
            noise: Noise(0x0bad_cafe),
            value: 0.5,
        }
    }
}

impl Unit for LfoUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = LfoSettings::from_floats(&clean::<LFO_N>(v)) {
            self.s = s;
        }
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], ctx: &Ctx) {
        let s = self.s;
        let n = l.len();
        let was = self.phase;
        self.phase = advance(self.phase, s.sync, s.hz * self.wobble, s.beats, n, ctx);
        // A new cycle: new random levels and a new wobble.
        let wrapped = if s.sync && ctx.clock.playing {
            self.phase < was
        } else {
            self.phase < was || n as f64 * s.hz as f64 / FS as f64 >= 1.0
        };
        if wrapped {
            self.held = [self.held[1], self.noise.sample()];
            self.wobble = 1.0 + 0.5 * s.jitter * self.noise.sample();
        }
        let p = ((self.phase + s.offset as f64).rem_euclid(1.0)) as f32;
        let target = lfo_value(&s, lfo_wave(s.wave, p, self.held[0], self.held[1]));
        self.value += (target - self.value) * smoothing(500.0 * s.smooth, n);
    }
    fn modulation(&self) -> Option<f32> {
        self.s.on.then_some(self.value)
    }
}

// ---- Envelope Follower ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FollowerSettings {
    pub on: bool,
    /// Gain before it is measured, dB (-24..24).
    pub gain_db: f32,
    pub rise_ms: f32,
    pub fall_ms: f32,
    /// How far it moves, 0..1.
    pub amount: f32,
    /// Louder moves the value down from 1, not up from 0.
    pub invert: bool,
}

impl Default for FollowerSettings {
    fn default() -> Self {
        Self {
            on: false,
            gain_db: 0.0,
            rise_ms: 10.0,
            fall_ms: 200.0,
            amount: 1.0,
            invert: false,
        }
    }
}

impl FollowerSettings {
    /// on, gain (dB), rise (ms), fall (ms), amount, invert.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < FOLLOWER_N {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            gain_db: v[1].clamp(-24.0, 24.0),
            rise_ms: v[2].clamp(0.1, 1000.0),
            fall_ms: v[3].clamp(1.0, 5000.0),
            amount: v[4].clamp(0.0, 1.0),
            invert: v[5] != 0.0,
        })
    }

    pub fn to_floats(&self) -> [f32; FOLLOWER_N] {
        [
            self.on as u32 as f32,
            self.gain_db,
            self.rise_ms,
            self.fall_ms,
            self.amount,
            self.invert as u32 as f32,
        ]
    }
}

/// The follower's value 0..1 for a level (linear, after its gain).
pub fn follower_value(s: &FollowerSettings, level: f32) -> f32 {
    let x = level.clamp(0.0, 1.0) * s.amount;
    if s.invert {
        1.0 - x
    } else {
        x
    }
}

#[derive(Debug, Clone, Default)]
pub struct FollowerUnit {
    s: FollowerSettings,
    level: f32,
    gain: f32,
}

impl Unit for FollowerUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = FollowerSettings::from_floats(&clean::<FOLLOWER_N>(v)) {
            self.s = s;
            self.gain = crate::fx::db_to_gain(s.gain_db);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        let n = l.len();
        let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs())) * self.gain;
        let peak = if peak.is_finite() { peak } else { 0.0 };
        let ms = if peak > self.level {
            self.s.rise_ms
        } else {
            self.s.fall_ms
        };
        self.level += (peak - self.level) * smoothing(ms, n);
        if self.level < 1e-9 {
            self.level = 0.0;
        }
    }
    fn modulation(&self) -> Option<f32> {
        self.s.on.then(|| follower_value(&self.s, self.level))
    }
}

// ---- Shaper ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShaperSettings {
    pub on: bool,
    pub sync: bool,
    pub hz: f32,
    pub beats: f32,
    pub amount: f32,
    pub offset: f32,
    /// How many breakpoints are used (2..=16).
    pub count: usize,
    /// Glides its value, 0..1 (0 to 500 ms).
    pub smooth: f32,
    /// The breakpoints (x 0..1 along the cycle, y 0..1), sorted by x.
    pub points: [(f32, f32); SHAPER_POINTS],
}

impl Default for ShaperSettings {
    fn default() -> Self {
        let mut points = [(1.0, 0.0); SHAPER_POINTS];
        // A ramp up and back down.
        points[0] = (0.0, 0.0);
        points[1] = (0.5, 1.0);
        points[2] = (1.0, 0.0);
        Self {
            on: false,
            sync: true,
            hz: 1.0,
            beats: 4.0,
            amount: 1.0,
            offset: 0.0,
            count: 3,
            smooth: 0.0,
            points,
        }
    }
}

impl ShaperSettings {
    /// on, sync, rate (Hz), beats, amount, offset, count, smooth, then 16 breakpoints as x, y.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < SHAPER_N {
            return None;
        }
        let count = (v[6].max(0.0) as usize).clamp(2, SHAPER_POINTS);
        let mut points = [(1.0f32, 0.0f32); SHAPER_POINTS];
        let mut last = 0.0f32;
        for (k, p) in points.iter_mut().enumerate().take(count) {
            // In order along the cycle, each at or after the one before.
            let x = v[8 + 2 * k].clamp(last, 1.0);
            *p = (x, v[9 + 2 * k].clamp(0.0, 1.0));
            last = x;
        }
        Some(Self {
            on: v[0] != 0.0,
            sync: v[1] != 0.0,
            hz: v[2].clamp(0.01, 40.0),
            beats: v[3].clamp(1.0 / 16.0, 64.0),
            amount: v[4].clamp(0.0, 1.0),
            offset: v[5].clamp(0.0, 1.0),
            count,
            smooth: v[7].clamp(0.0, 1.0),
            points,
        })
    }

    pub fn to_floats(&self) -> [f32; SHAPER_N] {
        let b = |x: bool| x as u32 as f32;
        let mut v = [0.0; SHAPER_N];
        v[..8].copy_from_slice(&[
            b(self.on),
            b(self.sync),
            self.hz,
            self.beats,
            self.amount,
            self.offset,
            self.count as f32,
            self.smooth,
        ]);
        for (k, (x, y)) in self.points.iter().enumerate() {
            v[8 + 2 * k] = *x;
            v[9 + 2 * k] = *y;
        }
        v
    }
}

/// The Shaper's curve at `phase` (0..1): straight lines between its breakpoints, the first
/// level held before the first and the last after the last.
pub fn shape_at(points: &[(f32, f32)], phase: f32) -> f32 {
    let Some(&(x0, y0)) = points.first() else {
        return 0.5;
    };
    if phase <= x0 {
        return y0;
    }
    for w in points.windows(2) {
        let ((xa, ya), (xb, yb)) = (w[0], w[1]);
        if phase <= xb {
            return if xb - xa > 1e-6 {
                ya + (yb - ya) * (phase - xa) / (xb - xa)
            } else {
                yb
            };
        }
    }
    points.last().map_or(0.5, |p| p.1)
}

#[derive(Debug, Clone)]
pub struct ShaperUnit {
    s: ShaperSettings,
    phase: f64,
    value: f32,
}

impl Default for ShaperUnit {
    fn default() -> Self {
        Self {
            s: ShaperSettings::default(),
            phase: 0.0,
            value: 0.5,
        }
    }
}

impl Unit for ShaperUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = ShaperSettings::from_floats(&clean::<SHAPER_N>(v)) {
            self.s = s;
        }
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], ctx: &Ctx) {
        let s = self.s;
        let n = l.len();
        self.phase = advance(self.phase, s.sync, s.hz, s.beats, n, ctx);
        let p = ((self.phase + s.offset as f64).rem_euclid(1.0)) as f32;
        let y = shape_at(&s.points[..s.count], p);
        let target = (0.5 + s.amount * (y - 0.5)).clamp(0.0, 1.0);
        self.value += (target - self.value) * smoothing(500.0 * s.smooth, n);
    }
    fn modulation(&self) -> Option<f32> {
        self.s.on.then_some(self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Clock;

    fn ctx(playing: bool, quarters: f64) -> Ctx<'static> {
        Ctx {
            clock: Clock {
                playing,
                quarters,
                frames_per_beat: 24_000.0,
            },
            keys: [None; crate::chain::SIDECHAINS],
            lookahead: false,
            cpu: None,
            io: crate::external::Io::NONE,
            sample_rate: crate::SAMPLE_RATE as f32,
        }
    }

    fn run(u: &mut dyn Unit, blocks: usize, level: f32) -> Vec<f32> {
        let c = ctx(false, 0.0);
        (0..blocks)
            .map(|_| {
                let mut l = [level; 128];
                let mut r = [level; 128];
                u.process(&mut l, &mut r, &c);
                assert_eq!(l, [level; 128], "the sound passes untouched");
                u.modulation().unwrap()
            })
            .collect()
    }

    #[test]
    fn an_lfo_swings_at_its_rate() {
        let mut u = LfoUnit::default();
        u.set(&LfoSettings::default().to_floats());
        assert_eq!(u.modulation(), None, "off, it moves nothing");
        u.set(
            &LfoSettings {
                on: true,
                hz: 2.0,
                ..Default::default()
            }
            .to_floats(),
        );
        // One second: 375 blocks of 128, two cycles.
        let v = run(&mut u, 375, 0.0);
        let (lo, hi) = v
            .iter()
            .fold((1.0f32, 0.0f32), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!(lo < 0.02 && hi > 0.98, "{lo} {hi}");
        // Crossings of the middle going up: two a second.
        let ups = v.windows(2).filter(|w| w[0] < 0.5 && w[1] >= 0.5).count();
        assert!((1..=3).contains(&ups), "{ups}");
        // Half the amount: half the swing.
        let mut u = LfoUnit::default();
        u.set(
            &LfoSettings {
                on: true,
                hz: 2.0,
                amount: 0.5,
                ..Default::default()
            }
            .to_floats(),
        );
        let v = run(&mut u, 375, 0.0);
        assert!(v.iter().all(|x| (0.24..=0.76).contains(x)));
    }

    #[test]
    fn a_synced_lfo_lands_on_the_beat() {
        let mut u = LfoUnit::default();
        u.set(
            &LfoSettings {
                on: true,
                wave: 2, // saw up
                sync: true,
                beats: 4.0,
                ..Default::default()
            }
            .to_floats(),
        );
        let mut l = [0.0; 128];
        let mut r = [0.0; 128];
        // Two beats into a four-beat cycle: halfway up the saw.
        u.process(&mut l, &mut r, &ctx(true, 2.0 - 128.0 / 24_000.0));
        assert!((u.modulation().unwrap() - 0.5).abs() < 0.01);
        u.process(&mut l, &mut r, &ctx(true, 3.0 - 128.0 / 24_000.0));
        assert!((u.modulation().unwrap() - 0.75).abs() < 0.01);
    }

    #[test]
    fn random_waves_stay_in_range() {
        for wave in [5, 6] {
            let mut u = LfoUnit::default();
            u.set(
                &LfoSettings {
                    on: true,
                    wave,
                    hz: 20.0,
                    jitter: 1.0,
                    ..Default::default()
                }
                .to_floats(),
            );
            let v = run(&mut u, 400, 0.0);
            assert!(v.iter().all(|x| (0.0..=1.0).contains(x)));
            assert!(v.iter().any(|x| (x - v[0]).abs() > 0.05), "it moves");
        }
    }

    #[test]
    fn the_follower_rises_and_falls() {
        let mut u = FollowerUnit::default();
        let s = FollowerSettings {
            on: true,
            rise_ms: 5.0,
            fall_ms: 100.0,
            ..Default::default()
        };
        u.set(&s.to_floats());
        let up = run(&mut u, 40, 0.5);
        assert!((up.last().unwrap() - 0.5).abs() < 0.01);
        // 100 ms after silence: well down, not yet gone.
        let down = run(&mut u, 38, 0.0);
        let v = *down.last().unwrap();
        assert!(v > 0.05 && v < 0.3, "{v}");
        let mut u = FollowerUnit::default();
        u.set(
            &FollowerSettings {
                invert: true,
                gain_db: 6.02,
                ..s
            }
            .to_floats(),
        );
        let v = run(&mut u, 100, 0.5);
        assert!(v.last().unwrap().abs() < 0.01, "inverted, full scale");
    }

    #[test]
    fn the_shaper_follows_its_points() {
        let pts = [(0.0, 0.0), (0.25, 1.0), (1.0, 0.5)];
        assert_eq!(shape_at(&pts, 0.0), 0.0);
        assert!((shape_at(&pts, 0.125) - 0.5).abs() < 1e-6);
        assert!((shape_at(&pts, 0.625) - 0.75).abs() < 1e-6);
        assert_eq!(shape_at(&pts, 1.0), 0.5);
        let s = ShaperSettings {
            on: true,
            ..Default::default()
        };
        assert_eq!(ShaperSettings::from_floats(&s.to_floats()), Some(s));
        let mut u = ShaperUnit::default();
        u.set(&s.to_floats());
        let mut l = [0.0; 128];
        let mut r = [0.0; 128];
        // Synced over 4 beats: at beat 2 the ramp is at its top.
        u.process(&mut l, &mut r, &ctx(true, 2.0 - 128.0 / 24_000.0));
        assert!((u.modulation().unwrap() - 1.0).abs() < 0.01);
    }

    #[test]
    fn unsorted_points_are_put_in_order() {
        let mut v = ShaperSettings::default().to_floats();
        v[6] = 3.0;
        v[8..14].copy_from_slice(&[0.8, 0.2, 0.3, 0.9, 1.0, 0.1]);
        let s = ShaperSettings::from_floats(&v).unwrap();
        assert!(s.points[..3].windows(2).all(|w| w[0].0 <= w[1].0));
    }
}
