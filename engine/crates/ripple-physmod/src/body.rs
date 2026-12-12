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

/// Violin body modes. The five "signature modes" below 600 Hz sit at the middle of the ranges
/// measured across many violins: A0 270 to 290 Hz, CBR 380 to 420, B1− 430 to 480, A1 about 460
/// to 485, B1+ 510 to 580 (Bissinger, "Structural acoustics of good and bad violins", JASA 124,
/// 2008, and the summary at strad3d.org; Gough, "Violin acoustics", Acoustics Today 12(2), 2016;
/// Woodhouse, "The acoustics of the violin: a review", Rep. Prog. Phys. 77, 2014). Above about
/// 1 kHz the modes overlap (Woodhouse: modal overlap passes 1 at 1 to 2 kHz) and no single
/// violin's list means much, so the rest follow the published shape of the response instead,
/// with modes spaced irregularly: a hump near 1 kHz, a dip around 1.3 kHz, the "bridge hill"
/// at 2 to 3 kHz, and a fall above 4 kHz (Jansson, *Acoustics for Violin and Guitar Makers*,
/// ch. 8: "high levels at low frequencies, low just above 1 kHz and high between 2 and 3 kHz
/// and low above 4 kHz"; Woodhouse, "On the bridge hill of the violin", Acta Acustica 91, 2005).
///
/// What is measured and what is chosen: the five low frequencies and the band shape are from
/// those sources. The damping is the literature's typical order (about 1 percent of critical, Q
/// near 50, for the low modes; more for the overlapping high modes), not one violin's measured
/// values, and the levels are set by hand to that shape. Ring times are `t60 = 2.2 Q / f`.
pub const VIOLIN: [Mode; 30] = [
    // A0, the f-hole (Helmholtz) air mode.
    Mode {
        hz: 275.0,
        t60: 2.2 * 30.0 / 275.0,
        gain: 1.6,
    },
    // CBR, the centre bout rotation: a weak radiator.
    Mode {
        hz: 405.0,
        t60: 2.2 * 50.0 / 405.0,
        gain: 0.5,
    },
    // B1-, the first corpus bending mode (a breathing mode, strongly radiating).
    Mode {
        hz: 460.0,
        t60: 2.2 * 50.0 / 460.0,
        gain: 2.0,
    },
    // A1, the first lengthwise cavity mode, a weak radiator between the B1s.
    Mode {
        hz: 478.0,
        t60: 2.2 * 60.0 / 478.0,
        gain: 0.6,
    },
    // B1+, the second corpus bending mode.
    Mode {
        hz: 540.0,
        t60: 2.2 * 45.0 / 540.0,
        gain: 2.0,
    },
    // The 'one kilohertz hump': a cluster of plate modes, too many to name.
    Mode {
        hz: 650.0,
        t60: 2.2 * 40.0 / 650.0,
        gain: 0.6,
    },
    Mode {
        hz: 740.0,
        t60: 2.2 * 40.0 / 740.0,
        gain: 0.65,
    },
    Mode {
        hz: 830.0,
        t60: 2.2 * 40.0 / 830.0,
        gain: 0.6,
    },
    Mode {
        hz: 920.0,
        t60: 2.2 * 40.0 / 920.0,
        gain: 0.75,
    },
    Mode {
        hz: 1010.0,
        t60: 2.2 * 40.0 / 1010.0,
        gain: 0.8,
    },
    Mode {
        hz: 1090.0,
        t60: 2.2 * 40.0 / 1090.0,
        gain: 0.65,
    },
    // The dip just above 1 kHz (Jansson: 'low around 1300 Hz').
    Mode {
        hz: 1210.0,
        t60: 2.2 * 35.0 / 1210.0,
        gain: 0.15,
    },
    Mode {
        hz: 1340.0,
        t60: 2.2 * 35.0 / 1340.0,
        gain: 0.12,
    },
    Mode {
        hz: 1480.0,
        t60: 2.2 * 35.0 / 1480.0,
        gain: 0.14,
    },
    Mode {
        hz: 1630.0,
        t60: 2.2 * 35.0 / 1630.0,
        gain: 0.2,
    },
    // The rise into the bridge hill.
    Mode {
        hz: 1790.0,
        t60: 2.2 * 30.0 / 1790.0,
        gain: 0.45,
    },
    Mode {
        hz: 1950.0,
        t60: 2.2 * 30.0 / 1950.0,
        gain: 0.55,
    },
    // The bridge hill, 2 to 3 kHz: the bridge's rocking resonance (about 3 kHz on a rigid
    // support) on the body's dense, overlapping modes.
    Mode {
        hz: 2080.0,
        t60: 2.2 * 28.0 / 2080.0,
        gain: 0.7,
    },
    Mode {
        hz: 2220.0,
        t60: 2.2 * 28.0 / 2220.0,
        gain: 0.8,
    },
    Mode {
        hz: 2370.0,
        t60: 2.2 * 28.0 / 2370.0,
        gain: 0.9,
    },
    Mode {
        hz: 2510.0,
        t60: 2.2 * 28.0 / 2510.0,
        gain: 1.0,
    },
    Mode {
        hz: 2660.0,
        t60: 2.2 * 28.0 / 2660.0,
        gain: 0.95,
    },
    Mode {
        hz: 2830.0,
        t60: 2.2 * 28.0 / 2830.0,
        gain: 0.85,
    },
    Mode {
        hz: 3010.0,
        t60: 2.2 * 28.0 / 3010.0,
        gain: 0.7,
    },
    Mode {
        hz: 3200.0,
        t60: 2.2 * 28.0 / 3200.0,
        gain: 0.55,
    },
    // Above the hill the level falls away ('low above 4 kHz').
    Mode {
        hz: 3450.0,
        t60: 2.2 * 25.0 / 3450.0,
        gain: 0.4,
    },
    Mode {
        hz: 3750.0,
        t60: 2.2 * 25.0 / 3750.0,
        gain: 0.28,
    },
    Mode {
        hz: 4150.0,
        t60: 2.2 * 25.0 / 4150.0,
        gain: 0.18,
    },
    Mode {
        hz: 4700.0,
        t60: 2.2 * 25.0 / 4700.0,
        gain: 0.1,
    },
    Mode {
        hz: 5400.0,
        t60: 2.2 * 25.0 / 5400.0,
        gain: 0.06,
    },
];

