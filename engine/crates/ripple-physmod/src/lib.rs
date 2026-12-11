//! Physically modelled instruments, prototyped outside the engine until the engine's devices sit
//! behind one fixed interface. A bowed string comes first: see the design doc "Physical modelling
//! instruments: design" in the project.
//!
//! Each instrument is the same chain: a few performance curves ([`bowed::Gesture`]) drive a
//! nonlinear exciter ([`friction`]) inside a resonator ([`waveguide`]), whose output feeds a
//! shared [`body`]. The rules of the engine hold here too: everything is sized when made, and
//! processing never allocates, frees, locks or blocks (`tests/realtime_safety.rs`).

pub mod body;
pub mod bowed;
pub mod bowing;
pub mod breath;
pub mod expression;
pub mod fingering;
pub mod flute;
pub mod friction;
pub mod human;
pub mod oboe;
pub mod plan;
pub mod reed;
pub mod room;
pub mod sax;
pub mod section;
pub mod wav;
pub mod waveguide;

/// The one sample rate Ripple runs at.
pub const SAMPLE_RATE: f32 = 48_000.0;

/// Samples per block, as the engine processes them.
pub const BLOCK: usize = 128;

/// A violin, one string voice into one body: the smallest whole instrument.
pub struct Violin {
    pub string: bowed::Bowed,
    pub body: body::Body,
}

impl Default for Violin {
    fn default() -> Self {
        Self {
            // The violin's lowest note is G3, 196 Hz.
            string: bowed::Bowed::new(bowed::StringSpec::violin(), 190.0),
            body: body::Body::violin(),
        }
    }
}

impl Violin {
    /// One block (at most [`BLOCK`] samples) towards `g`, into `out`.
    pub fn process(&mut self, g: &bowed::Gesture, out: &mut [f32]) {
        self.string.process(g, out);
        self.body.process(out);
    }

    /// Renders `seconds` with the gesture `at(time)` read once a block. For tests and examples:
    /// it allocates its output.
    pub fn render(&mut self, seconds: f32, at: impl Fn(f32) -> bowed::Gesture) -> Vec<f32> {
        let n = (seconds * SAMPLE_RATE) as usize;
        let mut out = vec![0.0; n];
        for (i, block) in out.chunks_mut(BLOCK).enumerate() {
            let t = (i * BLOCK) as f32 / SAMPLE_RATE;
            self.process(&at(t), block);
        }
        out
    }
}

pub use oboe::{Oboe, OBOE_FORMANTS};
pub use sax::{Sax, SAX_FORMANTS};
