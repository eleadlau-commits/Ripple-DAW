//! Ripple's pure DSP: the arithmetic devices are made of (filters, LFOs, the FFT and
//! convolution, phase vocoding, oversampling, smoothing, gains), with no engine types, so the
//! engine, the Device SDK, device packs, plug-ins and other apps (Livestage) can all use it.
//!
//! Nothing here allocates once made, except where a constructor says so (control side only).
//! A function that depends on the sample rate takes it (`*_at(.., fs)`); its plain-named twin
//! runs at Ripple's standard rate, [`STANDARD_RATE`].

pub mod biquad;
pub mod convolution;
pub mod gain;
pub mod interp;
pub mod lfo;
pub mod mix;
pub mod oversample;
pub mod pvoc;
// The lanes name their arithmetic `add`, `mul`, ... on purpose: they are not `std::ops`, each
// is one instruction, spelled out where it runs.
#[allow(clippy::should_implement_trait)]
pub mod simd;
pub mod smooth;
pub mod svf;

/// Ripple's standard sample rate (the engine's own: audio at any other rate is converted on
/// import). Devices read the rate they run at from their context; this is the default.
pub const STANDARD_RATE: u32 = 48_000;

/// Where the song is, for tempo-synced LFOs and delays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub playing: bool,
    /// The position in quarter notes from bar one, at the block's start.
    pub quarters: f64,
    /// Frames per beat (a quarter note) at the song's tempo.
    pub frames_per_beat: f64,
}

impl Clock {
    /// Stopped, at 120 bpm.
    pub const STOPPED: Clock = Clock {
        playing: false,
        quarters: 0.0,
        frames_per_beat: STANDARD_RATE as f64 / 2.0,
    };
}
