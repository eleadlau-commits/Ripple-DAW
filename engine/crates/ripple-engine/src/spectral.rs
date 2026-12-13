//! Spectral Time and Spectral Resonator: effects that work on the sound's short-time spectrum.
//!
//! Both run a short-time Fourier transform ([`Stft`]): frames of [`N`] frames under a Hann
//! window, a new one every [`HOP`] (four times overlapped), changed in the frequency domain,
//! transformed back and overlap-added under the same window (weighted overlap-add; J. B. Allen,
//! "Short term spectral analysis, synthesis, and modification by discrete Fourier transform",
//! IEEE Trans. ASSP 25(3), 1977; J. O. Smith, *Spectral Audio Signal Processing*, CCRMA 2011).
//! Untouched, the output is the input exactly, [`N`] frames late (reported as the device's
//! latency, so the engine lines it up). Both channels share one complex FFT (the left in the
//! real part, the right in the imaginary part, split by conjugate symmetry), the same trick as
//! [`crate::convolution`].
//!
//! **Spectral Time** freezes and delays the spectrum:
//! * the freezer holds a frame: each bin keeps its level and its phase turns on at the bin's
//!   true frequency, measured from the two frames before the freeze (the phase vocoder: J. L.
//!   Flanagan and R. M. Golden, "Phase vocoder", Bell System Technical Journal 45, 1966; M.
//!   Dolson, "The phase vocoder: a tutorial", Computer Music Journal 10(4), 1986). The phase
//!   turns by multiplying with a fixed unit rotor per bin, so a held frame costs no sine or
//!   cosine; it fades in and out over `fade`, and can refreeze on the beat;
//! * the delay holds past frames in a ring and gives each bin its own delay (whole hops): the
//!   time, tilted so the highs come sooner or later, sprayed at random per bin, limited by a
//!   mask to the highs or the lows, the left and right spread apart, with feedback that shifts
//!   the spectrum up or down on each pass (the spectral delay of e.g. "Spectral delays",
//!   in V. Verfaille, U. Zölzer, D. Arfib, "Adaptive Digital Audio Effects (A-DAFx)", IEEE
//!   Trans. ASLP 14(5), 2006, and Zölzer (ed.), *DAFX*, 2nd ed., ch. 7).
//!
//! **Spectral Resonator** makes the input ring at a pitch: the input's spectrum, shifted, is
//! weighed by a comb of harmonic peaks (`harmonics` partials of the pitch, stretched, tilted,
//! up to four unison voices detuned), and each bin's level holds on and decays (`decay`) when the
//! input falls. Each bin resynthesises at the frequency of the partial it belongs to (its phase
//! turned by that partial's rotor), so the resonance is a clean tone rather than the input's
//! noise. The pitch is a MIDI note number, which automation and MIDI mapping can move.
//!
//! Everything (frames, rings, rotors) is made with the device; nothing is allocated while it
//! runs. The rotors and masks are worked out when a setting changes.

use crate::convolution::Fft;
use crate::effects::Clock;
use crate::SAMPLE_RATE;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Spreads the devices' frames over the blocks: each new one starts its hop a step on, so the
/// tracks' transforms don't all land in the same block.
static STAGGER: AtomicUsize = AtomicUsize::new(0);

const FS: f32 = SAMPLE_RATE as f32;
/// The frame and hop, frames.
pub const N: usize = 2048;
pub const HOP: usize = N / 4;
/// Bins 0..=N/2.
pub const BINS: usize = N / 2 + 1;
/// The overlap-add's gain with a Hann window on both sides, four times overlapped: 3/8 · 4.
const OLA: f32 = 1.5;

/// The short-time transform's buffers and the overlap-add.
pub struct Stft {
    fft: Fft,
    win: Box<[f32]>,
    input: [Box<[f32]>; 2],
    out: [Box<[f32]>; 2],
    re: Box<[f32]>,
    im: Box<[f32]>,
    /// The next input write (also the oldest input) and the next output.
    w: usize,
    o: usize,
    count: usize,
}

impl std::fmt::Debug for Stft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Stft")
    }
}

/// One frame's spectra, bins 0..=N/2, per channel (real and imaginary parts apart).
pub struct Spectra {
    pub re: [Box<[f32]>; 2],
    pub im: [Box<[f32]>; 2],
}

impl Default for Spectra {
    fn default() -> Self {
        let z = || vec![0.0f32; BINS].into_boxed_slice();
        Self {
            re: [z(), z()],
            im: [z(), z()],
        }
    }
}

impl Default for Stft {
    fn default() -> Self {
        let z = || vec![0.0f32; N].into_boxed_slice();
        Self {
            fft: Fft::new(N),
            win: (0..N)
                .map(|n| 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / N as f64).cos() as f32)
                .collect(),
            input: [z(), z()],
            out: [z(), z()],
            re: z(),
            im: z(),
            w: 0,
            o: 0,
            count: (STAGGER.fetch_add(1, Ordering::Relaxed) * 128 + 64) % HOP,
        }
    }
}

impl Stft {
    /// Runs a block: the output is the frames, changed by `change` (given the spectra and the
    /// frame's position in the block), N frames late; `dry` gets the input N frames late.
    pub fn run(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        dry: &mut [[f32; 2]],
        spec: &mut Spectra,
        mut change: impl FnMut(&mut Spectra, usize),
    ) {
        let mask = N - 1;
        for i in 0..left.len().min(right.len()) {
            let w = self.w;
            dry[i] = [self.input[0][w], self.input[1][w]];
            self.input[0][w] = left[i];
            self.input[1][w] = right[i];
            self.w = (w + 1) & mask;
            let o = self.o;
            left[i] = self.out[0][o];
            right[i] = self.out[1][o];
            self.out[0][o] = 0.0;
            self.out[1][o] = 0.0;
            self.o = (o + 1) & mask;
            self.count += 1;
            if self.count == HOP {
                self.count = 0;
                self.frame(spec, i, &mut change);
            }
        }
    }

