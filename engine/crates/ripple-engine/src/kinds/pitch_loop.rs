//! PitchLoop89: two pitch-shifting delays, one a channel, after the late-1980s digital delays
//! that could transpose what they held and loop it. Each voice has its own delay (ms or a note
//! value), pitch (±24 semitones) and feedback; Cross sends each voice's echoes into the other;
//! Window is the shifter's splice length (short: grainy and quick; long: smooth); Flutter
//! moves the splice at random; Lo-Fi takes the echoes down to a lower rate and fewer bits in the
//! loop, as the old converters did; Freeze stops taking in sound and loops what is held. Each
//! pass through the loop is transposed again, so a fifth with feedback climbs in fifths.
//!
//! The shifter is the classic delay-line pitch shifter: two taps sweep through a window of the
//! delay at the speed the transposition needs, half a window apart, crossfaded with triangles
//! that always sum to one (e.g. J. Dattorro, "Effect design, part 2: delay-line modulation and
//! chorus", JAES 45(10), 1997, sec. 4; Zölzer (ed.), *DAFX*, 2nd ed., ch. 6 "pitch shifting").
//! Sources for the device (published; no code copied): Ableton's public Live 12 manual
//! ("PitchLoop89") for which controls it has.
//!
//! Its rings are made with the device; nothing is allocated after.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx2::{flush, read_ring, Noise};
use ripple_dsp::smooth::one_pole_at;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/pitch-loop.js` has the same). Never
/// change it.
pub const CODE: u16 = 76;
pub const FLOATS: usize = PITCH_LOOP_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/pitchLoop89.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 76,
    key: "pitchLoop89",
    name: "PitchLoop89",
    role: crate::chain::Role::Audio,
    about: "Two pitch-shifting delays, one left and one right, after the early digital delays that could transpose their loop. Each voice has its own time, pitch and feedback. Cross feeds each into the other, Flutter wobbles the time, Lo-Fi darkens and crushes, and Freeze holds the loop.",
    fields: &[
        Field::flag("on", "On", true),
        Field::flag("sync", "Sync", true),
        Field::linear("beatsL", "Beats L", 0.03125, 4.0, 0.5, ""),
        Field::linear("beatsR", "Beats R", 0.03125, 4.0, 0.75, ""),
        Field::linear("msL", "Ms L", 5.0, 2000.0, 250.0, ""),
        Field::linear("msR", "Ms R", 5.0, 2000.0, 375.0, ""),
        Field::linear("pitchL", "Left pitch", -24.0, 24.0, 12.0, "st")
            .param("PitchLoop89 left pitch"),
        Field::linear("pitchR", "Right pitch", -24.0, 24.0, 7.0, "st")
            .param("PitchLoop89 right pitch"),
        Field::linear("feedbackL", "Left feedback", 0.0, 0.98, 0.4, "")
            .param("PitchLoop89 left feedback"),
        Field::linear("feedbackR", "Right feedback", 0.0, 0.98, 0.4, "")
            .param("PitchLoop89 right feedback"),
        Field::linear("cross", "Cross", 0.0, 0.9, 0.0, "")
            .param("PitchLoop89 cross"),
        Field::linear("flutter", "Flutter", 0.0, 1.0, 0.1, "%")
            .param("PitchLoop89 flutter"),
        Field::linear("lofi", "Lo-fi", 0.0, 1.0, 0.0, "%")
            .param("PitchLoop89 lo-fi"),
        Field::flag("freeze", "Freeze", false),
        Field::linear("window", "Window", 20.0, 200.0, 60.0, ""),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 0.4, "%")
            .param("PitchLoop89 dry/wet"),
    ],
    presets: &[
        ("Octave Cascade", &[("pitchL", Value::Num(12.0)), ("pitchR", Value::Num(12.0)), ("feedbackL", Value::Num(0.6)), ("feedbackR", Value::Num(0.6))]),
        ("Falling Fifths", &[("pitchL", Value::Num(-7.0)), ("pitchR", Value::Num(-5.0)), ("feedbackL", Value::Num(0.55)), ("feedbackR", Value::Num(0.5)), ("cross", Value::Num(0.3))]),
        ("Warped Tape", &[("pitchL", Value::Num(0.3)), ("pitchR", Value::Num(-0.3)), ("flutter", Value::Num(0.6)), ("lofi", Value::Num(0.5))]),
        ("Shimmer Loop", &[("pitchL", Value::Num(12.0)), ("pitchR", Value::Num(19.0)), ("feedbackL", Value::Num(0.7)), ("feedbackR", Value::Num(0.7)), ("mix", Value::Num(0.3))]),
    ],
    check: Check {
        card: "pitch-loop",
        heard: &[("mix", Value::Num(1.0)), ("msL", Value::Num(2000.0)), ("msR", Value::Num(2000.0)), ("sync", Value::Flag(false))],
    },
    round_trip: Some(|v| PitchLoopSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "pitchLoop89", FLOATS, Role::Audio, |m| {
    Box::new(PitchLoopUnit(PitchLoop::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("PitchLoop89 (+7 / -5, feedback, lo-fi)", || {
    PitchLoopSettings {
        pitch: [7.0, -5.0],
        feedback: [0.6, 0.6],
        lofi: 0.5,
        flutter: 0.3,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub struct PitchLoopUnit(PitchLoop);

impl Unit for PitchLoopUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&PitchLoopSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, ctx.clock.frames_per_beat);
    }
    fn tail(&self, frames_per_beat: f64) -> u64 {
        let s = &self.0.s;
        if !s.on {
            return 0;
        }
        let fs = self.0.fs;
        if s.freeze {
            // Loops for as long as it is frozen.
            return fs as u64 * 60;
        }
        let d = s
            .delay_frames(0, frames_per_beat, fs)
            .max(s.delay_frames(1, frames_per_beat, fs)) as f64;
        let fb = (s.feedback[0].max(s.feedback[1]) + s.cross).min(0.98) as f64;
        let repeats = if fb > 0.001 { (-3.0 / fb.log10()).ceil() } else { 1.0 };
        (d * (repeats + 1.0)).min(fs as f64 * 60.0) as u64
    }
}

// ---- Settings ----

pub const PITCH_LOOP_FLOATS: usize = 16;
const RING: usize = 131_072;
/// The longest delay, frames at the standard rate (2 s).
const MOST: f32 = 96_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitchLoopSettings {
    pub on: bool,
    pub sync: bool,
    /// Per voice (left, right): delay in quarter notes (synced) or ms, pitch (semitones),
    /// feedback.
    pub beats: [f32; 2],
    pub ms: [f32; 2],
    pub pitch: [f32; 2],
    pub feedback: [f32; 2],
    /// Each voice's echoes into the other, 0..0.9.
    pub cross: f32,
    /// 0..1.
    pub flutter: f32,
    pub lofi: f32,
    pub freeze: bool,
    /// The splice window, ms (20..200).
    pub window_ms: f32,
    pub mix: f32,
}

impl Default for PitchLoopSettings {
    fn default() -> Self {
        Self {
            on: true,
            sync: false,
            beats: [0.75, 0.5],
            ms: [380.0, 260.0],
            pitch: [12.0, -12.0],
            feedback: [0.35, 0.35],
            cross: 0.0,
            flutter: 0.0,
            lofi: 0.0,
            freeze: false,
            window_ms: 80.0,
            mix: 0.4,
        }
    }
}

impl PitchLoopSettings {
    /// on, sync, beats L, beats R, ms L, ms R, pitch L, pitch R, feedback L, feedback R, cross,
    /// flutter, lo-fi, freeze, window (ms), mix.
    pub fn to_floats(&self) -> [f32; PITCH_LOOP_FLOATS] {
        [
            self.on as u32 as f32,
            self.sync as u32 as f32,
            self.beats[0],
            self.beats[1],
            self.ms[0],
            self.ms[1],
            self.pitch[0],
            self.pitch[1],
            self.feedback[0],
            self.feedback[1],
            self.cross,
            self.flutter,
            self.lofi,
            self.freeze as u32 as f32,
            self.window_ms,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let beats = |i| at(i).clamp(1.0 / 32.0, 4.0);
        let ms = |i| at(i).clamp(5.0, 2000.0);
        let pitch = |i| at(i).clamp(-24.0, 24.0);
        let fb = |i| at(i).clamp(0.0, 0.98);
        Self {
            on: at(0) >= 0.5,
            sync: at(1) >= 0.5,
            beats: [beats(2), beats(3)],
            ms: [ms(4), ms(5)],
            pitch: [pitch(6), pitch(7)],
            feedback: [fb(8), fb(9)],
            cross: at(10).clamp(0.0, 0.9),
            flutter: at(11).clamp(0.0, 1.0),
            lofi: at(12).clamp(0.0, 1.0),
            freeze: at(13) >= 0.5,
            window_ms: at(14).clamp(20.0, 200.0),
            mix: at(15).clamp(0.0, 1.0),
        }
    }

    /// Voice `v`'s delay, frames at sample rate `fs`.
    pub fn delay_frames(&self, v: usize, frames_per_beat: f64, fs: f32) -> f32 {
        let d = if self.sync {
            self.beats[v] * frames_per_beat as f32
        } else {
            self.ms[v] * 0.001 * fs
        };
        let scale = fs / crate::SAMPLE_RATE as f32;
        d.clamp(48.0 * scale, MOST * scale)
    }
}

// ---- Pure arithmetic ----

/// The ratio a transposition of `semis` plays at.
#[inline]
pub fn ratio(semis: f32) -> f32 {
    (semis / 12.0).exp2()
}

/// How far the shifter's phase moves per frame, for a ratio and a window of `w` frames: the
/// taps fall behind (ratio below 1) or catch up (above) by `1 - ratio` frames a frame.
#[inline]
pub fn sweep_step(ratio: f32, w: f32) -> f32 {
    (1.0 - ratio) / w.max(1.0)
}

/// The two taps' delays beyond the base delay (frames) and their gains (triangles summing to
/// one) at phase `p` (0..1) of a window of `w` frames.
#[inline]
pub fn taps(p: f32, w: f32) -> [(f32, f32); 2] {
    let q = (p + 0.5).fract();
    let tri = |x: f32| 1.0 - (2.0 * x - 1.0).abs();
    [(p * w, tri(p)), (q * w, tri(q))]
}

// ---- The shifter, shared with Pitch Hack ----

/// One channel of the delay-line pitch shifter: its phase, read from a ring the caller writes.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sweep {
    pub phase: f32,
}

impl Sweep {
    /// Reads `ring` (written up to `write`) `base` frames back, shifted by `ratio`, with a window
    /// of `w` frames; then moves on a frame (by `speed` times the usual step).
    #[inline]
    pub fn tick(&mut self, ring: &[f32], write: usize, base: f32, ratio: f32, w: f32, speed: f32) -> f32 {
        let [(d0, g0), (d1, g1)] = taps(self.phase, w);
        let y = g0 * read_ring(ring, write, base + d0) + g1 * read_ring(ring, write, base + d1);
        self.phase = (self.phase + speed * sweep_step(ratio, w)).rem_euclid(1.0);
        y
    }
}

// ---- The DSP ----

pub struct PitchLoop {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: PitchLoopSettings,
    ring: [Box<[f32]>; 2],
    write: usize,
    sweep: [Sweep; 2],
    /// The delays now (glided), frames.
    delay: [f32; 2],
    /// The last echoes (for feedback and cross), held samples and the lo-fi counter.
    last: [f32; 2],
    held: [f32; 2],
    count: f32,
    lp: [f32; 2],
    noise: Noise,
    wobble: f32,
}

impl PitchLoop {
    /// Makes its rings at the standard rate (allocates: control side).
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// Makes its rings for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let ring = ripple_dsp::interp::ring_for(RING, fs);
        Self {
            fs,
            s: PitchLoopSettings::default(),
            ring: [vec![0.0; ring].into_boxed_slice(), vec![0.0; ring].into_boxed_slice()],
            write: 0,
            sweep: [Sweep::default(), Sweep { phase: 0.25 }],
            delay: [0.0; 2],
            last: [0.0; 2],
            held: [0.0; 2],
            count: 0.0,
            lp: [0.0; 2],
            noise: Noise(0x005e_ed89),
            wobble: 0.0,
        }
    }

    pub fn set(&mut self, s: &PitchLoopSettings) {
        if s.on && !self.s.on {
            for r in &mut self.ring {
                r.fill(0.0);
            }
            self.last = [0.0; 2];
            self.delay = [0.0; 2];
        }
        self.s = *s;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], frames_per_beat: f64) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len().min(right.len());
        let fs = self.fs;
        let w = s.window_ms * 0.001 * fs;
        let r = [ratio(s.pitch[0]), ratio(s.pitch[1])];
        let to = [
            s.delay_frames(0, frames_per_beat, fs),
            s.delay_frames(1, frames_per_beat, fs),
        ];
        let from: [f32; 2] = std::array::from_fn(|v| if self.delay[v] > 0.0 { self.delay[v] } else { to[v] });
        // Lo-fi: the loop's rate (48 kHz down to 6 kHz), bits (24 down to 6) and a low pass.
        let hold = (1.0 + 7.0 * s.lofi) * (fs / crate::SAMPLE_RATE as f32);
        let bits = (2.0f32).powf(24.0 - 18.0 * s.lofi);
        let tone = one_pole_at(18_000.0 * (1.0 - 0.8 * s.lofi), fs);
        let smooth = one_pole_at(4.0, fs);
        let fb = if s.freeze { [1.0, 1.0] } else { s.feedback };
        let cross = if s.freeze { 0.0 } else { s.cross };
        let mask = self.ring[0].len() - 1;
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            self.wobble += smooth * (self.noise.sample() - self.wobble);
            let speed = 1.0 + 3.0 * s.flutter * self.wobble;
            let mut out = [0.0f32; 2];
            for v in 0..2 {
                let d = from[v] + (to[v] - from[v]) * t;
                out[v] = self.sweep[v].tick(&self.ring[v], self.write, d, r[v], w, speed);
            }
            // Through the old converters.
            self.count += 1.0;
            if self.count >= hold {
                self.count -= hold;
                self.held = if s.lofi > 0.0 { out.map(|x| (x * bits).round() / bits) } else { out };
            }
            for v in 0..2 {
                let y = if s.lofi > 0.0 { self.held[v] } else { out[v] };
                self.lp[v] += tone * (y - self.lp[v]);
                self.last[v] = if s.lofi > 0.0 { self.lp[v] } else { y };
            }
            let ins = [left[i], right[i]];
            for v in 0..2 {
                let take = if s.freeze { 0.0 } else { ins[v] };
                let x = take + fb[v] * self.last[v] + cross * self.last[1 - v];
                // Held under full scale, so a frozen loop can't build up.
                self.ring[v][self.write] = if x.abs() < 1e-20 { 0.0 } else { x.clamp(-4.0, 4.0) };
            }
            self.write = (self.write + 1) & mask;
            left[i] += s.mix * (self.last[0] - left[i]);
            right[i] += s.mix * (self.last[1] - right[i]);
        }
        self.delay = to;
        for v in self.last.iter_mut().chain(self.lp.iter_mut()) {
            flush(v);
        }
    }
}

impl Default for PitchLoop {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
const FS: f32 = crate::SAMPLE_RATE as f32;

#[cfg(test)]
mod tests {
    use super::*;

    /// The power-weighted mean frequency of `x` between `lo` and `hi` Hz (0.5 Hz steps): where
    /// a shifted tone's splice sidebands centre.
    pub fn peak_hz(x: &[f32], lo: f32, hi: f32) -> f32 {
        let level = |f: f32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &v) in x.iter().enumerate() {
                let p = std::f64::consts::TAU * f as f64 * i as f64 / FS as f64;
                re += v as f64 * p.cos();
                im += v as f64 * p.sin();
            }
            re * re + im * im
        };
        let (mut sum, mut weight) = (0.0f64, 0.0f64);
        let mut f = lo;
        while f <= hi {
            let l = level(f);
            sum += l * f as f64;
            weight += l;
            f += 0.5;
        }
        (sum / weight.max(1e-30)) as f32
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = PitchLoopSettings { pitch: [7.0, -3.0], freeze: true, sync: true, ..Default::default() };
        assert_eq!(PitchLoopSettings::from_floats(&s.to_floats()), s);
        let w = PitchLoopSettings::from_floats(&[1.0, 0.0, 0.0, 0.0, 0.0, 1e5, 99.0]);
        assert_eq!((w.ms, w.pitch[0], w.window_ms), ([5.0, 2000.0], 24.0, 20.0));
        let t = taps(0.3, 100.0);
        assert!((t[0].1 + t[1].1 - 1.0).abs() < 1e-6);
        assert!((ratio(12.0) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn the_echo_is_transposed() {
        let mut p = PitchLoop::new();
        p.set(&PitchLoopSettings {
            pitch: [7.0, 12.0],
            feedback: [0.0, 0.0],
            mix: 1.0,
            ms: [50.0, 50.0],
            window_ms: 60.0,
            ..Default::default()
        });
        let x: Vec<f32> = (0..48_000).map(|i| 0.5 * (std::f32::consts::TAU * 220.0 * i as f32 / FS).sin()).collect();
        let (mut l, mut r) = (x.clone(), x);
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            p.process(a, b, 24_000.0);
        }
        assert!(l.iter().all(|v| v.is_finite()));
        let fifth = peak_hz(&l[24_000..], 280.0, 380.0);
        let octave = peak_hz(&r[24_000..], 380.0, 500.0);
        let semis = |hz: f32, of: f32| (12.0 * (hz / of).log2()).abs();
        assert!(semis(fifth, 220.0 * ratio(7.0)) < 0.4, "{fifth}");
        assert!(semis(octave, 440.0) < 0.4, "{octave}");
    }

    #[test]
    fn freeze_keeps_the_loop_after_the_input_stops() {
        let mut p = PitchLoop::new();
        let s = PitchLoopSettings { pitch: [0.0, 0.0], mix: 1.0, ms: [100.0, 100.0], ..Default::default() };
        p.set(&s);
        let mut l: Vec<f32> = (0..9600).map(|i| 0.4 * (i as f32 * 0.05).sin()).collect();
        let mut r = l.clone();
        p.process(&mut l, &mut r, 24_000.0);
        p.set(&PitchLoopSettings { freeze: true, ..s });
        let mut l = vec![0.0f32; 48_000];
        let mut r = l.clone();
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            p.process(a, b, 24_000.0);
        }
        let top = l[40_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(top > 0.1 && top <= 4.0, "{top}");
    }
}
