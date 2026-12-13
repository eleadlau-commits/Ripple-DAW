//! Spectral Time: freezes and delays the spectrum (on the short-time transform,
//! [`crate::spectral::Stft`]).
//!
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
//! The frame and hop are the same number of frames at any rate ([`N`], [`HOP`]); the delay's
//! ring holds the same time ([`HISTORY`] hops at the standard rate).

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::Clock;
use crate::fx2::frames_at;
use crate::instrument::InstrumentInfo;
use crate::spectral::{bin_random, hop_rotor, Spectra, Stft, BINS, HOP, N};
use crate::SAMPLE_RATE;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 29;
/// How many numbers its settings take.
pub const FLOATS: usize = SPECTRAL_TIME_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/spectralTime.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 29,
    key: "spectralTime",
    name: "Spectral Time",
    role: Role::Audio,
    about: "Freezes and delays the sound in the frequency domain. Freeze holds a moment, by hand or on the beat; the delay spreads, tilts and shifts the frequencies with each echo, for shimmering trails.",
    fields: &[
        Field::flag("on", "On", false),
        Field::flag("freeze", "Freeze", false).param("Spectral Time freeze"),
        Field::flag("retrigger", "Retrigger", false),
        Field::linear("freezeBeats", "Freeze Beats", 0.25, 16.0, 1.0, "beats"),
        Field::linear("fade", "Fade", 0.0, 2000.0, 100.0, "ms"),
        Field::flag("delay", "Delay On", true),
        Field::flag("sync", "Sync", false),
        Field::linear("beats", "Delay Beats", 0.125, 4.0, 0.5, "beats"),
        Field::log("time", "Delay Time", 20.0, 2000.0, 300.0, "ms")
            .param("Spectral Time delay"),
        Field::linear("feedback", "Feedback", 0.0, 0.95, 0.5, "%")
            .param("Spectral Time feedback"),
        Field::linear("tilt", "Tilt", -1.0, 1.0, 0.0, "")
            .param("Spectral Time tilt"),
        Field::linear("spray", "Spray", 0.0, 1.0, 0.0, "%")
            .param("Spectral Time spray"),
        Field::linear("mask", "Mask", -1.0, 1.0, 0.0, ""),
        Field::linear("shift", "Frequency Shift", -1000.0, 1000.0, 0.0, "Hz")
            .param("Spectral Time shift"),
        Field::linear("stereo", "Stereo", 0.0, 1.0, 0.0, "%"),
        Field::linear("delayMix", "Delay Mix", 0.0, 1.0, 0.5, "%"),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "%")
            .param("Spectral Time dry/wet"),
    ],
    presets: &[
        ("Frozen Pad", &[("freeze", Value::Flag(true)), ("delay", Value::Flag(false)), ("fade", Value::Num(400.0)), ("mix", Value::Num(1.0))]),
        ("Spectral Echoes", &[("time", Value::Num(375.0)), ("feedback", Value::Num(0.6)), ("tilt", Value::Num(0.4)), ("delayMix", Value::Num(0.6))]),
        ("Smeared Shimmer", &[("spray", Value::Num(0.7)), ("shift", Value::Num(120.0)), ("feedback", Value::Num(0.7)), ("mix", Value::Num(0.4))]),
        ("Beat Freeze", &[("freeze", Value::Flag(true)), ("retrigger", Value::Flag(true)), ("freezeBeats", Value::Num(1.0)), ("fade", Value::Num(30.0)), ("delay", Value::Flag(false)), ("mix", Value::Num(1.0))]),
    ],
    round_trip: Some(|v| {
        SpectralTimeSettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "spectralTime", FLOATS, Role::Audio, |m| {
    Box::new(SpectralTimeUnit(Box::new(SpectralTime::at_rate(m.sample_rate))))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Spectral Time: its frames and delay ring made with it.
pub struct SpectralTimeUnit(Box<SpectralTime>);

/// A new Spectral Time at the standard rate (control side: allocates).
pub fn spectral_time_unit() -> Box<dyn Unit> {
    Box::new(SpectralTimeUnit(Box::default()))
}

impl Unit for SpectralTimeUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = SpectralTimeSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, frames_per_beat: f64) -> u64 {
        self.0.tail(frames_per_beat)
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
}

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

pub const SPECTRAL_TIME_FLOATS: usize = 17;
/// The delay's ring, hops (about 2 s), at the standard rate.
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
/// leaves it undelayed (at the standard rate).
pub fn bin_delay(s: &SpectralTimeSettings, hops: f32, k: usize, side: usize) -> u16 {
    bin_delay_in(s, hops, k, side, HISTORY)
}

/// [`bin_delay`] for a ring of `history` hops.
pub fn bin_delay_in(
    s: &SpectralTimeSettings,
    hops: f32,
    k: usize,
    side: usize,
    history: usize,
) -> u16 {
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
        .clamp(1.0, (history - 1) as f32) as u16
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

impl TimeMemory {
    /// The buffers for a ring of `history` hops (allocates: control side).
    fn new(history: usize) -> Self {
        let b = || vec![0.0f32; BINS].into_boxed_slice();
        let h = || vec![[0.0f32; 2]; BINS * history].into_boxed_slice();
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
    /// The sample rate, Hz (from the device's context), and the delay's ring, hops.
    fs: f32,
    history: usize,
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
    /// A new Spectral Time with its buffers, at the standard rate (allocates: control side).
    pub fn new() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }

    /// A new Spectral Time for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let history = frames_at(HISTORY, fs).max(2);
        Self {
            fs,
            history,
            s: SpectralTimeSettings::default(),
            m: Box::new(TimeMemory::new(history)),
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
            self.s.ms * 0.001 * self.fs
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let (fs, history) = (self.fs, self.history);
        let hops = self.delay_frames(clock.frames_per_beat) / HOP as f32;
        // The per-bin delays are read only at a hop: worked out there, once for what this block
        // asks, not on every block a setting moves (automation moves one every block).
        let key = (hops, s.tilt, s.spray, s.mask, s.stereo);
        self.hops = hops;
        let fade_step = if s.fade_ms <= 0.0 {
            1.0
        } else {
            HOP as f32 / (s.fade_ms * 0.001 * fs)
        };
        let shift = (s.shift / (fs / N as f32)).round() as isize;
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
                            *v = bin_delay_in(&s, hops, k, side, history);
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
                            let row = if d > w { w + history - d } else { w - d };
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
                *at = (w + 1) % history;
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
    fn settings_come_back_from_their_numbers() {
        let s = SpectralTimeSettings {
            on: true,
            freeze: true,
            sync: true,
            ..Default::default()
        };
        assert_eq!(SpectralTimeSettings::from_floats(&s.to_floats()), Some(s));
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
