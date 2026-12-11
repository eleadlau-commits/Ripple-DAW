//! The alto saxophone: a single reed on a wide cone ([`crate::reed`]) into its bell and body.
//! Warmer and louder than the oboe: a darker bell, a broad body resonance in the low mids, and
//! growl (the player humming into the horn) and subtone (the lip muting the reed) in the breath.

use crate::body::{self, Mode};
use crate::breath::{Inhale, Mouth};
use crate::reed;
use crate::{BLOCK, SAMPLE_RATE};

/// The alto's radiation: a broad warm hump around 500 to 900 Hz, the edge near 1.8 kHz where
/// the open tone holes stop reflecting, and a little presence near 3 kHz. Placeholders from
/// published spectra (Fletcher & Rossing), set by measurement of the renders.
pub const SAX_FORMANTS: [Mode; 4] = [
    Mode {
        hz: 620.0,
        t60: 0.006,
        gain: 0.8,
    },
    Mode {
        hz: 1100.0,
        t60: 0.005,
        gain: 0.5,
    },
    Mode {
        hz: 1800.0,
        t60: 0.004,
        gain: 0.45,
    },
    Mode {
        hz: 2900.0,
        t60: 0.004,
        gain: 0.2,
    },
];

/// An alto saxophone: one reed voice into its body.
pub struct Sax {
    pub reed: reed::Reed,
    pub body: body::Body,
    /// The player's inhale between phrases, heard dry.
    pub inhale: Inhale,
}

impl Default for Sax {
    fn default() -> Self {
        Self {
            // The alto's lowest note is concert D flat 3, about 139 Hz.
            reed: reed::Reed::new(reed::ReedSpec::saxophone(), 130.0),
            body: body::Body::new(&SAX_FORMANTS, 0.7),
            inhale: Inhale::new(0.015, 0x5A_0001),
        }
    }
}

impl Sax {
    pub fn process(&mut self, b: &reed::Breath, out: &mut [f32]) {
        self.reed.process(b, out);
        self.body.process(out);
    }

    /// One block with the tongue and the inhale as `m` has them (see [`reed::Reed::play`]).
    pub fn play(&mut self, b: &reed::Breath, m: &Mouth, out: &mut [f32]) {
        self.reed.play(b, m, out);
        self.body.process(out);
        self.inhale.add(m.inhale, out);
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

    /// As [`Self::render`], with the mouth too (allocates its output).
    pub fn render_with(
        &mut self,
        seconds: f32,
        at: impl Fn(f32) -> (reed::Breath, Mouth),
    ) -> Vec<f32> {
        let n = (seconds * SAMPLE_RATE) as usize;
        let mut out = vec![0.0; n];
        for (i, block) in out.chunks_mut(BLOCK).enumerate() {
            let (b, m) = at((i * BLOCK) as f32 / SAMPLE_RATE);
            self.play(&b, &m, block);
        }
        out
    }
}