    fn frame(
        &mut self,
        spec: &mut Spectra,
        at: usize,
        change: &mut impl FnMut(&mut Spectra, usize),
    ) {
        let mask = N - 1;
        let (re, im) = (&mut self.re, &mut self.im);
        for n in 0..N {
            let j = (self.w + n) & mask;
            re[n] = self.input[0][j] * self.win[n];
            im[n] = self.input[1][j] * self.win[n];
        }
        self.fft.forward(re, im);
        for k in 0..BINS {
            let j = (N - k) & mask;
            let (a, b, c, d) = (re[k], im[k], re[j], im[j]);
            spec.re[0][k] = 0.5 * (a + c);
            spec.im[0][k] = 0.5 * (b - d);
            spec.re[1][k] = 0.5 * (b + d);
            spec.im[1][k] = -0.5 * (a - c);
        }
        change(spec, at);
        // Back: Y = L + iR, with the upper half from conjugate symmetry.
        for k in 0..BINS {
            re[k] = spec.re[0][k] - spec.im[1][k];
            im[k] = spec.im[0][k] + spec.re[1][k];
        }
        for k in BINS..N {
            let j = N - k;
            re[k] = spec.re[0][j] + spec.im[1][j];
            im[k] = -spec.im[0][j] + spec.re[1][j];
        }
        self.fft.inverse_unscaled(re, im);
        let scale = 1.0 / (N as f32 * OLA);
        for n in 0..N {
            let j = (self.o + n) & mask;
            let g = self.win[n] * scale;
            self.out[0][j] += re[n] * g;
            self.out[1][j] += im[n] * g;
        }
    }
}

/// A bin's centre frequency, Hz.
#[inline]
pub fn bin_hz(k: usize) -> f32 {
    bin_hz_at(k, FS)
}

/// [`bin_hz`] at sample rate `fs`.
#[inline]
pub fn bin_hz_at(k: usize, fs: f32) -> f32 {
    k as f32 * fs / N as f32
}

/// The phase a bin's true frequency turns by over a hop, from its phase in two frames a hop
/// apart (the phase vocoder's instantaneous frequency): the expected turn plus the deviation
/// wrapped to ±π.
pub fn hop_turn(k: usize, before: f32, now: f32) -> f32 {
    let pi = std::f32::consts::PI;
    let expected = std::f32::consts::TAU * k as f32 * HOP as f32 / N as f32;
    let mut dev = now - before - expected;
    dev -= std::f32::consts::TAU * ((dev + pi) / std::f32::consts::TAU).floor();
    expected + dev
}

// The hop is a quarter of the frame, so a bin's expected turn over a hop is a whole number of
// quarter turns: [`hop_rotor`] relies on it.
const _: () = assert!(N == 4 * HOP);

/// The unit rotor (cos, sin) of [`hop_turn`]`(k, arg before, arg now)`, made without atan2, sin
/// or cos: the expected turn is a whole number of quarter turns (HOP = N/4) and the deviation is
/// wrapped by whole turns, so the turn is the phase difference itself, mod 2π; its rotor is
/// `now · conj(before)`, both made unit. A zero (or not finite) value counts as phase 0, as
/// atan2 gives for zero.
#[inline]
pub fn hop_rotor(before: [f32; 2], now: [f32; 2]) -> [f32; 2] {
    let unit = |[re, im]: [f32; 2]| {
        let m = (re * re + im * im).sqrt();
        if m > 0.0 && m.is_finite() {
            [re / m, im / m]
        } else {
            [1.0, 0.0]
        }
    };
    let ([a, b], [c, d]) = (unit(now), unit(before));
    [a * c + b * d, b * c - a * d]
}

/// A fixed pseudo-random value 0..1 for bin `k` (a hash: the same every time).
fn bin_random(k: usize, seed: u32) -> f32 {
    let mut x = (k as u32).wrapping_mul(0x9e37_79b9) ^ seed;
    x ^= x >> 16;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^= x >> 16;
    x as f32 / u32::MAX as f32
}

// ---- Spectral Time ----

pub const SPECTRAL_TIME_FLOATS: usize = 17;
/// The delay's ring, hops (about 2 s).
pub const HISTORY: usize = 192;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectralTimeSettings {
    pub on: bool,
    /// Held: the spectrum freezes.
    pub freeze: bool,
    /// Refreezes every `freeze_beats` while the song plays (while frozen).
    pub retrigger: bool,
    pub freeze_beats: f32,
    /// The freeze's fade in and out, ms.
    pub fade_ms: f32,
    pub delay: bool,
    pub sync: bool,
    pub beats: f32,
    pub ms: f32,
    pub feedback: f32,
    /// -1..1: the highs come sooner (−) or later (+).
    pub tilt: f32,
    /// 0..1: each bin's delay moved at random by up to the delay time.
    pub spray: f32,
    /// -1..1: only the lows (−) or the highs (+) are delayed, by this much of the spectrum.
    pub mask: f32,
    /// Hz the delayed spectrum moves by on each pass (-1000..1000).
    pub shift: f32,
    /// 0..1: the left and right delays apart.
    pub stereo: f32,
    /// The delay against the frozen or passing spectrum, and dry against wet.
    pub delay_mix: f32,
    pub mix: f32,
}

impl Default for SpectralTimeSettings {
    fn default() -> Self {
        Self {
            on: false,
            freeze: false,
            retrigger: false,
            freeze_beats: 1.0,
            fade_ms: 100.0,
            delay: true,
            sync: false,
            beats: 0.5,
            ms: 300.0,
            feedback: 0.5,
            tilt: 0.0,
            spray: 0.0,
            mask: 0.0,
            shift: 0.0,
            stereo: 0.0,
            delay_mix: 0.5,
            mix: 0.5,
        }
    }
}

