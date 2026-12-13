//! Align Delay: delays the left and right channels apart, to line up sources that reach the
//! listener at different times (two microphones on one source, a delay tower, a sub against the
//! mains). Its time is given in milliseconds, in samples, or as a distance (metres or feet,
//! the speed of sound following the air's temperature). Link moves both channels together.
//! Up to a second, read between frames (fractional), so a distance can be matched exactly.
//!
//! Sources (published; no code copied): the controls follow the "Align Delay" section of
//! Ableton's public Live 12 manual; the speed of sound in dry air, 331.3 √(1 + T / 273.15) m/s
//! (e.g. D. A. Bohn, "Environmental effects on the speed of sound", JAES 36(4), 1988); the
//! fractional read is the 4-point Hermite interpolation ([`crate::fx2::hermite`]).
//!
//! Its rings are made with the device; nothing is allocated after.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx2::read_ring;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/align-delay.js` has the same). Never
/// change it.
pub const CODE: u16 = 70;
pub const FLOATS: usize = ALIGN_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/alignDelay.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 70,
    key: "alignDelay",
    name: "Align Delay",
    role: crate::chain::Role::Audio,
    about: "Delays the left and right channels apart to line up sources that arrive at different times. Set the delay in milliseconds, in samples, or as a distance in metres or feet. With a distance the speed of sound follows the temperature you set.",
    fields: &[
        Field::flag("on", "On", true),
        Field::choice("mode", "Mode", &["time", "samples", "distance"], 0),
        Field::flag("link", "Link", false),
        Field::linear("celsius", "Celsius", -20.0, 50.0, 20.0, ""),
        Field::linear("leftMs", "Left", 0.0, 1000.0, 0.0, "ms")
            .param("Align Delay left"),
        Field::linear("rightMs", "Right", 0.0, 1000.0, 0.0, "ms")
            .param("Align Delay right"),
        Field::int("leftSamples", "Left Samples", 0.0, 48000.0, 0.0),
        Field::int("rightSamples", "Right Samples", 0.0, 48000.0, 0.0),
        Field::linear("leftDist", "Left distance", 0.0, 300.0, 0.0, "m")
            .param("Align Delay left distance"),
        Field::linear("rightDist", "Right distance", 0.0, 300.0, 0.0, "m")
            .param("Align Delay right distance"),
    ],
    extra: &[
        Field::flag("feet", "Feet", false),
    ],
    presets: &[
        ("Haas Widen", &[("leftMs", Value::Num(0.0)), ("rightMs", Value::Num(15.0))]),
        ("Sub to Mains 3 m", &[("mode", Value::Name("distance")), ("link", Value::Flag(true)), ("leftDist", Value::Num(3.0)), ("rightDist", Value::Num(3.0))]),
        ("Delay Tower 25 m", &[("mode", Value::Name("distance")), ("link", Value::Flag(true)), ("leftDist", Value::Num(25.0)), ("rightDist", Value::Num(25.0))]),
        ("Mic Spill Fix", &[("mode", Value::Name("samples")), ("leftSamples", Value::Num(0.0)), ("rightSamples", Value::Num(42.0))]),
    ],
    check: Check {
        card: "align-delay",
        heard: &[("leftMs", Value::Num(1000.0)), ("rightMs", Value::Num(1000.0))],
    },
    round_trip: Some(|v| AlignSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "alignDelay", FLOATS, Role::Audio, |m| {
    Box::new(AlignDelayUnit(AlignDelay::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Align Delay (12.5 m against 3 ms)", || {
    AlignSettings {
        mode: AlignMode::Distance,
        left_dist: 12.5,
        right_ms: 3.0,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub struct AlignDelayUnit(AlignDelay);

impl Unit for AlignDelayUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&AlignSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.s.on {
            self.0.fs as u64
        } else {
            0
        }
    }
}

// ---- Settings ----

pub const ALIGN_FLOATS: usize = 10;
/// The most samples Samples mode takes (one second at the standard rate; the delay itself is
/// held to a second at the rate it runs at).
pub const MAX_FRAMES: usize = 48_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlignMode {
    #[default]
    Time,
    Samples,
    Distance,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlignSettings {
    pub on: bool,
    pub mode: AlignMode,
    /// Both channels move together (the page keeps them equal; the engine reads the left).
    pub link: bool,
    /// The air's temperature, °C (-20..50), for Distance.
    pub celsius: f32,
    /// Each mode's times: ms, samples, metres.
    pub left_ms: f32,
    pub right_ms: f32,
    pub left_samples: f32,
    pub right_samples: f32,
    pub left_dist: f32,
    pub right_dist: f32,
}

impl Default for AlignSettings {
    fn default() -> Self {
        Self {
            on: true,
            mode: AlignMode::Time,
            link: false,
            celsius: 20.0,
            left_ms: 0.0,
            right_ms: 0.0,
            left_samples: 0.0,
            right_samples: 0.0,
            left_dist: 0.0,
            right_dist: 0.0,
        }
    }
}

impl AlignSettings {
    /// on, mode (time samples distance), link, temperature, left ms, right ms, left samples,
    /// right samples, left metres, right metres.
    pub fn to_floats(&self) -> [f32; ALIGN_FLOATS] {
        [
            self.on as u32 as f32,
            self.mode as u32 as f32,
            self.link as u32 as f32,
            self.celsius,
            self.left_ms,
            self.right_ms,
            self.left_samples,
            self.right_samples,
            self.left_dist,
            self.right_dist,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            mode: match at(1).round() as i32 {
                1 => AlignMode::Samples,
                2 => AlignMode::Distance,
                _ => AlignMode::Time,
            },
            link: at(2) >= 0.5,
            celsius: at(3).clamp(-20.0, 50.0),
            left_ms: at(4).clamp(0.0, 1000.0),
            right_ms: at(5).clamp(0.0, 1000.0),
            left_samples: at(6).round().clamp(0.0, MAX_FRAMES as f32),
            right_samples: at(7).round().clamp(0.0, MAX_FRAMES as f32),
            left_dist: at(8).clamp(0.0, 300.0),
            right_dist: at(9).clamp(0.0, 300.0),
        }
    }

    /// Each channel's delay, frames (fractional) at sample rate `fs`, at most a second.
    pub fn frames(&self, fs: f32) -> [f32; 2] {
        let (l, r) = match self.mode {
            AlignMode::Time => (ms_frames(self.left_ms, fs), ms_frames(self.right_ms, fs)),
            AlignMode::Samples => (self.left_samples, self.right_samples),
            AlignMode::Distance => (
                metres_frames_at(self.left_dist, self.celsius, fs),
                metres_frames_at(self.right_dist, self.celsius, fs),
            ),
        };
        let r = if self.link { l } else { r };
        [l.clamp(0.0, fs), r.clamp(0.0, fs)]
    }
}

// ---- Pure arithmetic ----

/// The speed of sound in dry air at `celsius`, m/s.
pub fn sound_speed(celsius: f32) -> f32 {
    331.3 * (1.0 + celsius / 273.15).max(0.0).sqrt()
}

pub fn ms_frames(ms: f32, fs: f32) -> f32 {
    ms * 0.001 * fs
}

/// The frames sound takes to cross `metres` at `celsius`, at the standard rate.
pub fn metres_frames(metres: f32, celsius: f32) -> f32 {
    metres_frames_at(metres, celsius, crate::SAMPLE_RATE as f32)
}

/// The frames sound takes to cross `metres` at `celsius`, at sample rate `fs`.
pub fn metres_frames_at(metres: f32, celsius: f32, fs: f32) -> f32 {
    metres / sound_speed(celsius) * fs
}

// ---- The DSP ----

pub struct AlignDelay {
    /// The sample rate, Hz.
    fs: f32,
    s: AlignSettings,
    ring: [Box<[f32]>; 2],
    write: usize,
    /// The delays read now and aimed at, frames.
    now: [f32; 2],
    aim: [f32; 2],
    /// Not yet set: the first settings are taken at once.
    fresh: bool,
}

impl AlignDelay {
    /// Makes its rings at the standard rate (allocates: control side).
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// Makes its rings for sample rate `fs`: room for a second, rounded up to a power of two
    /// (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let ring = (fs.max(1.0) as usize + 4).next_power_of_two();
        Self {
            fs,
            s: AlignSettings::default(),
            ring: [vec![0.0; ring].into_boxed_slice(), vec![0.0; ring].into_boxed_slice()],
            write: 0,
            now: [0.0; 2],
            aim: [0.0; 2],
            fresh: true,
        }
    }

    pub fn set(&mut self, s: &AlignSettings) {
        if s.on && (!self.s.on || self.fresh) {
            self.now = s.frames(self.fs);
            self.fresh = false;
        }
        self.s = *s;
        self.aim = s.frames(self.fs);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let n = left.len().min(right.len());
        if n == 0 {
            return;
        }
        let mask = self.ring[0].len() - 1;
        // A small change glides (at most 1/8 frame a frame, so it never jumps in pitch); a big
        // one crossfades from the old delay to the new over the block.
        let jump: [bool; 2] = std::array::from_fn(|c| (self.aim[c] - self.now[c]).abs() > 4.0);
        let step: [f32; 2] = std::array::from_fn(|c| {
            ((self.aim[c] - self.now[c]) / n as f32).clamp(-0.125, 0.125)
        });
        let read = |ring: &[f32], w: usize, d: f32| -> f32 {
            if d < 1e-4 {
                ring[w]
            } else if d < 1.0 {
                // Under a frame: between now and the frame before.
                let a = ring[w];
                a + (ring[w.wrapping_sub(1) & mask] - a) * d
            } else {
                read_ring(ring, w, d)
            }
        };
        for i in 0..n {
            let g = (i + 1) as f32 / n as f32;
            for (c, x) in [&mut left[i], &mut right[i]].into_iter().enumerate() {
                self.ring[c][self.write] = *x;
                let ring = &self.ring[c];
                *x = if jump[c] {
                    let a = read(ring, self.write, self.now[c]);
                    a + (read(ring, self.write, self.aim[c]) - a) * g
                } else {
                    self.now[c] += step[c];
                    read(ring, self.write, self.now[c])
                };
            }
            self.write = (self.write + 1) & mask;
        }
        for c in 0..2 {
            if jump[c] || (self.aim[c] - self.now[c]).abs() < 1e-3 {
                self.now[c] = self.aim[c];
            }
        }
    }
}

impl Default for AlignDelay {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_at(s: AlignSettings) -> [usize; 2] {
        let mut a = AlignDelay::new();
        a.set(&s);
        let mut l = vec![0.0; 4096];
        l[0] = 1.0;
        let mut r = l.clone();
        for (x, y) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            a.process(x, y);
        }
        let peak = |v: &[f32]| (0..v.len()).max_by(|&i, &j| v[i].abs().total_cmp(&v[j].abs())).unwrap();
        [peak(&l), peak(&r)]
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = AlignSettings {
            mode: AlignMode::Samples,
            left_samples: 37.0,
            link: true,
            ..Default::default()
        };
        assert_eq!(AlignSettings::from_floats(&s.to_floats()), s);
        let w = AlignSettings::from_floats(&[1.0, 2.0, 0.0, 99.0, 5000.0]);
        assert_eq!((w.mode, w.celsius, w.left_ms), (AlignMode::Distance, 50.0, 1000.0));
    }

    #[test]
    fn each_mode_delays_by_what_it_says() {
        assert_eq!(
            impulse_at(AlignSettings { left_ms: 10.0, right_ms: 1.0, ..Default::default() }),
            [480, 48]
        );
        let s = AlignSettings { mode: AlignMode::Samples, left_samples: 7.0, right_samples: 300.0, ..Default::default() };
        assert_eq!(impulse_at(s), [7, 300]);
        assert_eq!(impulse_at(AlignSettings { link: true, ..s }), [7, 7]);
        // 3.43 m at 20 °C is 10 ms.
        assert!((sound_speed(20.0) - 343.2).abs() < 0.2);
        let d = AlignSettings { mode: AlignMode::Distance, left_dist: 3.432, ..Default::default() };
        assert_eq!(impulse_at(d)[0], 480);
        // Colder air is slower: the same distance takes longer.
        assert!(metres_frames(10.0, -10.0) > metres_frames(10.0, 30.0));
    }
}
