//! Auto Pan: two LFOs move the left and right levels. Half a cycle apart (phase 180°) they pan
//! the sound from side to side; together (phase 0°) they make a tremolo. The LFO runs free in
//! Hz or locks to the song as a note value (it lands on the beat however playback got there),
//! with an offset, six waves ([`crate::effects::Shape`]), a shape control that pushes the wave
//! towards a square, and invert.
//!
//! The levels follow a sine law, so a full pan crosses the middle at -3 dB (equal power) rather
//! than the -6 dB dip of a linear crossfade (the constant-power pan law; e.g. C. Roads, *The
//! Computer Music Tutorial*, MIT Press 1996, "Spatialization"). The LFO is worked out every
//! [`STEP`] frames and drawn straight between (it moves at most 40 times a second), and the
//! levels glide over about a millisecond so square and random waves don't click.
//!
//! **The reference device.** Everything the engine knows of Auto Pan is in this file: the DSP,
//! its [`Unit`] (how the free chain runs it) and its [`KINDS`] entry, listed in the device
//! registry ([`crate::kinds`]) by one line. The page's side is one module too
//! (`core/devices/auto-pan.js`). `docs/devices.md` walks through it.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::effects::{synced_phase, Clock, Shape};
use ripple_dsp::lfo::lfo_step_at;
use crate::instrument::InstrumentInfo;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs (`core/devices/auto-pan.js` has the same). Never
/// change it.
pub const CODE: u16 = 22;
/// How many numbers its settings take (the page's `layout`, in [`AutoPanSettings::from_floats`]
/// order).
pub const FLOATS: usize = AUTO_PAN_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/autoPan.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 22,
    key: "autoPan",
    name: "Auto Pan",
    role: crate::chain::Role::Audio,
    about: "Moves the sound between left and right with two LFOs, one for each side. Amount sets how deep it goes, and Sync puts the rate on the song’s beat. Phase sets how far apart the two sides move: at 0 both move together, which makes a tremolo. Push squares the wave off for a harder switch.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("amount", "Amount", 0.0, 1.0, 0.5, "%")
            .param("Auto Pan amount"),
        Field::choice("shape", "Shape", &["sine", "triangle", "sawUp", "sawDown", "square", "random"], 0),
        Field::flag("sync", "Sync", true),
        Field::log("rate", "Rate", 0.01, 40.0, 1.0, "Hz")
            .param("Auto Pan rate"),
        Field::linear("beats", "Beats", 0.03125, 16.0, 1.0, ""),
        Field::linear("phase", "Phase", 0.0, 360.0, 180.0, "°")
            .param("Auto Pan phase"),
        Field::linear("offset", "Offset", 0.0, 360.0, 0.0, "°")
            .param("Auto Pan offset"),
        Field::linear("push", "Push", 0.0, 1.0, 0.0, "%")
            .param("Auto Pan shape"),
        Field::flag("invert", "Invert", false),
    ],
    presets: &[
        ("Eighth Note Pan", &[("beats", Value::Num(0.5)), ("amount", Value::Num(0.8))]),
        ("Slow Wide Pan", &[("sync", Value::Flag(false)), ("rate", Value::Num(0.25)), ("amount", Value::Num(1.0))]),
        ("Tremolo Sixteenths", &[("beats", Value::Num(0.25)), ("phase", Value::Num(0.0)), ("shape", Value::Name("square")), ("push", Value::Num(0.3)), ("amount", Value::Num(0.7))]),
        ("Random Pan", &[("beats", Value::Num(0.25)), ("shape", Value::Name("random")), ("amount", Value::Num(0.6))]),
    ],
    check: Check {
        card: "autopan",
        heard: &[("amount", Value::Num(1.0)), ("sync", Value::Flag(false)), ("rate", Value::Num(0.01)), ("offset", Value::Num(270.0)), ("phase", Value::Num(0.0))],
    },
    round_trip: Some(|v| AutoPanSettings::from_floats(v).map(|s| s.to_floats().to_vec()).unwrap_or_default()),
    ..Manifest::NONE
};