impl SpectralTimeSettings {
    /// on, freeze, retrigger, freeze beats, fade (ms), delay on, sync, beats, ms, feedback,
    /// tilt, spray, mask, shift (Hz), stereo, delay mix, mix.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < SPECTRAL_TIME_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            freeze: v[1] >= 0.5,
            retrigger: v[2] != 0.0,
            freeze_beats: v[3].clamp(0.25, 16.0),
            fade_ms: v[4].clamp(0.0, 2000.0),
            delay: v[5] != 0.0,
            sync: v[6] != 0.0,
            beats: v[7].clamp(0.125, 4.0),
            ms: v[8].clamp(20.0, 2000.0),
            feedback: v[9].clamp(0.0, 0.95),
            tilt: v[10].clamp(-1.0, 1.0),
            spray: v[11].clamp(0.0, 1.0),
            mask: v[12].clamp(-1.0, 1.0),
            shift: v[13].clamp(-1000.0, 1000.0),
            stereo: v[14].clamp(0.0, 1.0),
            delay_mix: v[15].clamp(0.0, 1.0),
            mix: v[16].clamp(0.0, 1.0),
        })
    }

    pub fn to_floats(&self) -> [f32; SPECTRAL_TIME_FLOATS] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            b(self.freeze),
            b(self.retrigger),
            self.freeze_beats,
            self.fade_ms,
            b(self.delay),
            b(self.sync),
            self.beats,
            self.ms,
            self.feedback,
            self.tilt,
            self.spray,
            self.mask,
            self.shift,
            self.stereo,
            self.delay_mix,
            self.mix,
        ]
    }
}

/// Bin `k`'s delay in hops (1..HISTORY-1) for a base delay of `hops`, or 0 where the mask
/// leaves it undelayed.
pub fn bin_delay(s: &SpectralTimeSettings, hops: f32, k: usize, side: usize) -> u16 {
    let x = k as f32 / (BINS - 1) as f32;
    if s.mask > 0.0 && x < s.mask || s.mask < 0.0 && x > 1.0 + s.mask {
        return 0;
    }
    let spread = if side == 0 {
        1.0 - 0.5 * s.stereo
    } else {
        1.0 + 0.5 * s.stereo
    };
    let tilt = (1.0 + s.tilt * (2.0 * x - 1.0)).max(0.05);
    // Sprayed in bands of 16 bins (a cache line of the ring each), not bin by bin: the same
    // smear, read a line at a time.
    let spray = 1.0 + s.spray * (2.0 * bin_random(k / 16, 0x51ed_270b + side as u32) - 1.0);
    (hops * spread * tilt * spray)
        .round()
        .clamp(1.0, (HISTORY - 1) as f32) as u16
}

/// The buffers Spectral Time is made with.
struct TimeMemory {
    stft: Stft,
    spec: Spectra,
    /// Past frames for the delay: [side][hop * BINS + bin], (real, imaginary) together.
    hist: [Box<[[f32; 2]]>; 2],
    /// The frozen frame (levels as a turning complex value per bin) and its rotors.
    frozen_re: [Box<[f32]>; 2],
    frozen_im: [Box<[f32]>; 2],
    rot_re: [Box<[f32]>; 2],
    rot_im: [Box<[f32]>; 2],
    /// The frame before (for the phase vocoder's frequencies).
    last_re: [Box<[f32]>; 2],
    last_im: [Box<[f32]>; 2],
    /// Per side and bin: the delay in hops (0: not delayed).
    delay: [Box<[u16]>; 2],
    /// This hop's delayed bins (read before the ring is written).
    out_re: Box<[f32]>,
    out_im: Box<[f32]>,
    dry: Box<[[f32; 2]]>,
}

impl Default for TimeMemory {
    fn default() -> Self {
        let b = || vec![0.0f32; BINS].into_boxed_slice();
        let h = || vec![[0.0f32; 2]; BINS * HISTORY].into_boxed_slice();
        Self {
            stft: Stft::default(),
            spec: Spectra::default(),
            hist: [h(), h()],
            frozen_re: [b(), b()],
            frozen_im: [b(), b()],
            rot_re: [b(), b()],
            rot_im: [b(), b()],
            last_re: [b(), b()],
            last_im: [b(), b()],
            delay: [
                vec![0u16; BINS].into_boxed_slice(),
                vec![0u16; BINS].into_boxed_slice(),
            ],
            out_re: b(),
            out_im: b(),
            dry: vec![[0.0; 2]; 4096].into_boxed_slice(),
        }
    }
}

pub struct SpectralTime {
    s: SpectralTimeSettings,
    m: Box<TimeMemory>,
    hops: f32,
    /// The ring's next write.
    at: usize,
    /// The freeze's level now (0 live .. 1 frozen), and whether a frame is held.
    held: f32,
    captured: bool,
    /// The beat-cycle last refrozen in, and frames since the frozen frame was renormalised.
    cycle: i64,
    since: u32,
    /// The delay's settings the per-bin delays were worked out for.
    for_delay: (f32, f32, f32, f32, f32),
}

impl std::fmt::Debug for SpectralTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SpectralTime({:?})", self.s)
    }
}

impl Default for SpectralTime {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectralTime {
    /// A new Spectral Time with its buffers (allocates: control side).
    pub fn new() -> Self {
        Self {
            s: SpectralTimeSettings::default(),
            m: Box::default(),
            hops: 0.0,
            at: 0,
            held: 0.0,
            captured: false,
            cycle: i64::MIN,
            since: 0,
            for_delay: (f32::NAN, 0.0, 0.0, 0.0, 0.0),
        }
    }

    pub fn set(&mut self, s: &SpectralTimeSettings) {
        if s.freeze && !self.s.freeze {
            self.captured = false;
        }
        self.s = *s;
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn latency(&self) -> usize {
        if self.s.on {
            N
        } else {
            0
        }
    }

    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        if !self.s.on {
            return 0;
        }
        let d = self.delay_frames(frames_per_beat) * 2.0;
        let fb = if self.s.feedback > 0.0 {
            (-3.0 / self.s.feedback.log10()).min(100.0)
        } else {
            1.0
        };
        (N as f32 + d * (fb + 1.0)) as u64
    }

