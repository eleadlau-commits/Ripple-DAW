//! Low-frequency oscillators: the waves, free or synced to the song ([`Clock`]).

use crate::Clock;

/// An LFO's wave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    Sine,
    Triangle,
    SawUp,
    SawDown,
    Square,
    /// A new random level each cycle (sample and hold).
    Random,
}

impl Shape {
    pub const ALL: [Shape; 6] = [
        Shape::Sine,
        Shape::Triangle,
        Shape::SawUp,
        Shape::SawDown,
        Shape::Square,
        Shape::Random,
    ];

    pub fn from_index(i: u32) -> Shape {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }

    /// The wave at `phase` (cycles, 0..1), -1..1. Random gives `held`, the level it holds.
    pub fn at(self, phase: f32, held: f32) -> f32 {
        let p = phase - phase.floor();
        match self {
            Shape::Sine => (std::f32::consts::TAU * p).sin(),
            Shape::Triangle => 1.0 - 4.0 * (p - 0.5).abs(),
            Shape::SawUp => 2.0 * p - 1.0,
            Shape::SawDown => 1.0 - 2.0 * p,
            Shape::Square => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            Shape::Random => held,
        }
    }
}

/// An LFO's speed in cycles per frame: `hz`, or one cycle every `beats` beats when synced; at
/// the standard rate ([`crate::STANDARD_RATE`]).
#[inline]
pub fn lfo_step(sync: bool, hz: f32, beats: f32, frames_per_beat: f64) -> f64 {
    lfo_step_at(
        sync,
        hz,
        beats,
        frames_per_beat,
        crate::STANDARD_RATE as f32,
    )
}

/// [`lfo_step`] at sample rate `fs`.
#[inline]
pub fn lfo_step_at(sync: bool, hz: f32, beats: f32, frames_per_beat: f64, fs: f32) -> f64 {
    if sync {
        1.0 / (beats.max(1.0 / 64.0) as f64 * frames_per_beat.max(1.0))
    } else {
        hz.max(0.0) as f64 / fs as f64
    }
}

/// Where a synced LFO is at a song position: whole cycles of `beats` beats since bar one, so it
/// lands on the beat however playback got there.
pub fn synced_phase(quarters: f64, beats: f32) -> f64 {
    (quarters / beats.max(1.0 / 64.0) as f64).rem_euclid(1.0)
}

/// One LFO, read by both channels (the right a fixed share of a cycle later).
#[derive(Debug, Clone, Copy)]
pub struct Lfo {
    phase: f64,
    /// Random's levels, per channel, and its generator.
    held: [f32; 2],
    seed: u32,
}

impl Default for Lfo {
    fn default() -> Self {
        Self {
            phase: 0.0,
            held: [0.0; 2],
            seed: 0x2545_f491,
        }
    }
}

impl Lfo {
    /// At the start of a block: a synced LFO follows the song while it plays.
    pub fn begin(&mut self, sync: bool, beats: f32, clock: &Clock) {
        if sync && clock.playing {
            self.phase = synced_phase(clock.quarters, beats);
        }
    }

    fn random(&mut self) -> f32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// Both channels' levels now (the right `offset` cycles on), then moves on `step` cycles.
    pub fn tick(&mut self, shape: Shape, offset: f64, step: f64) -> [f32; 2] {
        let phases = [self.phase, self.phase + offset];
        let out = [
            shape.at(phases[0].fract() as f32, self.held[0]),
            shape.at(phases[1].fract() as f32, self.held[1]),
        ];
        let next = self.phase + step;
        if shape == Shape::Random {
            for (c, p) in phases.iter().enumerate() {
                if (p + step).floor() != p.floor() {
                    self.held[c] = self.random();
                }
            }
        }
        self.phase = next.fract();
        out
    }
}