/// Its kind: code, the page's `kind` name, numbers, role, and how to make one (control side).
/// With its row in the bench and the speed gate.
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "autoPan", FLOATS, Role::Audio, |m| {
    Box::new(AutoPanUnit(AutoPan::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Auto Pan (synced square, pushed)", || {
    AutoPanSettings {
        on: true,
        amount: 1.0,
        shape: Shape::Square,
        push: 0.5,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// How the free chain runs it: `set` reads the numbers (made finite), `process` runs a block in
/// place. Nothing here allocates, locks or blocks.
#[derive(Default)]
pub struct AutoPanUnit(AutoPan);

impl Unit for AutoPanUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = AutoPanSettings::from_floats(&clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
}

// ---- The DSP ----

/// How many numbers [`AutoPanSettings::from_floats`] reads.
pub const AUTO_PAN_FLOATS: usize = 10;
/// Frames between the LFO's worked-out points.
const STEP: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoPanSettings {
    pub on: bool,
    /// How far the levels move, 0..1.
    pub amount: f32,
    pub shape: Shape,
    /// The rate is a note value of the tempo (`beats`), not Hz.
    pub sync: bool,
    pub rate: f32,
    pub beats: f32,
    /// The right LFO's lead over the left, degrees (180: panning, 0: tremolo).
    pub phase: f32,
    /// Where in its cycle the LFO is on the beat, degrees.
    pub offset: f32,
    /// Pushes the wave towards a square, 0..1.
    pub push: f32,
    /// Turns the wave upside down.
    pub invert: bool,
}

impl Default for AutoPanSettings {
    fn default() -> Self {
        Self {
            on: false,
            amount: 0.5,
            shape: Shape::Sine,
            sync: true,
            rate: 1.0,
            beats: 1.0,
            phase: 180.0,
            offset: 0.0,
            push: 0.0,
            invert: false,
        }
    }
}

impl AutoPanSettings {
    /// on, amount, wave (sine triangle sawUp sawDown square random), sync, rate (Hz), beats,
    /// phase (°), offset (°), shape, invert.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < AUTO_PAN_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            amount: v[1].clamp(0.0, 1.0),
            shape: Shape::from_index(v[2].max(0.0) as u32),
            sync: v[3] != 0.0,
            rate: v[4].clamp(0.01, 40.0),
            beats: v[5].clamp(1.0 / 32.0, 16.0),
            phase: v[6].clamp(0.0, 360.0),
            offset: v[7].clamp(0.0, 360.0),
            push: v[8].clamp(0.0, 1.0),
            invert: v[9] != 0.0,
        })
    }

    pub fn to_floats(&self) -> [f32; AUTO_PAN_FLOATS] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            self.amount,
            Shape::ALL
                .iter()
                .position(|s| *s == self.shape)
                .unwrap_or(0) as f32,
            b(self.sync),
            self.rate,
            self.beats,
            self.phase,
            self.offset,
            self.push,
            b(self.invert),
        ]
    }
}

/// A wave value (-1..1) pushed towards a square by `push` (0..1): a soft clip whose gain grows
/// with it, normalised so the peaks stay at ±1.
#[inline]
pub fn pushed(w: f32, push: f32) -> f32 {
    if push <= 0.0 {
        return w;
    }
    let k = 1.0 + 24.0 * push * push;
    (k * w).tanh() / k.tanh()
}

/// One side's level for an LFO value `w` (-1..1) moving it by `amount`: 1 at the top of the
/// wave, `cos(π/2·amount)` at the bottom, along a sine law.
#[inline]
pub fn side_gain(w: f32, amount: f32) -> f32 {
    let depth = amount * 0.5 * (1.0 - w); // 0 (top) .. amount (bottom)
    (std::f32::consts::FRAC_PI_2 * (1.0 - depth)).sin()
}