    fn delay_frames(&self, frames_per_beat: f64) -> f32 {
        if self.s.sync {
            (self.s.beats as f64 * frames_per_beat) as f32
        } else {
            self.s.ms * 0.001 * FS
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let hops = self.delay_frames(clock.frames_per_beat) / HOP as f32;
        // The per-bin delays are read only at a hop: worked out there, once for what this block
        // asks, not on every block a setting moves (automation moves one every block).
        let key = (hops, s.tilt, s.spray, s.mask, s.stereo);
        self.hops = hops;
        let fade_step = if s.fade_ms <= 0.0 {
            1.0
        } else {
            HOP as f32 / (s.fade_ms * 0.001 * FS)
        };
        let shift = (s.shift / (FS / N as f32)).round() as isize;
        let fpb = clock.frames_per_beat.max(1.0);
        let mut done = 0;
        let n = left.len().min(right.len());
        while done < n {
            let len = (n - done).min(self.m.dry.len());
            let (l, r) = (&mut left[done..done + len], &mut right[done..done + len]);
            let TimeMemory {
                stft,
                spec,
                hist,
                frozen_re,
                frozen_im,
                rot_re,
                rot_im,
                last_re,
                last_im,
                delay,
                out_re,
                out_im,
                dry,
            } = &mut *self.m;
            let held = &mut self.held;
            let captured = &mut self.captured;
            let cycle = &mut self.cycle;
            let since = &mut self.since;
            let at = &mut self.at;
            let for_delay = &mut self.for_delay;
            stft.run(l, r, &mut dry[..len], spec, |sp, i| {
                if s.delay && key != *for_delay {
                    *for_delay = key;
                    for (side, d) in delay.iter_mut().enumerate() {
                        for (k, v) in d.iter_mut().enumerate() {
                            *v = bin_delay(&s, hops, k, side);
                        }
                    }
                }
                // Refreezing on the beat.
                if s.freeze && s.retrigger && clock.playing {
                    let beat = clock.quarters + (done + i) as f64 / fpb;
                    let c = (beat / s.freeze_beats as f64).floor() as i64;
                    if c != *cycle {
                        *cycle = c;
                        *captured = false;
                    }
                }
                if s.freeze && !*captured {
                    for c in 0..2 {
                        // The rotors without atan2, sin or cos ([`hop_rotor`]): every
                        // instance refreezing on the same beat lands in the same few blocks.
                        for k in 0..BINS {
                            let (a, b) = (sp.re[c][k], sp.im[c][k]);
                            let [p, q] = hop_rotor([last_re[c][k], last_im[c][k]], [a, b]);
                            frozen_re[c][k] = a;
                            frozen_im[c][k] = b;
                            rot_re[c][k] = p;
                            rot_im[c][k] = q;
                        }
                    }
                    *captured = true;
                    *since = 0;
                }
                for c in 0..2 {
                    last_re[c].copy_from_slice(&sp.re[c]);
                    last_im[c].copy_from_slice(&sp.im[c]);
                }
                // The held frame turns on a hop; now and then its levels are set straight.
                let want = if s.freeze && *captured { 1.0 } else { 0.0 };
                *held += (want - *held).clamp(-fade_step, fade_step);
                if *captured && *held > 0.0 {
                    *since += 1;
                    let renorm = (*since).is_multiple_of(64);
                    for c in 0..2 {
                        for k in 0..BINS {
                            let (a, b) = (frozen_re[c][k], frozen_im[c][k]);
                            let (p, q) = (rot_re[c][k], rot_im[c][k]);
                            let (mut x, mut y) = (a * p - b * q, a * q + b * p);
                            if renorm {
                                let m0 = (a * a + b * b).sqrt();
                                let m1 = (x * x + y * y).sqrt();
                                if m1 > 0.0 {
                                    x *= m0 / m1;
                                    y *= m0 / m1;
                                }
                            }
                            frozen_re[c][k] = x;
                            frozen_im[c][k] = y;
                            let g = *held;
                            sp.re[c][k] += g * (x - sp.re[c][k]);
                            sp.im[c][k] += g * (y - sp.im[c][k]);
                        }
                    }
                }
                if !s.delay {
                    return;
                }
                let w = *at;
                let (dm, keep) = (s.delay_mix, 1.0 - s.delay_mix);
                for c in 0..2 {
                    let h = &mut hist[c];
                    // The delayed bins, read before this hop is written.
                    for k in 0..BINS {
                        let d = delay[c][k] as usize;
                        if d == 0 {
                            out_re[k] = 0.0;
                            out_im[k] = 0.0;
                        } else {
                            let row = if d > w { w + HISTORY - d } else { w - d };
                            let j = row * BINS + k;
                            [out_re[k], out_im[k]] = h[j];
                        }
                    }
                    let fb = s.feedback;
                    for k in 0..BINS {
                        let (xr, xi) = (sp.re[c][k], sp.im[c][k]);
                        // Feedback from the bin `shift` below (the spectrum moves up).
                        let src = k as isize - shift;
                        let (fr, fi) = if (0..BINS as isize).contains(&src) {
                            (out_re[src as usize], out_im[src as usize])
                        } else {
                            (0.0, 0.0)
                        };
                        let (mut a, mut b) = (xr + fb * fr, xi + fb * fi);
                        if a.abs() < 1e-20 || !a.is_finite() {
                            a = 0.0;
                        }
                        if b.abs() < 1e-20 || !b.is_finite() {
                            b = 0.0;
                        }
                        h[w * BINS + k] = [a, b];
                        sp.re[c][k] = xr * keep + out_re[k] * dm;
                        sp.im[c][k] = xi * keep + out_im[k] * dm;
                    }
                }
                *at = (w + 1) % HISTORY;
            });
            let (dry_g, wet) = (1.0 - s.mix, s.mix);
            for i in 0..len {
                l[i] = dry[i][0] * dry_g + l[i] * wet;
                r[i] = dry[i][1] * dry_g + r[i] * wet;
            }
            done += len;
        }
    }
}

// ---- Spectral Resonator ----

pub const SPECTRAL_RESONATOR_FLOATS: usize = 11;
/// Partials per voice, voices.
pub const PARTIALS: usize = 64;
pub const UNISON: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectralResonatorSettings {
    pub on: bool,
    /// The pitch, a MIDI note number (24..108, fractional).
    pub pitch: f32,
    /// How long a resonance rings once the input falls, ms.
    pub decay_ms: f32,
    /// Partials (1..64).
    pub harmonics: f32,
    /// -1..1: the partials squeezed (−) or stretched (+).
    pub stretch: f32,
    /// The input shifted before it resonates, semitones (-24..24).
    pub shift: f32,
    /// -1..1: the partials' levels falling (−) or rising (+).
    pub tilt: f32,
    /// 0..1: each partial's peak, wide to narrow.
    pub sharpness: f32,
    /// Voices (1..4) and their spread, cents (0..50).
    pub unison: f32,
    pub detune: f32,
    pub mix: f32,
}

impl Default for SpectralResonatorSettings {
    fn default() -> Self {
        Self {
            on: false,
            pitch: 48.0,
            decay_ms: 800.0,
            harmonics: 24.0,
            stretch: 0.0,
            shift: 0.0,
            tilt: -0.3,
            sharpness: 0.6,
            unison: 1.0,
            detune: 12.0,
            mix: 0.5,
        }
    }
}

impl SpectralResonatorSettings {
    /// on, pitch (MIDI note), decay (ms), harmonics, stretch, shift (st), tilt, sharpness,
    /// unison, detune (cents), mix.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < SPECTRAL_RESONATOR_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            pitch: v[1].clamp(24.0, 108.0),
            decay_ms: v[2].clamp(10.0, 20_000.0),
            harmonics: v[3].clamp(1.0, PARTIALS as f32).round(),
            stretch: v[4].clamp(-1.0, 1.0),
            shift: v[5].clamp(-24.0, 24.0),
            tilt: v[6].clamp(-1.0, 1.0),
            sharpness: v[7].clamp(0.0, 1.0),
            unison: v[8].clamp(1.0, UNISON as f32).round(),
            detune: v[9].clamp(0.0, 50.0),
            mix: v[10].clamp(0.0, 1.0),
        })
    }

    pub fn to_floats(&self) -> [f32; SPECTRAL_RESONATOR_FLOATS] {
        [
            self.on as u32 as f32,
            self.pitch,
            self.decay_ms,
            self.harmonics,
            self.stretch,
            self.shift,
            self.tilt,
            self.sharpness,
            self.unison,
            self.detune,
            self.mix,
        ]
    }
}

