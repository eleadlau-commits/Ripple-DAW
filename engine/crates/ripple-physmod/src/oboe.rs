//! The oboe: a double reed on a narrow cone ([`crate::reed`]) into its formants.

use crate::body::{self, Mode};
use crate::reed;
use crate::{BLOCK, SAMPLE_RATE};

/// The oboe's body: not wood resonances but the bore and bell's radiation, which give the oboe
/// its nasal formants (strong near 1.1 to 1.5 kHz, again near 3 kHz). Placeholders by ear.
pub const OBOE_FORMANTS: [Mode; 4] = [
    Mode {
        hz: 1150.0,
        t60: 0.008,
        gain: 1.0,
    },
    Mode {
        hz: 1450.0,
        t60: 0.008,
        gain: 0.8,
    },
    Mode {
        hz: 2950.0,
        t60: 0.006,
        gain: 0.5,
    },
    Mode {
        hz: 3900.0,
        t60: 0.005,
        gain: 0.25,
    },
];

/// An oboe: a reed voice into its formants.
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