/// [`VIOLIN`] re-weighted towards a fuller tone: the low modes (A0, the B1 pair) and the
/// 1 kHz hump up, the bridge hill and the top down, so a played phrase's long-term spectrum
/// has its main peak at 400 to 500 Hz, a broad second region around 1 kHz, the dip near
/// 1.5 kHz and the bridge hill a few dB under the main peak (as in long-term spectra of
/// violin playing, e.g. Jansson's "Acoustics for violin and guitar makers", ch. 7). The bands'
/// gains were set by measuring a rendered phrase.
pub fn warm_violin() -> [Mode; 30] {
    let mut m = VIOLIN;
    for x in m.iter_mut() {
        x.gain *= match x.hz {
            h if h < 600.0 => 1.5,
            h if h < 1150.0 => 2.5,
            h if h < 1700.0 => 1.8,
            h if h < 3300.0 => 0.5,
            _ => 0.45,
        };
    }
    m
}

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

/// The same mode as a band-pass: `(a1, a2, input gain)` for `y = a1 y1 + a2 y2 + g (x − x2)`,
/// peaking at `gain`. Each term of a structure's mobility (velocity over force) is a band-pass,
/// `jω / (ω0² − ω² + jω ω0 / Q)`, falling away on both sides of its mode; the all-pole form above
/// keeps a floor of `gain / Q` below its mode, and thirty modes' floors add up to a boom below
/// the lowest one. Mode sums as in Cremer, *The Physics of the Violin*, and Woodhouse's review.
pub fn bandpass_coefs(m: &Mode) -> (f32, f32, f32) {
    let (a1, a2, _) = resonator_coefs(m);
    let r = (-a2).sqrt();
    // The numerator 1 − z⁻² is 2 sin w at the mode, which the all-pole gain carried: drop it.
    (a1, a2, m.gain * (1.0 - r))
}

/// A body: `MODES` resonators at most, plus a share of the bridge heard directly.
#[derive(Debug, Clone)]
pub struct Body {
    modes: [Resonator; MODES],
    count: usize,
    direct: f32,
    /// 1 for band-pass modes ([`bandpass_coefs`]), 0 for all-pole ([`resonator_coefs`]).
    bandpass: f32,
    x1: f32,
    x2: f32,
}