/// Partial `h` (1, 2, ...)'s frequency over the fundamental, stretched.
#[inline]
pub fn partial_ratio(h: usize, stretch: f32) -> f32 {
    (h as f32).powf(1.0 + 0.25 * stretch)
}

/// The buffers Spectral Resonator is made with.
struct ResonatorMemory {
    stft: Stft,
    spec: Spectra,
    /// Per bin: the comb's weight, and the rotor of the partial it belongs to.
    comb: Box<[f32]>,
    rot_re: Box<[f32]>,
    rot_im: Box<[f32]>,
    /// Per side and bin: the resonance's level and its turning unit phase.
    level: [Box<[f32]>; 2],
    ph_re: Box<[f32]>,
    ph_im: Box<[f32]>,
    /// The input's levels, shifted.
    mag: Box<[f32]>,
    dry: Box<[[f32; 2]]>,
}

impl Default for ResonatorMemory {
    fn default() -> Self {
        let b = || vec![0.0f32; BINS].into_boxed_slice();
        Self {
            stft: Stft::default(),
            spec: Spectra::default(),
            comb: b(),
            rot_re: b(),
            rot_im: b(),
            level: [b(), b()],
            ph_re: vec![1.0f32; BINS].into_boxed_slice(),
            ph_im: b(),
            mag: b(),
            dry: vec![[0.0; 2]; 4096].into_boxed_slice(),
        }
    }
}

pub struct SpectralResonator {
    s: SpectralResonatorSettings,
    m: Box<ResonatorMemory>,
    since: u32,
    /// The comb is out of date: made again at the next hop (where it is read), so a setting
    /// moved on every block (automation, a macro) costs one comb a hop, not one a block.
    stale: bool,
}

impl std::fmt::Debug for SpectralResonator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SpectralResonator({:?})", self.s)
    }
}

