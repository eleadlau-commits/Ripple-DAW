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
pub mod friction;
pub mod reed;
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

/// The oboe's body: not wood resonances but the bore and bell's radiation, which give the oboe
/// its nasal formants (strong near 1.1 to 1.5 kHz, again near 3 kHz). Placeholders by ear.
pub const OBOE_FORMANTS: [body::Mode; 4] = [
    body::Mode {
        hz: 1150.0,
        t60: 0.008,
        gain: 1.0,
    },
    body::Mode {
        hz: 1450.0,
        t60: 0.008,
        gain: 0.8,
    },
    body::Mode {
        hz: 2950.0,
        t60: 0.006,
        gain: 0.5,
    },
    body::Mode {
        hz: 3900.0,
        t60: 0.005,
        gain: 0.25,
    },
];

/// An oboe: a reed voice into its formants. First pass.
pub struct Oboe {
    pub reed: reed::Reed,
    pub body: body::Body,
}

impl Default for Oboe {
    fn default() -> Self {
        Self {
            // The oboe's lowest note is B flat 3, about 233 Hz.
            reed: reed::Reed::new(reed::ReedSpec::oboe(), 220.0),
            body: body::Body::new(&OBOE_FORMANTS, 0.6),
        }
    }
}

impl Oboe {
    pub fn process(&mut self, b: &reed::Breath, out: &mut [f32]) {
        self.reed.process(b, out);
        self.body.process(out);
    }

    /// Renders `seconds` with the breath `at(time)` read once a block (allocates its output).
    pub fn render(&mut self, seconds: f32, at: impl Fn(f32) -> reed::Breath) -> Vec<f32> {
        let n = (seconds * SAMPLE_RATE) as usize;
        let mut out = vec![0.0; n];
        for (i, block) in out.chunks_mut(BLOCK).enumerate() {
            let t = (i * BLOCK) as f32 / SAMPLE_RATE;
            self.process(&at(t), block);
        }
        out
    }
}
