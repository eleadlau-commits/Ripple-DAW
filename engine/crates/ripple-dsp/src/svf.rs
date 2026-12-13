//! A zero-delay-feedback state-variable filter (Andrew Simper's, Cytomic: "Solving the
//! continuous SVF equations using trapezoidal integration and equivalent currents", 2013),
//! and the analogue response it matches.

/// The Auto Filter's response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterKind {
    #[default]
    LowPass,
    HighPass,
    BandPass,
    Notch,
}

impl FilterKind {
    pub fn from_index(i: u32) -> FilterKind {
        match i {
            1 => FilterKind::HighPass,
            2 => FilterKind::BandPass,
            3 => FilterKind::Notch,
            _ => FilterKind::LowPass,
        }
    }
}

/// The state-variable filter's damping for a resonance 0..1: 2 (Q 0.5) down to 0.04 (Q 25).
/// At 0.3 it is about Butterworth (Q 0.7).
pub fn svf_k(resonance: f32) -> f32 {
    2.0 - 1.96 * resonance.clamp(0.0, 1.0)
}

/// The filter's frequency warp for a cutoff, held below Nyquist, at the standard rate
/// ([`crate::STANDARD_RATE`]).
#[inline]
pub fn svf_g(freq: f32) -> f32 {
    svf_g_at(freq, crate::STANDARD_RATE as f32)
}

/// [`svf_g`] at sample rate `fs`.
#[inline]
pub fn svf_g_at(freq: f32, fs: f32) -> f32 {
    (std::f32::consts::PI * freq.clamp(10.0, 0.45 * fs) / fs).tan()
}

/// A zero-delay-feedback state-variable filter's coefficients (Andrew Simper's, Cytomic).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvfCoefs {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}

impl SvfCoefs {
    pub fn new(g: f32, k: f32) -> Self {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self {
            a1,
            a2,
            a3: g * a2,
            k,
        }
    }
}

/// One channel of the state-variable filter.
#[derive(Debug, Clone, Copy, Default)]
pub struct Svf {
    /// The two integrators' states.
    pub ic1: f32,
    pub ic2: f32,
}

impl Svf {
    /// One frame: the filter's response of `kind` to `x`.
    #[inline]
    pub fn tick(&mut self, c: &SvfCoefs, kind: FilterKind, x: f32) -> f32 {
        let v3 = x - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        match kind {
            FilterKind::LowPass => v2,
            FilterKind::HighPass => x - c.k * v1 - v2,
            // Scaled to unity at the centre, whatever the resonance.
            FilterKind::BandPass => c.k * v1,
            FilterKind::Notch => x - c.k * v1,
        }
    }

    /// Flushes denormals and recovers from a blow-up.
    pub fn flush(&mut self) {
        crate::gain::flush(&mut self.ic1);
        crate::gain::flush(&mut self.ic2);
    }
}

/// The analogue filter's gain at `freq` (what the digital one matches, warped near Nyquist), for
/// tests and the curve.
pub fn filter_magnitude(kind: FilterKind, cutoff: f32, resonance: f32, freq: f32) -> f32 {
    let w = freq / cutoff;
    let k = svf_k(resonance);
    let re = 1.0 - w * w;
    let im = k * w;
    let d = (re * re + im * im).sqrt();
    match kind {
        FilterKind::LowPass => 1.0 / d,
        FilterKind::HighPass => w * w / d,
        FilterKind::BandPass => k * w / d,
        FilterKind::Notch => re.abs() / d,
    }
}
