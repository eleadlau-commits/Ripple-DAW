//! Gated Delay: a step sequencer that opens and shuts the way into a delay. Each of up to 16
//! steps (each a note value long, on the song's beat while it plays) lets the sound into the
//! delay or keeps it out, so the echoes come back in a rhythm of their own; the dry sound is
//! not gated. Delay time (synced or ms), Feedback and Dry/Wet as a delay has them; Fade softens
//! the gate's edges.
//!
//! Sources (published; no code copied): the controls follow the "Gated Delay" section of
//! Ableton's public Live 12 manual (Creative Extensions); the delay is a ring read between
//! frames ([`crate::fx2::read_ring`], Hermite interpolation) with a one-pole low pass in the
//! feedback loop.
//!
//! Its rings are made with the device; nothing is allocated after.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::effects::Clock;
use crate::fx2::{flush, read_ring};
use ripple_dsp::smooth::one_pole_at;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/gated-delay.js` has the same). Never
/// change it.
pub const CODE: u16 = 74;
pub const FLOATS: usize = GATED_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/gatedDelay.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 74,
    key: "gatedDelay",
    name: "Gated Delay",
    role: crate::chain::Role::Audio,
    about: "A delay fed through a step gate. Each lit step lets the sound into the delay for that step, and the echoes then ring on through feedback. Use it for rhythmic echoes that follow a pattern you set.",
    fields: &[
        Field::flag("on", "On", true),
        Field::flag("sync", "Sync", true),
        Field::linear("beats", "Beats", 0.015625, 8.0, 0.75, ""),
        Field::linear("ms", "Ms", 1.0, 2500.0, 300.0, ""),
        Field::linear("feedback", "Feedback", 0.0, 0.95, 0.5, "")
            .param("Gated Delay feedback"),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 0.5, "%")
            .param("Gated Delay dry/wet"),
        Field::int("steps", "Steps", 1.0, 16.0, 16.0),
        Field::linear("rate", "Rate", 0.03125, 4.0, 0.25, ""),
        Field::int("pattern", "Pattern", 0.0, 65535.0, 5193.0),
        Field::log("fade", "Fade", 0.5, 50.0, 3.0, "ms")
            .param("Gated Delay fade"),
    ],
    presets: &[
        ("Off-Beat Throws", &[("pattern", Value::Num(17476.0)), ("beats", Value::Num(0.75)), ("feedback", Value::Num(0.55))]),
        ("Snare Catcher", &[("pattern", Value::Num(4112.0)), ("beats", Value::Num(0.5)), ("feedback", Value::Num(0.4))]),
        ("Stutter Trail", &[("pattern", Value::Num(65535.0)), ("rate", Value::Num(0.125)), ("steps", Value::Num(8.0)), ("beats", Value::Num(0.25)), ("feedback", Value::Num(0.7))]),
        ("Sparse Dub", &[("pattern", Value::Num(32896.0)), ("beats", Value::Num(1.5)), ("feedback", Value::Num(0.75)), ("mix", Value::Num(0.35))]),
    ],
    check: Check {
        card: "gated-delay",
        heard: &[("mix", Value::Num(1.0)), ("sync", Value::Flag(false)), ("ms", Value::Num(2000.0))],
    },
    round_trip: Some(|v| GatedSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "gatedDelay", FLOATS, Role::Audio, |m| {
    Box::new(GatedDelayUnit(GatedDelay::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Gated Delay (3/16, 16 steps, feedback)", || {
    GatedSettings {
        feedback: 0.6,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub struct GatedDelayUnit(GatedDelay);

impl Unit for GatedDelayUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&GatedSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, frames_per_beat: f64) -> u64 {
        if !self.0.s.on {
            return 0;
        }
        let fs = self.0.fs;
        let d = self.0.s.delay_frames(frames_per_beat, fs) as f64;
        let fb = self.0.s.feedback.clamp(0.0, 0.95) as f64;
        // Until the echoes are 60 dB down.
        let repeats = if fb > 0.001 { (-3.0 / fb.log10()).ceil() } else { 1.0 };
        (d * (repeats + 1.0)).min(fs as f64 * 30.0) as u64
    }
}

// ---- Settings ----

pub const GATED_FLOATS: usize = 10;
const RING: usize = 131_072;
/// The longest delay, frames (2.5 s).
const MOST: f32 = 120_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GatedSettings {
    pub on: bool,
    pub sync: bool,
    /// The delay in quarter notes (synced) or ms.
    pub beats: f32,
    pub ms: f32,
    pub feedback: f32,
    pub mix: f32,
    /// How many steps play (1..16), each `rate` quarter notes long.
    pub steps: u32,
    pub rate: f32,
    /// Which steps are open: bit k is step k.
    pub pattern: u32,
    /// The gate's edges, ms (0.5..50).
    pub fade_ms: f32,
}

impl Default for GatedSettings {
    fn default() -> Self {
        Self {
            on: true,
            sync: true,
            beats: 0.75,
            ms: 300.0,
            feedback: 0.4,
            mix: 0.5,
            steps: 16,
            rate: 0.25,
            // x--x--x---x-x--- : a tresillo-like figure.
            pattern: 0b0001_0100_0100_1001,
            fade_ms: 5.0,
        }
    }
}

impl GatedSettings {
    /// on, sync, beats, ms, feedback, mix, steps, step rate (quarters), pattern (bits), fade
    /// (ms).
    pub fn to_floats(&self) -> [f32; GATED_FLOATS] {
        [
            self.on as u32 as f32,
            self.sync as u32 as f32,
            self.beats,
            self.ms,
            self.feedback,
            self.mix,
            self.steps as f32,
            self.rate,
            self.pattern as f32,
            self.fade_ms,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            sync: at(1) >= 0.5,
            beats: at(2).clamp(1.0 / 64.0, 8.0),
            ms: at(3).clamp(1.0, 2500.0),
            feedback: at(4).clamp(0.0, 0.95),
            mix: at(5).clamp(0.0, 1.0),
            steps: at(6).round().clamp(1.0, 16.0) as u32,
            rate: at(7).clamp(1.0 / 32.0, 4.0),
            pattern: at(8).round().clamp(0.0, 65_535.0) as u32,
            fade_ms: at(9).clamp(0.5, 50.0),
        }
    }

    /// The delay, frames, at a beat of `frames_per_beat` and sample rate `fs`.
    pub fn delay_frames(&self, frames_per_beat: f64, fs: f32) -> f32 {
        let d = if self.sync {
            self.beats * frames_per_beat as f32
        } else {
            self.ms * 0.001 * fs
        };
        d.clamp(1.0, MOST * fs / crate::SAMPLE_RATE as f32)
    }
}

// ---- Pure arithmetic ----

/// Whether the step at `quarters` is open.
pub fn step_open(pattern: u32, steps: u32, rate: f32, quarters: f64) -> bool {
    let k = (quarters / rate.max(1.0 / 64.0) as f64).floor().rem_euclid(steps.max(1) as f64) as u32;
    pattern & (1 << k) != 0
}

// ---- The DSP ----

pub struct GatedDelay {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: GatedSettings,
    ring: [Box<[f32]>; 2],
    write: usize,
    gate: f32,
    lp: [f32; 2],
    /// Quarter notes while stopped (the gate runs on its own, at the song's tempo).
    free: f64,
    delay: f32,
}

impl GatedDelay {
    /// Makes its rings at the standard rate (allocates: control side).
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// Makes its rings for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let ring = ripple_dsp::interp::ring_for(RING, fs);
        Self {
            fs,
            s: GatedSettings::default(),
            ring: [vec![0.0; ring].into_boxed_slice(), vec![0.0; ring].into_boxed_slice()],
            write: 0,
            gate: 0.0,
            lp: [0.0; 2],
            free: 0.0,
            delay: 0.0,
        }
    }

    pub fn set(&mut self, s: &GatedSettings) {
        if s.on && !self.s.on {
            for r in &mut self.ring {
                r.fill(0.0);
            }
            self.lp = [0.0; 2];
            self.delay = 0.0;
        }
        self.s = *s;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len().min(right.len());
        let fpb = clock.frames_per_beat.max(1.0);
        let start = if clock.playing { clock.quarters } else { self.free };
        let to = s.delay_frames(fpb, self.fs);
        let from = if self.delay > 0.0 { self.delay } else { to };
        let fade = one_pole_at(1000.0 / (std::f32::consts::TAU * s.fade_ms), self.fs);
        let tone = one_pole_at(9000.0, self.fs);
        let mask = self.ring[0].len() - 1;
        for i in 0..n {
            let q = start + i as f64 / fpb;
            let open = step_open(s.pattern, s.steps, s.rate, q);
            self.gate += fade * (open as u32 as f32 - self.gate);
            let d = from + (to - from) * (i + 1) as f32 / n as f32;
            for (c, x) in [&mut left[i], &mut right[i]].into_iter().enumerate() {
                let wet = read_ring(&self.ring[c], self.write, d);
                self.lp[c] += tone * (wet - self.lp[c]);
                let v = *x * self.gate + s.feedback * self.lp[c];
                self.ring[c][self.write] = if v.abs() < 1e-20 { 0.0 } else { v };
                *x += s.mix * (wet - *x);
            }
            self.write = (self.write + 1) & mask;
        }
        self.delay = to;
        self.free = if clock.playing {
            clock.quarters + n as f64 / fpb
        } else {
            self.free + n as f64 / fpb
        };
        flush(&mut self.gate);
        for v in &mut self.lp {
            flush(v);
        }
    }
}

impl Default for GatedDelay {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock() -> Clock {
        Clock {
            playing: true,
            quarters: 0.0,
            frames_per_beat: 24_000.0,
        }
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = GatedSettings { pattern: 0xffff, steps: 7, sync: false, ..Default::default() };
        assert_eq!(GatedSettings::from_floats(&s.to_floats()), s);
        let w = GatedSettings::from_floats(&[1.0, 0.0, 0.0, 1e6, 2.0, 0.5, 99.0, 0.0, -3.0]);
        assert_eq!((w.ms, w.feedback, w.steps, w.pattern), (2500.0, 0.95, 16, 0));
        assert!(step_open(0b1, 16, 0.25, 0.1) && !step_open(0b1, 16, 0.25, 0.3));
        assert!(step_open(0b1, 4, 0.25, 1.05), "four steps wrap after a beat");
    }

    #[test]
    fn only_the_open_steps_reach_the_delay() {
        // Steady input, step 0 of 2 open (a quarter each): echoes of the open half only.
        let s = GatedSettings {
            pattern: 0b01,
            steps: 2,
            rate: 1.0,
            sync: true,
            beats: 2.0,
            feedback: 0.0,
            mix: 1.0,
            ..Default::default()
        };
        let mut g = GatedDelay::new();
        g.set(&s);
        let mut l = vec![0.5f32; 4 * 24_000];
        let mut r = l.clone();
        let mut c = clock();
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            g.process(a, b, &c);
            c.quarters += 128.0 / 24_000.0;
        }
        // The delay is two beats: beat 2 echoes beat 0 (open), beat 3 echoes beat 1 (shut).
        let at = |q: f64| l[(q * 24_000.0) as usize];
        assert!((at(2.5) - 0.5).abs() < 0.01, "{}", at(2.5));
        assert!(at(3.5).abs() < 0.01, "{}", at(3.5));
        assert!(at(1.0).abs() < 0.01, "nothing before the first echo");
    }
}
