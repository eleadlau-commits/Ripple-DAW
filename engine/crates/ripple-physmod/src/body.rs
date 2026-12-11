//! The instrument's body: a bank of resonant modes the bridge drives. It sits after the string,
//! never inside it, so when the pitch moves (vibrato) each harmonic sweeps across the fixed
//! resonances and swells and dips the way a real instrument's does. Every voice of one instrument
//! sums into one body.

use crate::SAMPLE_RATE;

/// One resonance: frequency (Hz), ring time to −60 dB (s), and level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mode {
    pub hz: f32,
    pub t60: f32,
    pub gain: f32,
}

/// Rough violin body resonances: the air mode near 275 Hz, the main wood modes between 400 and
/// 600 Hz, and the "bridge hill" around 2 to 3 kHz. Placeholders tuned by ear from published
/// descriptions, until measured or fitted data replaces them.
pub const VIOLIN: [Mode; 10] = [
    Mode {
        hz: 275.0,
        t60: 0.08,
        gain: 0.9,
    },
    Mode {
        hz: 405.0,
        t60: 0.05,
        gain: 0.5,
    },
    Mode {
        hz: 460.0,
        t60: 0.06,
        gain: 1.0,
    },
    Mode {
        hz: 530.0,
        t60: 0.06,
        gain: 1.0,
    },
    Mode {
        hz: 700.0,
        t60: 0.04,
        gain: 0.5,
    },
    Mode {
        hz: 1050.0,
        t60: 0.03,
        gain: 0.45,
    },
    Mode {
        hz: 1500.0,
        t60: 0.025,
        gain: 0.4,
    },
    Mode {
        hz: 2300.0,
        t60: 0.02,
        gain: 0.7,
    },
    Mode {
        hz: 2800.0,
        t60: 0.02,
        gain: 0.8,
    },
    Mode {
        hz: 3600.0,
        t60: 0.015,
        gain: 0.35,
    },
];

/// The most modes a body holds (fixed, so processing never allocates).
pub const MODES: usize = 32;

#[derive(Debug, Clone, Copy, Default)]
struct Resonator {
    a1: f32,
    a2: f32,
    g: f32,
    y1: f32,
    y2: f32,
}

/// Two-pole coefficients for a mode: `(a1, a2, input gain)`, the gain set so every mode peaks
/// at about its `gain` whatever its sharpness.
pub fn resonator_coefs(m: &Mode) -> (f32, f32, f32) {
    let w = std::f32::consts::TAU * m.hz / SAMPLE_RATE;
    // Radius from ring time: amplitude falls 60 dB (×1/1000) over t60 seconds.
    let r = (-6.907_755 / (m.t60.max(1e-3) * SAMPLE_RATE)).exp();
    // The peak of a two-pole resonator is about 1 / ((1 − r) · 2 sin w).
    (
        2.0 * r * w.cos(),
        -r * r,
        m.gain * (1.0 - r) * 2.0 * w.sin(),
    )
}

/// A body: `MODES` resonators at most, plus a share of the bridge heard directly.
#[derive(Debug, Clone)]
pub struct Body {
    modes: [Resonator; MODES],
    count: usize,
    direct: f32,
}

impl Body {
    pub fn new(modes: &[Mode], direct: f32) -> Self {
        let mut b = Self {
            modes: [Resonator::default(); MODES],
            count: 0,
            direct,
        };
        b.set(modes);
        b
    }

    /// The violin body.
    pub fn violin() -> Self {
        Self::new(&VIOLIN, 0.3)
    }

    /// New modes (keeps ringing state where the count allows).
    pub fn set(&mut self, modes: &[Mode]) {
        self.count = modes.len().min(MODES);
        for (r, m) in self.modes.iter_mut().zip(modes) {
            let (a1, a2, g) = resonator_coefs(m);
            r.a1 = a1;
            r.a2 = a2;
            r.g = g;
        }
    }

    /// The bridge's signal in, the body's sound out, in place.
    pub fn process(&mut self, io: &mut [f32]) {
        let count = self.count;
        for x in io.iter_mut() {
            let input = *x;
            let mut sum = self.direct * input;
            for r in &mut self.modes[..count] {
                let y = r.a1 * r.y1 + r.a2 * r.y2 + r.g * input;
                r.y2 = r.y1;
                r.y1 = y;
                sum += y;
            }
            *x = sum;
        }
    }

    pub fn clear(&mut self) {
        for r in &mut self.modes {
            r.y1 = 0.0;
            r.y2 = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_at_its_mode_and_dies_away() {
        let mode = Mode {
            hz: 1000.0,
            t60: 0.1,
            gain: 1.0,
        };
        let mut b = Body::new(&[mode], 0.0);
        let mut io = vec![0.0; 9600];
        io[0] = 1.0;
        b.process(&mut io);
        // Count zero crossings over the first 50 ms: about 2 per cycle at 1 kHz.
        let n = 2400;
        let crossings = io[..n].windows(2).filter(|w| w[0] * w[1] < 0.0).count();
        assert!((95..=105).contains(&crossings), "{crossings}");
        // After 0.2 s (two ring times) it is more than 100 dB down from its peak.
        let peak = io.iter().fold(0f32, |m, x| m.max(x.abs()));
        let late = io[9500..].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(late < peak * 1e-5);
    }
}