impl Body {
    /// A body of all-pole modes ([`resonator_coefs`]).
    pub fn new(modes: &[Mode], direct: f32) -> Self {
        let mut b = Self {
            modes: [Resonator::default(); MODES],
            count: 0,
            direct,
            bandpass: 0.0,
            x1: 0.0,
            x2: 0.0,
        };
        b.set(modes);
        b
    }

    /// A body of band-pass modes ([`bandpass_coefs`]): a structure's mobility, mode by mode.
    pub fn modal(modes: &[Mode], direct: f32) -> Self {
        let mut b = Self::new(&[], direct);
        b.bandpass = 1.0;
        b.set(modes);
        b
    }

    /// The violin body: [`VIOLIN`]'s modes as band-passes.
    pub fn violin() -> Self {
        Self::modal(&VIOLIN, 0.15)
    }

    /// New modes (keeps ringing state where the count allows).
    pub fn set(&mut self, modes: &[Mode]) {
        self.count = modes.len().min(MODES);
        for (r, m) in self.modes.iter_mut().zip(modes) {
            let (a1, a2, g) = if self.bandpass > 0.0 {
                bandpass_coefs(m)
            } else {
                resonator_coefs(m)
            };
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
            let drive = input - self.bandpass * self.x2;
            self.x2 = self.x1;
            self.x1 = input;
            let mut sum = self.direct * input;
            for r in &mut self.modes[..count] {
                let y = r.a1 * r.y1 + r.a2 * r.y2 + r.g * drive;
                r.y2 = r.y1;
                r.y1 = y;
                sum += y;
            }
            *x = sum;
        }
    }

    pub fn clear(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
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

    #[test]
    fn band_pass_modes_peak_at_their_gain_and_pass_no_steady_push() {
        let m = Mode {
            hz: 500.0,
            t60: 0.1,
            gain: 0.7,
        };
        let mut b = Body::modal(&[m], 0.0);
        // A long sine at the mode settles at about `gain`.
        let mut io: Vec<f32> = (0..24_000)
            .map(|i| (std::f32::consts::TAU * 500.0 * i as f32 / SAMPLE_RATE).sin())
            .collect();
        b.process(&mut io);
        let peak = io[19_200..].iter().fold(0f32, |p, x| p.max(x.abs()));
        assert!((peak - 0.7).abs() < 0.03, "{peak}");
        // A steady push (a step) dies away: no floor below the mode.
        b.clear();
        let mut step = vec![1.0; 24_000];
        b.process(&mut step);
        assert!(step[23_999].abs() < 1e-4, "{}", step[23_999]);
    }

    /// The level of impulse response `ir` at `hz`, dB.
    fn gain_db(ir: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in ir.iter().enumerate() {
            let ph = std::f64::consts::TAU * hz as f64 * i as f64 / SAMPLE_RATE as f64;
            re += *v as f64 * ph.cos();
            im += *v as f64 * ph.sin();
        }
        10.0 * (re * re + im * im).log10() as f32
    }

    #[test]
    fn violin_body_has_the_published_shape() {
        // Half a second holds the longest ring (A0, about 0.24 s to −60 dB).
        let mut ir = vec![0.0; 24_000];
        ir[0] = 1.0;
        Body::violin().process(&mut ir);
        let band = |lo: f32, hi: f32| -> f32 {
            let n = 30;
            (0..n)
                .map(|i| gain_db(&ir, lo * (hi / lo).powf(i as f32 / (n - 1) as f32)))
                .sum::<f32>()
                / n as f32
        };
        let signature = band(430.0, 580.0);
        let dip = band(1200.0, 1500.0);
        let hill = band(2000.0, 3000.0);
        let top = band(4500.0, 7000.0);
        assert!(hill > dip + 6.0, "hill {hill} dip {dip}");
        assert!(signature > dip + 3.0, "signature {signature} dip {dip}");
        assert!(hill > top + 6.0, "hill {hill} top {top}");
        // The B1 modes ring out above the CBR between them and A0.
        assert!(gain_db(&ir, 460.0) > gain_db(&ir, 405.0) + 3.0);
    }
}
