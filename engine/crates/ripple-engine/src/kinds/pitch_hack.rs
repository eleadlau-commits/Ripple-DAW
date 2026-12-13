//! Pitch Hack: a delay whose echoes are cut into grains, each transposed, sometimes jumped by
//! an interval and sometimes played backwards. Time is the delay (ms or a note value) and also
//! sets each grain's length (up to 300 ms); Transpose moves every grain; Random is the chance a
//! grain is moved by Interval as well; Reverse is the chance a grain plays backwards; Feedback
//! sends the echoes round again (transposed again each time).
//!
//! The grains overlap by half under triangle windows that sum to one, each read from the delay
//! ring at its own speed and direction, starting far enough back that a grain playing faster
//! never catches up with what is being written. The random choices are made at each grain's
//! start by a seeded generator.
//!
//! Sources (published; no code copied): the controls follow the "Pitch Hack" section of
//! Ableton's public Live 12 manual (Creative Extensions); granular pitch shifting from a delay
//! line as in C. Roads, *Microsound*, MIT Press 2001, ch. 5, and Zölzer (ed.), *DAFX*, 2nd ed.,
//! ch. 6.
//!
//! Its rings are made with the device; nothing is allocated after.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx2::{flush, read_ring, Noise};
use crate::instrument::InstrumentInfo;
use ripple_dsp::interp::scale_frames;
use crate::kinds::pitch_loop::ratio;