#[derive(Debug, Clone, Copy)]
pub struct AutoPan {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: AutoPanSettings,
    /// The LFO's phase (cycles) and the random wave's held levels and generator.
    phase: f64,
    held: [f32; 2],
    seed: u32,
    /// The levels in use (they glide to the wave's).
    gain: [f32; 2],
    /// The wave at the last worked-out point, per side.
    last: [f32; 2],
    fresh: bool,
}

impl Default for AutoPan {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: AutoPanSettings::default(),
            phase: 0.0,
            held: [1.0, -1.0],
            seed: 0x6c07_8965,
            gain: [1.0; 2],
            last: [1.0; 2],
            fresh: true,
        }
    }
}

impl AutoPan {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    pub fn set(&mut self, s: &AutoPanSettings) {
        self.s = *s;
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    fn random(&mut self) -> f32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// Both sides' wave values at the LFO's phase now.
    fn wave(&self) -> [f32; 2] {
        let s = &self.s;
        let base = self.phase + s.offset as f64 / 360.0;
        let sides = [base, base + s.phase as f64 / 360.0];
        let mut out = [0.0; 2];
        for (c, p) in sides.iter().enumerate() {
            let w = pushed(s.shape.at(p.fract() as f32, self.held[c]), s.push);
            out[c] = if s.invert { -w } else { w };
        }
        out
    }