impl Default for SpectralResonator {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectralResonator {
    /// A new Spectral Resonator with its buffers (allocates: control side).
    pub fn new() -> Self {
        let mut m = Box::<ResonatorMemory>::default();
        let s = SpectralResonatorSettings::default();
        make_comb(&s, &mut m.comb, &mut m.rot_re, &mut m.rot_im);
        Self {
            s,
            m,
            since: 0,
            stale: false,
        }
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn latency(&self) -> usize {
        if self.s.on {
            N
        } else {
            0
        }
    }

    pub fn tail(&self) -> u64 {
        if self.s.on {
            (N as f32 + self.s.decay_ms * 0.001 * FS * 1.2) as u64
        } else {
            0
        }
    }

    pub fn set(&mut self, s: &SpectralResonatorSettings) {
        let comb_changed = (
            s.pitch,
            s.harmonics,
            s.stretch,
            s.tilt,
            s.sharpness,
            s.unison,
            s.detune,
        ) != (
            self.s.pitch,
            self.s.harmonics,
            self.s.stretch,
            self.s.tilt,
            self.s.sharpness,
            self.s.unison,
            self.s.detune,
        );
        self.s = *s;
        self.stale |= comb_changed;
    }
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let g = (10f32).powf(-3.0 * HOP as f32 / (s.decay_ms * 0.001 * FS));
        let ratio = (s.shift / 12.0).exp2();
        let mut done = 0;
        let n = left.len().min(right.len());
        while done < n {
            let len = (n - done).min(self.m.dry.len());
            let (l, r) = (&mut left[done..done + len], &mut right[done..done + len]);
            let ResonatorMemory {
                stft,
                spec,
                comb,
                rot_re,
                rot_im,
                level,
                ph_re,
                ph_im,
                mag,
                dry,
            } = &mut *self.m;
            let since = &mut self.since;
            let stale = &mut self.stale;
            stft.run(l, r, &mut dry[..len], spec, |sp, _| {
                if *stale {
                    make_comb(&s, comb, rot_re, rot_im);
                    *stale = false;
                }
                *since += 1;
                // The phases turn on a hop (shared by both sides); now and then set to unit.
                let renorm = (*since).is_multiple_of(64);
                for k in 0..BINS {
                    let (a, b) = (ph_re[k], ph_im[k]);
                    let (p, q) = (rot_re[k], rot_im[k]);
                    let (mut x, mut y) = (a * p - b * q, a * q + b * p);
                    if renorm {
                        let m = (x * x + y * y).sqrt().max(1e-12);
                        x /= m;
                        y /= m;
                    }
                    ph_re[k] = x;
                    ph_im[k] = y;
                }
                for c in 0..2 {
                    for k in 0..BINS {
                        mag[k] = (sp.re[c][k] * sp.re[c][k] + sp.im[c][k] * sp.im[c][k]).sqrt();
                    }
                    let lv = &mut level[c];
                    for k in 0..BINS {
                        // The shifted input's level here: what was at k / ratio.
                        let src = k as f32 / ratio;
                        let j = src as usize;
                        let e = if j + 1 < BINS {
                            let f = src - j as f32;
                            mag[j] + (mag[j + 1] - mag[j]) * f
                        } else {
                            0.0
                        };
                        let x = e * comb[k];
                        let held = lv[k] * g;
                        lv[k] = if x > held { x } else { held };
                        if lv[k] < 1e-12 {
                            lv[k] = 0.0;
                        }
                        sp.re[c][k] = lv[k] * ph_re[k];
                        sp.im[c][k] = lv[k] * ph_im[k];
                    }
                }
            });
            let (dry_g, wet) = (1.0 - s.mix, s.mix);
            for i in 0..len {
                l[i] = dry[i][0] * dry_g + l[i] * wet;
                r[i] = dry[i][1] * dry_g + r[i] * wet;
            }
            done += len;
        }
    }
}

/// Works out the Spectral Resonator's comb and each bin's rotor (the turn a hop of the partial
/// it belongs to; none for a bin no partial weighs). No allocation.
fn make_comb(
    s: &SpectralResonatorSettings,
    comb: &mut [f32],
    rot_re: &mut [f32],
    rot_im: &mut [f32],
) {
    // A bin no partial weighs keeps the rotor of a turn of 0.
    rot_re.fill(1.0);
    rot_im.fill(0.0);
    // Each bin keeps the partial whose peak weighs it most.
    let f0 = crate::fx2::note_hz(s.pitch);
    let bin_w = FS / N as f32;
    // The peak's half width in bins: 3 (wide) .. 0.6 (narrow).
    let width = 3.0 - 2.4 * s.sharpness;
    let voices = s.unison as usize;
    let mut best = [0.0f32; BINS];
    for v in 0..voices {
        let cents = if voices > 1 {
            s.detune * (2.0 * v as f32 / (voices - 1) as f32 - 1.0)
        } else {
            0.0
        };
        let fv = f0 * (cents / 1200.0).exp2();
        for h in 1..=s.harmonics as usize {
            let f = fv * partial_ratio(h, s.stretch);
            if f > 0.45 * FS {
                break;
            }
            let level = (h as f32).powf(1.5 * s.tilt) / (voices as f32).sqrt();
            // The partial's rotor, once for the bins it wins (the same numbers a bin's
            // own cos and sin of this turn give).
            let turn = std::f32::consts::TAU * f * HOP as f32 / FS;
            let (sin, cos) = (turn.sin(), turn.cos());
            let centre = f / bin_w;
            let lo = (centre - 3.0 * width).floor().max(1.0) as usize;
            let hi = ((centre + 3.0 * width).ceil() as usize).min(BINS - 1);
            for k in lo..=hi {
                let d = (k as f32 - centre) / width;
                let g = level * (-0.5 * d * d).exp();
                if g > best[k] {
                    best[k] = g;
                    rot_re[k] = cos;
                    rot_im[k] = sin;
                }
            }
        }
    }
    comb.copy_from_slice(&best[..comb.len()]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, frames: usize, amp: f32) -> Vec<f32> {
        (0..frames)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / FS).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn freq_of(x: &[f32]) -> f32 {
        let ups = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f32 * FS / x.len() as f32
    }

    #[test]
    fn an_untouched_transform_gives_the_input_back_late() {
        let mut t = SpectralTime::new();
        t.set(&SpectralTimeSettings {
            on: true,
            delay: false,
            mix: 1.0,
            ..Default::default()
        });
        let input: Vec<f32> = (0..20_000)
            .map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5)
            .collect();
        let mut l = input.clone();
        let mut r: Vec<f32> = input.iter().map(|x| -x).collect();
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            t.process(bl, br, &Clock::STOPPED);
        }
        for i in 2 * N..20_000 {
            assert!(
                (l[i] - input[i - N]).abs() < 1e-4,
                "{i}: {} {}",
                l[i],
                input[i - N]
            );
            assert!((r[i] + input[i - N]).abs() < 1e-4);
        }
        assert_eq!(t.latency(), N);
    }

    #[test]
    fn hop_turns_recover_a_bins_true_frequency() {
        // A 1000 Hz sine: bin 42.67; near bin 43 its phase turns 2π·1000·HOP/FS a hop.
        let want = std::f32::consts::TAU * 1000.0 * HOP as f32 / FS;
        let before = 0.3f32;
        let now = before + want;
        let wrap = |x: f32| x - std::f32::consts::TAU * (x / std::f32::consts::TAU).round();
        let got = hop_turn(43, wrap(before), wrap(now));
        assert!((wrap(got - want)).abs() < 1e-4);
        assert!((got - want).abs() < 0.1, "{got} {want}");
    }

    #[test]
    fn a_frozen_spectrum_holds_steady() {
        let mut t = SpectralTime::new();
        let mut s = SpectralTimeSettings {
            on: true,
            delay: false,
            fade_ms: 0.0,
            mix: 1.0,
            ..Default::default()
        };
        t.set(&s);
        let frames = 48_000 * 4;
        let mut l = sine(440.0, frames, 0.5);
        // Silence after the first half second: only the freeze can make sound.
        for x in &mut l[24_000..] {
            *x = 0.0;
        }
        let mut r = l.clone();
        let mut at = 0;
        while at < frames {
            if at >= 20_000 && !s.freeze {
                s.freeze = true;
                t.set(&s);
            }
            let end = (at + 128).min(frames);
            t.process(&mut l[at..end], &mut r[at..end], &Clock::STOPPED);
            at = end;
        }
        let a = rms(&l[48_000..72_000]);
        let b = rms(&l[168_000..192_000]);
        assert!(a > 0.2, "it holds: {a}");
        assert!((20.0 * (b / a).log10()).abs() < 1.0, "steady: {a} {b}");
        let f = freq_of(&l[100_000..192_000]);
        assert!((f - 440.0).abs() < 3.0, "{f}");
    }

    #[test]
    fn the_spectral_delay_delays_by_whole_hops() {
        let mut t = SpectralTime::new();
        t.set(&SpectralTimeSettings {
            on: true,
            delay: true,
            ms: (20 * HOP) as f32 / 48.0,
            feedback: 0.0,
            delay_mix: 1.0,
            mix: 1.0,
            ..Default::default()
        });
        let frames = 40_000;
        let mut l = vec![0.0f32; frames];
        l[5000] = 1.0;
        let mut r = l.clone();
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            t.process(bl, br, &Clock::STOPPED);
        }
        let (at, peak) =
            l.iter().enumerate().fold(
                (0, 0.0f32),
                |b, (i, &x)| if x.abs() > b.1 { (i, x.abs()) } else { b },
            );
        assert_eq!(at, 5000 + N + 20 * HOP);
        assert!((peak - 1.0).abs() < 0.01, "{peak}");
    }

    #[test]
    fn delays_follow_tilt_mask_and_stereo() {
        let s = SpectralTimeSettings {
            tilt: 1.0,
            ..Default::default()
        };
        assert!(bin_delay(&s, 20.0, 900, 0) > bin_delay(&s, 20.0, 50, 0));
        let s = SpectralTimeSettings {
            mask: 0.5,
            ..Default::default()
        };
        assert_eq!(bin_delay(&s, 20.0, 100, 0), 0);
        assert_eq!(bin_delay(&s, 20.0, 900, 0), 20);
        let s = SpectralTimeSettings {
            stereo: 1.0,
            ..Default::default()
        };
        assert_eq!(bin_delay(&s, 20.0, 300, 0), 10);
        assert_eq!(bin_delay(&s, 20.0, 300, 1), 30);
        assert_eq!(bin_delay(&s, 1000.0, 300, 1), (HISTORY - 1) as u16);
    }

    #[test]
    fn the_resonator_rings_at_its_pitch() {
        let mut res = SpectralResonator::new();
        res.set(&SpectralResonatorSettings {
            on: true,
            pitch: 57.0, // A3, 220 Hz
            harmonics: 8.0,
            decay_ms: 2000.0,
            sharpness: 1.0,
            tilt: 0.0,
            mix: 1.0,
            ..Default::default()
        });
        // Noise in for half a second, then silence: it rings on.
        let frames = 72_000;
        let mut x = 0x1234_5678u32;
        let mut l: Vec<f32> = (0..frames)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                if i < 24_000 {
                    (x as f32 / u32::MAX as f32) - 0.5
                } else {
                    0.0
                }
            })
            .collect();
        let mut r = l.clone();
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            res.process(bl, br);
        }
        let tail = &l[36_000..72_000];
        let at = |f: f64| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &v) in tail.iter().enumerate() {
                let p = std::f64::consts::TAU * f * i as f64 / FS as f64;
                re += v as f64 * p.cos();
                im += v as f64 * p.sin();
            }
            (re * re + im * im).sqrt()
        };
        assert!(rms(tail) > 1e-3, "it rings on");
        assert!(at(220.0) > 10.0 * at(310.0), "{} {}", at(220.0), at(310.0));
        assert!(at(440.0) > 10.0 * at(530.0));
        assert!(at(660.0) > 10.0 * at(600.0));
    }

    #[test]
    fn partials_stretch() {
        assert_eq!(partial_ratio(1, 1.0), 1.0);
        assert_eq!(partial_ratio(4, 0.0), 4.0);
        assert!(partial_ratio(4, 1.0) > 4.0);
        assert!(partial_ratio(4, -1.0) < 4.0);
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let s = SpectralTimeSettings {
            on: true,
            freeze: true,
            sync: true,
            ..Default::default()
        };
        assert_eq!(SpectralTimeSettings::from_floats(&s.to_floats()), Some(s));
        let r = SpectralResonatorSettings {
            on: true,
            unison: 3.0,
            ..Default::default()
        };
        assert_eq!(
            SpectralResonatorSettings::from_floats(&r.to_floats()),
            Some(r)
        );
    }

    fn noise(frames: usize, seed: u32) -> Vec<f32> {
        let mut x = seed;
        (0..frames)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32) - 0.5
            })
            .collect()
    }

    #[test]
    fn hop_rotors_turn_as_the_phase_vocoders_turns_do() {
        let mut x = 0x2545_f491u32;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as f32 / u32::MAX as f32
        };
        for _ in 0..20_000 {
            let k = (rnd() * (BINS - 1) as f32) as usize;
            let before = [rnd() - 0.5, rnd() - 0.5];
            let now = [rnd() - 0.5, rnd() - 0.5];
            let turn = hop_turn(k, before[1].atan2(before[0]), now[1].atan2(now[0]));
            let [p, q] = hop_rotor(before, now);
            // hop_turn's own rounding grows with k (its expected turn reaches 1,600 rad).
            assert!((p - turn.cos()).abs() < 2e-4, "{k}: {p} {}", turn.cos());
            assert!((q - turn.sin()).abs() < 2e-4, "{k}: {q} {}", turn.sin());
            assert!((p * p + q * q - 1.0).abs() < 1e-5);
        }
        // Zero is phase 0, as atan2 has it.
        let turn = hop_turn(3, 0.0, 0.7f32.atan2(0.2));
        let [p, q] = hop_rotor([0.0, 0.0], [0.2, 0.7]);
        assert!((p - turn.cos()).abs() < 1e-5 && (q - turn.sin()).abs() < 1e-5);
        assert_eq!(hop_rotor([0.0, 0.0], [0.0, 0.0]), [1.0, 0.0]);
        assert_eq!(hop_rotor([f32::NAN, 0.0], [0.0, 0.0]), [1.0, 0.0]);
    }

    /// The comb as it was made before (each bin's rotor from its own cos and sin).
    fn comb_bin_by_bin(s: &SpectralResonatorSettings) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let f0 = crate::fx2::note_hz(s.pitch);
        let bin_w = FS / N as f32;
        let width = 3.0 - 2.4 * s.sharpness;
        let voices = s.unison as usize;
        let (mut best, mut freq) = (vec![0.0f32; BINS], vec![0.0f32; BINS]);
        for v in 0..voices {
            let cents = if voices > 1 {
                s.detune * (2.0 * v as f32 / (voices - 1) as f32 - 1.0)
            } else {
                0.0
            };
            let fv = f0 * (cents / 1200.0).exp2();
            for h in 1..=s.harmonics as usize {
                let f = fv * partial_ratio(h, s.stretch);
                if f > 0.45 * FS {
                    break;
                }
                let level = (h as f32).powf(1.5 * s.tilt) / (voices as f32).sqrt();
                let centre = f / bin_w;
                let lo = (centre - 3.0 * width).floor().max(1.0) as usize;
                let hi = ((centre + 3.0 * width).ceil() as usize).min(BINS - 1);
                for k in lo..=hi {
                    let d = (k as f32 - centre) / width;
                    let g = level * (-0.5 * d * d).exp();
                    if g > best[k] {
                        best[k] = g;
                        freq[k] = f;
                    }
                }
            }
        }
        let turn = |k: usize| std::f32::consts::TAU * freq[k] * HOP as f32 / FS;
        let re = (0..BINS).map(|k| turn(k).cos()).collect();
        let im = (0..BINS).map(|k| turn(k).sin()).collect();
        (best, re, im)
    }

    #[test]
    fn the_comb_made_partial_by_partial_is_the_one_made_bin_by_bin() {
        for (pitch, harmonics, stretch, unison, sharpness) in [
            (48.0, 24.0, 0.0, 1.0, 0.6),
            (30.0, 64.0, 0.7, 4.0, 0.0),
            (100.0, 64.0, -1.0, 3.0, 1.0),
            (61.3, 7.0, 0.2, 2.0, 0.4),
        ] {
            let s = SpectralResonatorSettings {
                on: true,
                pitch,
                harmonics,
                stretch,
                unison,
                sharpness,
                detune: 30.0,
                tilt: 0.4,
                ..Default::default()
            };
            let (mut comb, mut re, mut im) = (vec![0.0; BINS], vec![0.0; BINS], vec![0.0; BINS]);
            make_comb(&s, &mut comb, &mut re, &mut im);
            let (c0, re0, im0) = comb_bin_by_bin(&s);
            assert_eq!(comb, c0);
            assert_eq!(re, re0);
            assert_eq!(im, im0);
        }
    }

    #[test]
    fn a_comb_made_at_the_hop_sounds_as_one_made_at_once() {
        // The pitch moves every block (automation); one resonator makes its comb as each setting
        // comes, the other at the next hop: the same output, bit for bit.
        let (mut lazy, mut eager) = (SpectralResonator::new(), SpectralResonator::new());
        // In step (each new transform starts its hop elsewhere).
        eager.m.stft.count = lazy.m.stft.count;
        let mut s = SpectralResonatorSettings {
            on: true,
            unison: 4.0,
            mix: 0.7,
            ..Default::default()
        };
        let input = noise(48_000, 0x1234_5678);
        let (mut a, mut b) = (input.clone(), input.clone());
        let (mut ar, mut br) = (input.clone(), input);
        let mut at = 0;
        for (i, block) in [32usize, 128, 7, 64, 300].iter().cycle().enumerate() {
            if at >= a.len() {
                break;
            }
            let end = (at + block).min(a.len());
            s.pitch = 40.0 + (i % 50) as f32 * 0.37;
            lazy.set(&s);
            eager.set(&s);
            let m = &mut *eager.m;
            make_comb(&s, &mut m.comb, &mut m.rot_re, &mut m.rot_im);
            eager.stale = false;
            lazy.process(&mut a[at..end], &mut ar[at..end]);
            eager.process(&mut b[at..end], &mut br[at..end]);
            at = end;
        }
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
        assert!(ar.iter().zip(&br).all(|(x, y)| x.to_bits() == y.to_bits()));
        assert!(rms(&a[24_000..]) > 1e-3);
    }

    #[test]
    fn delays_worked_out_at_the_hop_sound_as_ones_worked_out_each_block() {
        // Spray and tilt move every block; one Spectral Time works its delays out as they come
        // (as it did), the other at the next hop: the same output, bit for bit.
        let (mut lazy, mut eager) = (SpectralTime::new(), SpectralTime::new());
        eager.m.stft.count = lazy.m.stft.count;
        let mut s = SpectralTimeSettings {
            on: true,
            delay: true,
            feedback: 0.5,
            shift: 30.0,
            mix: 1.0,
            ..Default::default()
        };
        let input = noise(48_000, 0x0bad_f00d);
        let (mut a, mut b) = (input.clone(), input.clone());
        let (mut ar, mut br) = (input.clone(), input);
        let clock = Clock::STOPPED;
        let mut at = 0;
        for (i, block) in [32usize, 128, 7, 64, 300].iter().cycle().enumerate() {
            if at >= a.len() {
                break;
            }
            let end = (at + block).min(a.len());
            s.spray = (i % 40) as f32 / 40.0;
            s.tilt = ((i % 13) as f32 / 6.0) - 1.0;
            lazy.set(&s);
            eager.set(&s);
            let hops = eager.delay_frames(clock.frames_per_beat) / HOP as f32;
            for (side, d) in eager.m.delay.iter_mut().enumerate() {
                for (k, v) in d.iter_mut().enumerate() {
                    *v = bin_delay(&s, hops, k, side);
                }
            }
            eager.for_delay = (hops, s.tilt, s.spray, s.mask, s.stereo);
            lazy.process(&mut a[at..end], &mut ar[at..end], &clock);
            eager.process(&mut b[at..end], &mut br[at..end], &clock);
            at = end;
        }
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
        assert!(ar.iter().zip(&br).all(|(x, y)| x.to_bits() == y.to_bits()));
        assert!(rms(&a[24_000..]) > 1e-3);
    }
}