/// Its code: saved by the page in songs (`core/devices/pitch-hack.js` has the same). Never
/// change it.
pub const CODE: u16 = 73;
pub const FLOATS: usize = PITCH_HACK_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/pitchHack.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 73,
    key: "pitchHack",
    name: "Pitch Hack",
    role: crate::chain::Role::Audio,
    about: "A delay whose echoes are cut into grains and transposed. Random sometimes jumps an echo by an interval, and Reverse sometimes plays one backwards. Feedback turns a single note into a rising or falling trail.",
    fields: &[
        Field::flag("on", "On", true),
        Field::flag("sync", "Sync", true),
        Field::linear("beats", "Beats", 0.03125, 4.0, 0.5, ""),
        Field::linear("ms", "Ms", 10.0, 2000.0, 250.0, ""),
        Field::linear("transpose", "Transpose", -36.0, 36.0, 0.0, "st")
            .param("Pitch Hack transpose"),
        Field::linear("interval", "Interval", -24.0, 24.0, 12.0, "st")
            .param("Pitch Hack interval"),
        Field::linear("random", "Random", 0.0, 1.0, 0.0, "%")
            .param("Pitch Hack random"),
        Field::linear("reverse", "Reverse", 0.0, 1.0, 0.0, "%")
            .param("Pitch Hack reverse"),
        Field::linear("feedback", "Feedback", 0.0, 0.95, 0.3, "")
            .param("Pitch Hack feedback"),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 0.5, "%")
            .param("Pitch Hack dry/wet"),
    ],
    presets: &[
        ("Octave Scatter", &[("random", Value::Num(0.5)), ("interval", Value::Num(12.0)), ("feedback", Value::Num(0.5))]),
        ("Backwards Echo", &[("reverse", Value::Num(1.0)), ("beats", Value::Num(0.75))]),
        ("Fifth Climb", &[("transpose", Value::Num(7.0)), ("feedback", Value::Num(0.6))]),
        ("Glitch Grains", &[("sync", Value::Flag(true)), ("beats", Value::Num(0.125)), ("random", Value::Num(0.7)), ("reverse", Value::Num(0.4)), ("interval", Value::Num(-12.0))]),
    ],
    check: Check {
        card: "pitch-hack",
        heard: &[("mix", Value::Num(1.0)), ("sync", Value::Flag(false)), ("ms", Value::Num(2000.0))],
    },
    round_trip: Some(|v| PitchHackSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "pitchHack", FLOATS, Role::Audio, |m| {
    Box::new(PitchHackUnit(PitchHack::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Pitch Hack (octave jumps, half reversed, feedback)", || {
    PitchHackSettings {
        random: 0.5,
        reverse: 0.5,
        feedback: 0.5,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub struct PitchHackUnit(PitchHack);

impl Unit for PitchHackUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&PitchHackSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, ctx.clock.frames_per_beat);
    }
    fn tail(&self, frames_per_beat: f64) -> u64 {
        let s = &self.0.s;
        if !s.on {
            return 0;
        }
        let fs = self.0.fs;
        let d = s.delay_frames(frames_per_beat, fs) as f64 + scale_frames(GRAIN_MOST as f64, fs);
        let fb = s.feedback as f64;
        let repeats = if fb > 0.001 { (-3.0 / fb.log10()).ceil() } else { 1.0 };
        (d * (repeats + 1.0)).min(fs as f64 * 30.0) as u64
    }
}

// ---- Settings ----

pub const PITCH_HACK_FLOATS: usize = 10;
const RING: usize = 262_144;
/// The longest delay and grain, and the shortest grain, frames at the standard rate (2 s,
/// 300 ms, 20 ms; [`scale_frames`] gives them at another rate).
const MOST: f32 = 96_000.0;
const GRAIN_MOST: usize = 14_400;
const GRAIN_LEAST: usize = 960;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitchHackSettings {
    pub on: bool,
    pub sync: bool,
    pub beats: f32,
    pub ms: f32,
    /// Semitones (-36..36).
    pub transpose: f32,
    /// Semitones (-24..24), added to a grain at chance `random`.
    pub interval: f32,
    pub random: f32,
    /// The chance a grain plays backwards.
    pub reverse: f32,
    pub feedback: f32,
    pub mix: f32,
}

impl Default for PitchHackSettings {
    fn default() -> Self {
        Self {
            on: true,
            sync: true,
            beats: 0.5,
            ms: 250.0,
            transpose: 0.0,
            interval: 12.0,
            random: 0.0,
            reverse: 0.0,
            feedback: 0.3,
            mix: 0.5,
        }
    }
}

impl PitchHackSettings {
    /// on, sync, beats, ms, transpose, interval, random, reverse, feedback, mix.
    pub fn to_floats(&self) -> [f32; PITCH_HACK_FLOATS] {
        [
            self.on as u32 as f32,
            self.sync as u32 as f32,
            self.beats,
            self.ms,
            self.transpose,
            self.interval,
            self.random,
            self.reverse,
            self.feedback,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            sync: at(1) >= 0.5,
            beats: at(2).clamp(1.0 / 32.0, 4.0),
            ms: at(3).clamp(10.0, 2000.0),
            transpose: at(4).clamp(-36.0, 36.0),
            interval: at(5).clamp(-24.0, 24.0),
            random: at(6).clamp(0.0, 1.0),
            reverse: at(7).clamp(0.0, 1.0),
            feedback: at(8).clamp(0.0, 0.95),
            mix: at(9).clamp(0.0, 1.0),
        }
    }

    /// The delay, frames at a beat of `frames_per_beat` and sample rate `fs`.
    pub fn delay_frames(&self, frames_per_beat: f64, fs: f32) -> f32 {
        let d = if self.sync {
            self.beats * frames_per_beat as f32
        } else {
            self.ms * 0.001 * fs
        };
        d.clamp(
            scale_frames(GRAIN_LEAST as f64, fs) as f32,
            scale_frames(MOST as f64, fs) as f32,
        )
    }
}

// ---- Pure arithmetic ----

/// A grain's length for a delay, frames at sample rate `fs`.
pub fn grain_frames(delay: f32, fs: f32) -> usize {
    (delay as usize).clamp(
        scale_frames(GRAIN_LEAST as f64, fs) as usize,
        scale_frames(GRAIN_MOST as f64, fs) as usize,
    )
}

/// Where a grain starts reading (frames behind the write) and how far back it moves each
/// frame, for its ratio, direction and length: it never reads closer than `delay`.
pub fn grain_path(delay: f32, ratio: f32, reverse: bool, len: usize) -> (f32, f32) {
    if reverse {
        // Read backwards: it falls behind by 1 + ratio a frame.
        (delay, 1.0 + ratio)
    } else {
        // Forwards: it gains on the write by ratio - 1 a frame.
        (delay + (ratio - 1.0).max(0.0) * len as f32, 1.0 - ratio)
    }
}

// ---- The DSP ----

#[derive(Debug, Clone, Copy, Default)]
struct Grain {
    /// Frames into the grain, its length, where it reads (frames back) and how that moves.
    at: usize,
    len: usize,
    back: f32,
    step: f32,
}

pub struct PitchHack {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: PitchHackSettings,
    ring: [Box<[f32]>; 2],
    write: usize,
    grains: [Grain; 2],
    /// Frames to the next grain start.
    next: usize,
    which: usize,
    rng: Noise,
    last: [f32; 2],
}

impl PitchHack {
    /// Makes its rings at the standard rate (allocates: control side).
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// Makes its rings for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let ring = ripple_dsp::interp::ring_for(RING, fs);
        Self {
            fs,
            s: PitchHackSettings::default(),
            ring: [vec![0.0; ring].into_boxed_slice(), vec![0.0; ring].into_boxed_slice()],
            write: 0,
            grains: [Grain::default(); 2],
            next: 0,
            which: 0,
            rng: Noise(0x9a7c_4ac0),
            last: [0.0; 2],
        }
    }

    pub fn set(&mut self, s: &PitchHackSettings) {
        if s.on && !self.s.on {
            for r in &mut self.ring {
                r.fill(0.0);
            }
            self.grains = [Grain::default(); 2];
            self.last = [0.0; 2];
        }
        self.s = *s;
    }

    fn chance(&mut self, p: f32) -> bool {
        p > 0.0 && (0.5 + 0.5 * self.rng.sample()) < p
    }

    fn start_grain(&mut self, delay: f32) {
        let s = self.s;
        let jump = self.chance(s.random);
        let semis = (s.transpose + if jump { s.interval } else { 0.0 }).clamp(-36.0, 36.0);
        let reverse = self.chance(s.reverse);
        let len = grain_frames(delay, self.fs);
        let (back, step) = grain_path(delay, ratio(semis), reverse, len);
        self.grains[self.which] = Grain { at: 0, len, back, step };
        self.which = 1 - self.which;
        self.next = len / 2;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], frames_per_beat: f64) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let delay = s.delay_frames(frames_per_beat, self.fs);
        let mask = self.ring[0].len() - 1;
        for i in 0..left.len().min(right.len()) {
            if self.next == 0 {
                self.start_grain(delay);
            }
            self.next -= 1;
            let mut out = [0.0f32; 2];
            for g in &mut self.grains {
                if g.at >= g.len {
                    continue;
                }
                let x = g.at as f32 / g.len as f32;
                let w = 1.0 - (2.0 * x - 1.0).abs();
                let back = (g.back + g.step * g.at as f32).max(1.0);
                for (c, o) in out.iter_mut().enumerate() {
                    *o += w * read_ring(&self.ring[c], self.write, back);
                }
                g.at += 1;
            }
            for (c, x) in [&mut left[i], &mut right[i]].into_iter().enumerate() {
                let v = *x + s.feedback * self.last[c];
                self.ring[c][self.write] = if v.abs() < 1e-20 { 0.0 } else { v.clamp(-4.0, 4.0) };
                self.last[c] = out[c];
                *x += s.mix * (out[c] - *x);
            }
            self.write = (self.write + 1) & mask;
        }
        for v in &mut self.last {
            flush(v);
        }
    }
}