    /// Moves the LFO on `step` cycles, drawing new random levels where a side's cycle turns.
    fn advance(&mut self, step: f64) {
        let s = self.s;
        if s.shape == Shape::Random {
            let base = self.phase + s.offset as f64 / 360.0;
            for (c, off) in [0.0, s.phase as f64 / 360.0].into_iter().enumerate() {
                let p = base + off;
                if (p + step).floor() != p.floor() {
                    self.held[c] = self.random();
                }
            }
        }
        self.phase = (self.phase + step).rem_euclid(1.0);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            self.fresh = true;
            return;
        }
        let s = self.s;
        if s.sync && clock.playing {
            self.phase = synced_phase(clock.quarters, s.beats);
        }
        let step = lfo_step_at(s.sync, s.rate, s.beats, clock.frames_per_beat, self.fs);
        if self.fresh {
            let w = self.wave();
            self.last = w;
            self.gain = [side_gain(w[0], s.amount), side_gain(w[1], s.amount)];
            self.fresh = false;
        }
        // Levels glide with a time constant of about a millisecond.
        let glide = 1.0 - (-1.0 / (0.001 * self.fs)).exp();
        let n = left.len().min(right.len());
        let mut i = 0;
        while i < n {
            let len = STEP.min(n - i);
            self.advance(step * len as f64);
            let next = self.wave();
            // The levels at the two points, drawn straight between (a sine per point, not per
            // frame).
            let from = [
                side_gain(self.last[0], s.amount),
                side_gain(self.last[1], s.amount),
            ];
            let to = [side_gain(next[0], s.amount), side_gain(next[1], s.amount)];
            let inv = 1.0 / len as f32;
            let dl = (to[0] - from[0]) * inv;
            let dr = (to[1] - from[1]) * inv;
            let [mut gl, mut gr] = self.gain;
            let (mut tl, mut tr) = (from[0], from[1]);
            for k in 0..len {
                tl += dl;
                tr += dr;
                gl += glide * (tl - gl);
                gr += glide * (tr - gr);
                left[i + k] *= gl;
                right[i + k] *= gr;
            }
            // Gliding towards silence must not crawl into denormals.
            for g in [&mut gl, &mut gr] {
                if *g < 1e-9 {
                    *g = 0.0;
                }
            }
            self.gain = [gl, gr];
            self.last = next;
            i += len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(playing: bool, quarters: f64) -> Clock {
        Clock {
            playing,
            quarters,
            frames_per_beat: 24_000.0,
        }
    }

    #[test]
    fn levels_follow_a_sine_law() {
        assert_eq!(side_gain(1.0, 1.0), 1.0);
        assert!(side_gain(-1.0, 1.0).abs() < 1e-6);
        // Half way: -3 dB.
        assert!((side_gain(0.0, 1.0) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        // No amount: no change.
        assert_eq!(side_gain(-1.0, 0.0), 1.0);
    }

    #[test]
    fn push_squares_the_wave_and_keeps_its_peaks() {
        assert_eq!(pushed(0.3, 0.0), 0.3);
        assert!((pushed(1.0, 1.0) - 1.0).abs() < 1e-6);
        assert!(pushed(0.3, 1.0) > 0.95);
        assert!(pushed(-0.3, 0.5) < -0.3);
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let s = AutoPanSettings {
            on: true,
            shape: Shape::Square,
            beats: 0.5,
            invert: true,
            ..Default::default()
        };
        assert_eq!(AutoPanSettings::from_floats(&s.to_floats()), Some(s));
    }

    /// The left and right levels over `frames` of constant input.
    fn run(s: AutoPanSettings, c: Clock, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut p = AutoPan::default();
        p.set(&s);
        let mut l = vec![1.0; frames];
        let mut r = vec![1.0; frames];
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            p.process(bl, br, &c);
        }
        (l, r)
    }

    #[test]
    fn panning_moves_the_sides_in_turn_and_tremolo_together() {
        let s = AutoPanSettings {
            on: true,
            amount: 1.0,
            sync: false,
            rate: 4.0,
            ..Default::default()
        };
        let (l, r) = run(s, clock(false, 0.0), 24_000);
        // At 4 Hz a quarter cycle is 3000 frames: the sine is at its top (left up, right down).
        assert!(l[3000] > 0.99 && r[3000] < 0.05, "{} {}", l[3000], r[3000]);
        assert!(l[9000] < 0.05 && r[9000] > 0.99, "{} {}", l[9000], r[9000]);
        let (l, r) = run(
            AutoPanSettings { phase: 0.0, ..s },
            clock(false, 0.0),
            24_000,
        );
        for i in (0..24_000).step_by(997) {
            assert!((l[i] - r[i]).abs() < 1e-5);
        }
        assert!(l[9000] < 0.05);
    }

    #[test]
    fn a_synced_lfo_lands_on_the_beat() {
        // One cycle a beat, square: the first half of each beat is up on the left.
        let s = AutoPanSettings {
            on: true,
            amount: 1.0,
            shape: Shape::Square,
            sync: true,
            beats: 1.0,
            ..Default::default()
        };
        // Starting a quarter beat in, playing: the wave is a quarter in too (still up).
        let mut p = AutoPan::default();
        p.set(&s);
        let mut l = vec![1.0; 128];
        let mut r = vec![1.0; 128];
        p.process(&mut l, &mut r, &clock(true, 0.25));
        assert!(l[127] > 0.99 && r[127] < 0.01);
        // At 0.75 beats it is down on the left, wherever it was before.
        let mut l = vec![1.0; 256];
        let mut r = vec![1.0; 256];
        p.process(&mut l, &mut r, &clock(true, 0.75));
        assert!(l[255] < 0.01 && r[255] > 0.99, "{} {}", l[255], r[255]);
        // An offset of half a cycle turns it round.
        let mut p = AutoPan::default();
        p.set(&AutoPanSettings { offset: 180.0, ..s });
        let mut l = vec![1.0; 256];
        let mut r = vec![1.0; 256];
        p.process(&mut l, &mut r, &clock(true, 0.25));
        assert!(l[255] < 0.01);
    }

    #[test]
    fn square_edges_glide_instead_of_clicking() {
        let s = AutoPanSettings {
            on: true,
            amount: 1.0,
            shape: Shape::Square,
            sync: false,
            rate: 10.0,
            ..Default::default()
        };
        let (l, _) = run(s, clock(false, 0.0), 9600);
        let worst = l
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(worst < 0.05, "largest step {worst}");
    }

    #[test]
    fn off_passes_the_sound_untouched() {
        let (l, r) = run(AutoPanSettings::default(), clock(true, 0.0), 512);
        assert!(l.iter().chain(&r).all(|&x| x == 1.0));
    }
}
