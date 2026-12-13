//! Filter Delay: three delay lines, each behind a band-pass filter of its own. Line 1 hears the
//! left input, line 2 both (summed), line 3 the right; each has its own time (in sixteenths of
//! the song's tempo, or in ms), feedback (its repeats go back through its filter, so they grow
//! thinner), pan and volume, and can be switched off. The dry sound is mixed back in by its own
//! level.
//!
//! Sources (published; no code copied):
//! * the filters are Zavalishin's topology-preserving state-variable filter (V. Zavalishin,
//!   *The Art of VA Filter Design*, rev. 2.1.2, 2020, ch. 4), band-pass output, its Q from a
//!   bandwidth in octaves as in R. Bristow-Johnson's cookbook;
//! * the delay lines are read with linear interpolation, their time glided so a change sweeps
//!   instead of clicking (J. O. Smith, *Physical Audio Signal Processing*, "Delay lines");
//! * pan is the constant-power sine/cosine law.
//!
//! The lines' rings are made with the device (control side); nothing is allocated after.

use ripple_device_sdk::{Check, Field, Manifest, Saved, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx2::flush;
use crate::instrument::InstrumentInfo;
use crate::vocoder::band_q;

/// Its code: saved by the page in songs (`core/devices/filter-delay.js` has the same). Never
/// change it.
pub const CODE: u16 = 30;
pub const FLOATS: usize = FILTER_DELAY_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/filterDelay.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 30,
    key: "filterDelay",
    name: "Filter Delay",
    role: crate::chain::Role::Audio,
    about: "Three delays, each behind its own band-pass filter. Line 1 hears the left input, line 2 both, and line 3 the right. Each line has its own time (on the beat or in ms), feedback through its filter, pan and level; the dry sound has its own level too.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("dry", "Dry", 0.0, 1.0, 1.0, "%")
            .param("Filter Delay dry"),
        Field::flag("on1", "On 1", true).saved(Saved::Truthy),
        Field::flag("sync1", "Sync 1", true),
        Field::int("time1", "Time 1", 1.0, 16.0, 3.0),
        Field::linear("ms1", "Ms 1", 1.0, 3000.0, 250.0, ""),
        Field::linear("feedback1", "L feedback", 0.0, 0.95, 0.5, "")
            .param("Filter Delay L feedback"),
        Field::log("freq1", "L freq", 50.0, 18000.0, 800.0, "Hz")
            .param("Filter Delay L freq"),
        Field::linear("width1", "Width 1", 0.2, 6.0, 2.0, ""),
        Field::linear("pan1", "Pan 1", -1.0, 1.0, -1.0, ""),
        Field::linear("volume1", "L volume", 0.0, 1.0, 0.8, "%")
            .param("Filter Delay L volume"),
        Field::flag("on2", "On 2", false).saved(Saved::Truthy),
        Field::flag("sync2", "Sync 2", true),
        Field::int("time2", "Time 2", 1.0, 16.0, 4.0),
        Field::linear("ms2", "Ms 2", 1.0, 3000.0, 250.0, ""),
        Field::linear("feedback2", "L+R feedback", 0.0, 0.95, 0.5, "")
            .param("Filter Delay L+R feedback"),
        Field::log("freq2", "L+R freq", 50.0, 18000.0, 1500.0, "Hz")
            .param("Filter Delay L+R freq"),
        Field::linear("width2", "Width 2", 0.2, 6.0, 2.0, ""),
        Field::linear("pan2", "Pan 2", -1.0, 1.0, 0.0, ""),
        Field::linear("volume2", "L+R volume", 0.0, 1.0, 0.8, "%")
            .param("Filter Delay L+R volume"),
        Field::flag("on3", "On 3", true).saved(Saved::Truthy),
        Field::flag("sync3", "Sync 3", true),
        Field::int("time3", "Time 3", 1.0, 16.0, 5.0),
        Field::linear("ms3", "Ms 3", 1.0, 3000.0, 250.0, ""),
        Field::linear("feedback3", "R feedback", 0.0, 0.95, 0.5, "")
            .param("Filter Delay R feedback"),
        Field::log("freq3", "R freq", 50.0, 18000.0, 2500.0, "Hz")
            .param("Filter Delay R freq"),
        Field::linear("width3", "Width 3", 0.2, 6.0, 2.0, ""),
        Field::linear("pan3", "Pan 3", -1.0, 1.0, 1.0, ""),
        Field::linear("volume3", "R volume", 0.0, 1.0, 0.8, "%")
            .param("Filter Delay R volume"),
    ],
    param_order: &["dry", "freq1", "feedback1", "volume1", "freq2", "feedback2", "volume2", "freq3", "feedback3", "volume3"],
    presets: &[
        ("Ping Pong Bands", &[("time1", Value::Num(3.0)), ("time3", Value::Num(6.0)), ("feedback1", Value::Num(0.6)), ("feedback3", Value::Num(0.6))]),
        ("Telephone Echo", &[("on2", Value::Flag(true)), ("on1", Value::Flag(false)), ("on3", Value::Flag(false)), ("freq2", Value::Num(1500.0)), ("width2", Value::Num(1.0)), ("time2", Value::Num(4.0)), ("feedback2", Value::Num(0.55))]),
        ("Dub Spread", &[("on2", Value::Flag(true)), ("freq1", Value::Num(400.0)), ("freq2", Value::Num(1200.0)), ("freq3", Value::Num(3000.0)), ("time1", Value::Num(3.0)), ("time2", Value::Num(4.0)), ("time3", Value::Num(6.0)), ("feedback1", Value::Num(0.7)), ("feedback2", Value::Num(0.6)), ("feedback3", Value::Num(0.7)), ("dry", Value::Num(0.8))]),
        ("Slapback Lows", &[("sync1", Value::Flag(false)), ("ms1", Value::Num(90.0)), ("sync3", Value::Flag(false)), ("ms3", Value::Num(120.0)), ("freq1", Value::Num(300.0)), ("freq3", Value::Num(300.0)), ("feedback1", Value::Num(0.2)), ("feedback3", Value::Num(0.2))]),
        ("Shimmer Tails", &[("freq1", Value::Num(5000.0)), ("freq3", Value::Num(7000.0)), ("width1", Value::Num(1.0)), ("width3", Value::Num(1.0)), ("feedback1", Value::Num(0.8)), ("feedback3", Value::Num(0.8)), ("time1", Value::Num(6.0)), ("time3", Value::Num(8.0))]),
    ],
    check: Check {
        card: "filter-delay",
        heard: &[("dry", Value::Num(0.0)), ("on1", Value::Flag(false)), ("on3", Value::Flag(false))],
    },
    round_trip: Some(|v| FilterDelaySettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "filterDelay", FLOATS, Role::Audio, |m| {
    Box::new(FilterDelayUnit(FilterDelay::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Filter Delay (three lines, synced, feedback)", || {
    let mut s = FilterDelaySettings::default();
    for l in &mut s.lines {
        l.on = true;
        l.feedback = 0.6;
    }
    s.to_floats().to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub struct FilterDelayUnit(FilterDelay);

impl Unit for FilterDelayUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&FilterDelaySettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, ctx.clock.frames_per_beat);
    }
    fn tail(&self, frames_per_beat: f64) -> u64 {
        self.0.tail(frames_per_beat)
    }
}

// ---- Settings ----

pub const LINES: usize = 3;
/// Numbers per line.
pub const LINE_FLOATS: usize = 9;
pub const FILTER_DELAY_FLOATS: usize = 2 + LINES * LINE_FLOATS;
/// Each line's ring (a power of two: over 5 s).
const RING: usize = 1 << 18;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineSettings {
    pub on: bool,
    /// Time in sixteenths of the tempo (1..16) when synced, else in ms (1..3000).
    pub sync: bool,
    pub sixteenths: f32,
    pub ms: f32,
    /// 0..0.95.
    pub feedback: f32,
    /// The band pass's centre (50..18000 Hz) and width (0.2..6 octaves).
    pub freq: f32,
    pub width: f32,
    /// -1..1, and the line's level 0..1.
    pub pan: f32,
    pub volume: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilterDelaySettings {
    pub on: bool,
    /// The dry sound's level, 0..1.
    pub dry: f32,
    pub lines: [LineSettings; LINES],
}

impl Default for FilterDelaySettings {
    fn default() -> Self {
        let line = |on, sixteenths, freq, pan| LineSettings {
            on,
            sync: true,
            sixteenths,
            ms: 250.0,
            feedback: 0.5,
            freq,
            width: 2.0,
            pan,
            volume: 0.8,
        };
        Self {
            on: true,
            dry: 1.0,
            lines: [
                line(true, 3.0, 800.0, -1.0),
                line(false, 4.0, 1500.0, 0.0),
                line(true, 5.0, 2500.0, 1.0),
            ],
        }
    }
}

impl FilterDelaySettings {
    /// on, dry, then per line: on, sync, sixteenths, ms, feedback, freq, width, pan, volume.
    pub fn to_floats(&self) -> [f32; FILTER_DELAY_FLOATS] {
        let b = |x: bool| x as u32 as f32;
        let mut v = [0.0; FILTER_DELAY_FLOATS];
        v[0] = b(self.on);
        v[1] = self.dry;
        for (k, l) in self.lines.iter().enumerate() {
            v[2 + k * LINE_FLOATS..2 + (k + 1) * LINE_FLOATS].copy_from_slice(&[
                b(l.on),
                b(l.sync),
                l.sixteenths,
                l.ms,
                l.feedback,
                l.freq,
                l.width,
                l.pan,
                l.volume,
            ]);
        }
        v
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let line = |k: usize| {
            let o = 2 + k * LINE_FLOATS;
            LineSettings {
                on: at(o) >= 0.5,
                sync: at(o + 1) >= 0.5,
                sixteenths: at(o + 2).round().clamp(1.0, 16.0),
                ms: at(o + 3).clamp(1.0, 3000.0),
                feedback: at(o + 4).clamp(0.0, 0.95),
                freq: at(o + 5).clamp(50.0, 18_000.0),
                width: at(o + 6).clamp(0.2, 6.0),
                pan: at(o + 7).clamp(-1.0, 1.0),
                volume: at(o + 8).clamp(0.0, 1.0),
            }
        };
        Self {
            on: at(0) >= 0.5,
            dry: at(1).clamp(0.0, 1.0),
            lines: [line(0), line(1), line(2)],
        }
    }
}

// ---- Pure arithmetic ----

/// A line's delay in frames at a tempo of `frames_per_beat`, held inside its ring.
pub fn delay_frames(l: &LineSettings, frames_per_beat: f64, fs: f32, ring: usize) -> f32 {
    let f = if l.sync {
        l.sixteenths as f64 * frames_per_beat / 4.0
    } else {
        l.ms as f64 * 0.001 * fs as f64
    };
    (f as f32).clamp(1.0, (ring - 4) as f32)
}

/// Constant-power gains (left, right) for a pan of -1..1.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (a.cos(), a.sin())
}

/// The state-variable filter's coefficients (g, k) for a centre and a width in octaves.
pub fn svf_coefs(freq: f32, octaves: f32, fs: f32) -> (f32, f32) {
    let g = (std::f32::consts::PI * freq.clamp(20.0, 0.45 * fs) / fs).tan();
    (g, 1.0 / band_q(octaves))
}

// ---- The DSP ----

#[derive(Debug, Clone, Copy, Default)]
struct Svf {
    s1: f32,
    s2: f32,
}

impl Svf {
    /// One frame of the band pass (unity gain at the centre: k·bp).
    #[inline]
    fn band(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let v1 = a1 * (self.s1 + g * (x - self.s2));
        let v2 = self.s2 + g * v1;
        self.s1 = 2.0 * v1 - self.s1;
        self.s2 = 2.0 * v2 - self.s2;
        k * v1
    }
}

struct Line {
    ring: Vec<f32>,
    filter: Svf,
    /// The delay read now (glides to its target), frames.
    delay: f32,
    /// The line's level now, for a glide when it is switched.
    level: f32,
}

pub struct FilterDelay {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: FilterDelaySettings,
    lines: [Line; LINES],
    write: usize,
    dry: f32,
}

impl Default for FilterDelay {
    fn default() -> Self {
        Self::new()
    }
}

impl FilterDelay {
    /// Makes its rings at the standard rate (allocates: control side).
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// Makes its rings for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let ring = ripple_dsp::interp::ring_for(RING, fs);
        let line = || Line {
            ring: vec![0.0; ring],
            filter: Svf::default(),
            delay: 0.0,
            level: 0.0,
        };
        let s = FilterDelaySettings::default();
        Self {
            fs,
            s,
            lines: [line(), line(), line()],
            write: 0,
            dry: s.dry,
        }
    }

    pub fn set(&mut self, s: &FilterDelaySettings) {
        self.s = *s;
    }

    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        if !self.s.on {
            return 0;
        }
        self.s
            .lines
            .iter()
            .filter(|l| l.on)
            .map(|l| {
                let d = delay_frames(l, frames_per_beat, self.fs, self.lines[0].ring.len()) as f64;
                // Repeats until they fall 60 dB (each pass through the filter loses more).
                let repeats = if l.feedback > 0.01 {
                    (-3.0 / (l.feedback as f64).log10()).min(200.0)
                } else {
                    1.0
                };
                (d * (repeats + 1.0)) as u64
            })
            .max()
            .unwrap_or(0)
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], frames_per_beat: f64) {
        if !self.s.on {
            return;
        }
        let n = left.len().min(right.len());
        let s = self.s;
        let (fs, ring) = (self.fs, self.lines[0].ring.len());
        let mask = ring - 1;
        let glide = 1.0 - (-1.0 / (0.05 * fs)).exp(); // 50 ms
        let (dry0, dry1) = (self.dry, s.dry);
        let mut out_l = [0.0f32; 64];
        let mut out_r = [0.0f32; 64];
        let mut done = 0;
        while done < n {
            let m = (n - done).min(64);
            out_l[..m].fill(0.0);
            out_r[..m].fill(0.0);
            for (k, (line, ls)) in self.lines.iter_mut().zip(s.lines.iter()).enumerate() {
                let target_level = if ls.on { ls.volume } else { 0.0 };
                if target_level == 0.0 && line.level == 0.0 && !ls.on {
                    // Switched off: its ring keeps time but says nothing.
                    for i in 0..m {
                        line.ring[(self.write + i) & mask] = 0.0;
                    }
                    continue;
                }
                let want = delay_frames(ls, frames_per_beat, fs, ring);
                if line.delay == 0.0 {
                    line.delay = want;
                }
                let (g, kq) = svf_coefs(ls.freq, ls.width, fs);
                let (pl, pr) = pan_gains(ls.pan);
                let fb = ls.feedback;
                let level0 = line.level;
                for i in 0..m {
                    let x = match k {
                        0 => left[done + i],
                        1 => 0.5 * (left[done + i] + right[done + i]),
                        _ => right[done + i],
                    };
                    line.delay += glide * (want - line.delay);
                    let w = self.write + i;
                    let d = line.delay;
                    let whole = d as usize;
                    let f = d - whole as f32;
                    let a = line.ring[w.wrapping_sub(whole) & mask];
                    let b = line.ring[w.wrapping_sub(whole + 1) & mask];
                    let echo = a + (b - a) * f;
                    let into = line.filter.band(x + fb * echo, g, kq);
                    line.ring[w & mask] = if into.abs() < 1e-20 { 0.0 } else { into };
                    let lv = level0 + (target_level - level0) * (i + 1) as f32 / m as f32;
                    out_l[i] += echo * lv * pl;
                    out_r[i] += echo * lv * pr;
                }
                line.level = target_level;
                flush(&mut line.filter.s1);
                flush(&mut line.filter.s2);
            }
            for i in 0..m {
                let t = (done + i + 1) as f32 / n as f32;
                let dry = dry0 + (dry1 - dry0) * t;
                left[done + i] = left[done + i] * dry + out_l[i];
                right[done + i] = right[done + i] * dry + out_r[i];
            }
            self.write = (self.write + m) & mask;
            done += m;
        }
        self.dry = dry1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_response(s: FilterDelaySettings, n: usize, fpb: f64) -> (Vec<f32>, Vec<f32>) {
        let mut d = FilterDelay::new();
        d.set(&s);
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0;
        r[0] = 1.0;
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            d.process(a, b, fpb);
        }
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        (l, r)
    }

    fn loudest(x: &[f32], from: usize) -> usize {
        let mut best = (0.0f32, from);
        for (i, v) in x.iter().enumerate().skip(from) {
            if v.abs() > best.0 {
                best = (v.abs(), i);
            }
        }
        best.1
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = FilterDelaySettings::default();
        assert_eq!(FilterDelaySettings::from_floats(&s.to_floats()), s);
        let mut v = s.to_floats();
        v[2 + 2] = 99.0;
        v[2 + 4] = 3.0;
        v[2 + 5] = f32::NAN;
        let w = FilterDelaySettings::from_floats(&v);
        assert_eq!(w.lines[0].sixteenths, 16.0);
        assert_eq!(w.lines[0].feedback, 0.95);
        assert_eq!(w.lines[0].freq, 50.0);
        let (l, r) = pan_gains(0.0);
        assert!((l * l + r * r - 1.0).abs() < 1e-6);
        assert!(pan_gains(-1.0).1.abs() < 1e-6);
    }

    #[test]
    fn each_line_echoes_on_time_on_its_side() {
        // 120 bpm: a sixteenth is 6000 frames. Line 1 (left in, panned left) at 3/16, line 3
        // (right in, panned right) at 5/16; dry off.
        let mut s = FilterDelaySettings {
            dry: 0.0,
            ..Default::default()
        };
        for l in &mut s.lines {
            l.feedback = 0.0;
            l.width = 6.0;
        }
        let (l, r) = impulse_response(s, 48_000, 24_000.0);
        let at_l = loudest(&l, 1);
        let at_r = loudest(&r, 1);
        assert!((at_l as i64 - 18_000).abs() < 40, "{at_l}");
        assert!((at_r as i64 - 30_000).abs() < 40, "{at_r}");
        // Hard-panned: the left line says nothing on the right.
        assert!(r[17_900..18_200].iter().all(|v| v.abs() < 1e-4));
        // In ms.
        s.lines[0].sync = false;
        s.lines[0].ms = 100.0;
        let (l, _) = impulse_response(s, 9600, 24_000.0);
        assert!((loudest(&l, 1) as i64 - 4800).abs() < 40);
    }

    #[test]
    fn feedback_repeats_and_the_filter_thins_them() {
        let mut s = FilterDelaySettings {
            dry: 0.0,
            ..Default::default()
        };
        s.lines[0].feedback = 0.7;
        s.lines[2].on = false;
        let (l, _) = impulse_response(s, 48_000, 24_000.0);
        let e = |a: usize| l[a - 200..a + 2000].iter().map(|v| v * v).sum::<f32>();
        let (first, second) = (e(18_000), e(36_000));
        assert!(second > 0.0 && second < first, "{first} {second}");
        // Off: nothing at all, dry kept.
        let off = FilterDelaySettings {
            on: false,
            ..Default::default()
        };
        let (l, _) = impulse_response(off, 4800, 24_000.0);
        assert_eq!(l[0], 1.0);
        assert!(l[1..].iter().all(|v| *v == 0.0));
        assert!(FilterDelay::new().tail(24_000.0) > 18_000);
    }
}