impl Default for PitchHack {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
const FS: f32 = crate::SAMPLE_RATE as f32;

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: PitchHackSettings, x: &[f32]) -> Vec<f32> {
        let mut p = PitchHack::new();
        p.set(&s);
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            p.process(a, b, 24_000.0);
        }
        assert!(l.iter().all(|v| v.is_finite()));
        l
    }

    fn crossings_hz(x: &[f32]) -> f32 {
        let ups: Vec<usize> = (1..x.len()).filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0).collect();
        (ups.len() - 1) as f32 * FS / (ups[ups.len() - 1] - ups[0]) as f32
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = PitchHackSettings { transpose: -7.0, reverse: 0.3, sync: false, ..Default::default() };
        assert_eq!(PitchHackSettings::from_floats(&s.to_floats()), s);
        let w = PitchHackSettings::from_floats(&[1.0, 0.0, 0.0, 0.0, 99.0, -99.0]);
        assert_eq!((w.ms, w.transpose, w.interval), (10.0, 36.0, -24.0));
        // A grain an octave up starts its length further back and catches up to the delay.
        let (b, st) = grain_path(1000.0, 2.0, false, 960);
        assert_eq!(b + st * 960.0, 1000.0);
        assert_eq!(grain_path(1000.0, 2.0, true, 960), (1000.0, 3.0));
    }

    #[test]
    fn the_echo_is_transposed_and_a_silent_input_stays_silent() {
        let x: Vec<f32> = (0..48_000).map(|i| 0.5 * (std::f32::consts::TAU * 220.0 * i as f32 / FS).sin()).collect();
        let s = PitchHackSettings { transpose: 12.0, feedback: 0.0, mix: 1.0, sync: false, ms: 100.0, ..Default::default() };
        let y = run(s, &x);
        let hz = crossings_hz(&y[24_000..]);
        assert!((hz - 440.0).abs() < 10.0, "{hz}");
        assert!(run(s, &vec![0.0; 9600]).iter().all(|v| *v == 0.0));
        // Reversed grains of a rising sweep still sound (and stay finite).
        let rev = run(PitchHackSettings { reverse: 1.0, ..s }, &x);
        assert!(rev[24_000..].iter().any(|v| v.abs() > 0.1));
    }
}
