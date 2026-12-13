//! Looper: records what passes through it into a loop and plays it back, overdubbing more on
//! top, as a looper pedal does. Its state is one of Stop, Record, Play and Overdub; a change
//! waits for the next beat or bar while the song plays (Quantize), or happens at once. Record
//! runs free (the loop is as long as you hold it) or for a set number of bars, then plays.
//! Overdub keeps `feedback` of what was there under each new pass. Speed plays the loop faster
//! or slower (its pitch follows, as a tape's), Reverse backwards; Double copies the loop after
//! itself, Half keeps its first half, Clear empties it (each a counter the page steps). The
//! input is heard always, never, or only while recording or overdubbing.
//!
//! Sources: the behaviour follows the looper pedal and the Looper chapter of Ableton's public
//! Live manual (no code); the arithmetic is a ring with linear interpolation (J. O. Smith,
//! *Physical Audio Signal Processing*, "Delay lines").
//!
//! Its buffer (a little over 21 s of stereo) is made with the device, on the control side;
//! nothing is allocated after.

use ripple_device_sdk::{Check, Field, Manifest, Saved, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::effects::Clock;
use crate::fx::db_to_gain;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/looper.js` has the same). Never change
/// it.
pub const CODE: u16 = 31;
pub const FLOATS: usize = LOOPER_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/looper.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 31,
    key: "looper",
    name: "Looper",
    role: crate::chain::Role::Audio,
    about: "Records what passes through it into a loop and plays it back, adding layers on top, like a looper pedal. While the song plays, Record, Overdub, Play and Stop wait for the next beat or bar. Speed, Reverse, Double, Half and Clear change the loop. The loop is not saved with the song.",
    fields: &[
        Field::flag("on", "On", true),
        Field::choice("state", "State", &["stop", "record", "play", "overdub"], 0),
        Field::int("bars", "Bars", 0.0, 16.0, 0.0).saved(Saved::OneOf(&[0.0, 1.0, 2.0, 4.0, 8.0, 16.0])),
        Field::choice("quantize", "Quantize", &["none", "beat", "bar"], 2),
        Field::linear("feedback", "Feedback", 0.0, 1.0, 1.0, "%")
            .param("Looper feedback"),
        Field::linear("speed", "Speed", -12.0, 12.0, 0.0, "st")
            .param("Looper speed"),
        Field::flag("reverse", "Reverse", false),
        Field::choice("monitor", "Monitor", &["always", "never", "recording"], 0),
        Field::int("clear", "Clear", 0.0, 16777216.0, 0.0).saved(Saved::Counter),
        Field::int("double", "Double", 0.0, 16777216.0, 0.0).saved(Saved::Counter),
        Field::int("half", "Half", 0.0, 16777216.0, 0.0).saved(Saved::Counter),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, "dB")
            .param("Looper output"),
    ],
    presets: &[
        ("Free Looper", &[("bars", Value::Num(0.0)), ("quantize", Value::Name("bar"))]),
        ("Four Bar Phrase", &[("bars", Value::Num(4.0)), ("quantize", Value::Name("bar"))]),
        ("One Bar Overdub", &[("bars", Value::Num(1.0)), ("quantize", Value::Name("bar")), ("feedback", Value::Num(0.9))]),
        ("Loop Only", &[("monitor", Value::Name("never"))]),
        ("Half Speed Reverse", &[("speed", Value::Num(-12.0)), ("reverse", Value::Flag(true))]),
    ],
    check: Check {
        card: "looper",
        heard: &[("monitor", Value::Name("never"))],
    },
    round_trip: Some(|v| LooperSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "looper", FLOATS, Role::Audio, |_| {
    Box::new(LooperUnit(Looper::new()))
})
.manifest(&MANIFEST)
.bench("Looper (overdubbing a 1-bar loop at 1.5x)", || {
    LooperSettings {
        state: State::Overdub,
        bars: 1,
        speed: 7.0,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub struct LooperUnit(pub Looper);

impl Unit for LooperUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&LooperSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.sounding() {
            u64::MAX / 4
        } else {
            0
        }
    }
}

// ---- Settings ----

pub const LOOPER_FLOATS: usize = 12;
/// The loop's most frames (a power of two: about 21.8 s).
pub const CAPACITY: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Stop,
    Record,
    Play,
    Overdub,
}

impl State {
    pub fn from_index(i: u32) -> Self {
        match i {
            1 => State::Record,
            2 => State::Play,
            3 => State::Overdub,
            _ => State::Stop,
        }
    }
    pub fn index(self) -> u32 {
        self as u32
    }
}

/// When the input is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Monitor {
    #[default]
    Always,
    Never,
    /// Only while recording or overdubbing.
    Recording,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LooperSettings {
    pub on: bool,
    pub state: State,
    /// Record this many bars (of four beats) then play; 0 runs free.
    pub bars: u32,
    /// Changes wait for: 0 nothing, 1 the next beat, 2 the next bar (while the song plays).
    pub quantize: u32,
    /// How much of the loop each overdub pass keeps, 0..1.
    pub feedback: f32,
    /// Semitones, -12..12 (speed 0.5x .. 2x).
    pub speed: f32,
    pub reverse: bool,
    pub monitor: Monitor,
    /// Counters: a step clears, doubles or halves the loop.
    pub clear: f32,
    pub double: f32,
    pub half: f32,
    pub output_db: f32,
}

impl Default for LooperSettings {
    fn default() -> Self {
        Self {
            on: true,
            state: State::Stop,
            bars: 0,
            quantize: 2,
            feedback: 1.0,
            speed: 0.0,
            reverse: false,
            monitor: Monitor::Always,
            clear: 0.0,
            double: 0.0,
            half: 0.0,
            output_db: 0.0,
        }
    }
}

impl LooperSettings {
    /// on, state, bars, quantize, feedback, speed, reverse, monitor, clear, double, half,
    /// output (dB).
    pub fn to_floats(&self) -> [f32; LOOPER_FLOATS] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            self.state.index() as f32,
            self.bars as f32,
            self.quantize as f32,
            self.feedback,
            self.speed,
            b(self.reverse),
            self.monitor as u32 as f32,
            self.clear,
            self.double,
            self.half,
            self.output_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            state: State::from_index(at(1).round().clamp(0.0, 3.0) as u32),
            bars: at(2).round().clamp(0.0, 16.0) as u32,
            quantize: at(3).round().clamp(0.0, 2.0) as u32,
            feedback: at(4).clamp(0.0, 1.0),
            speed: at(5).clamp(-12.0, 12.0),
            reverse: at(6) >= 0.5,
            monitor: match at(7).round() as i32 {
                1 => Monitor::Never,
                2 => Monitor::Recording,
                _ => Monitor::Always,
            },
            clear: at(8).round(),
            double: at(9).round(),
            half: at(10).round(),
            output_db: at(11).clamp(-36.0, 12.0),
        }
    }
}

// ---- Pure arithmetic ----

/// Frames from the block's start (at `quarters`, `frames_per_beat` a beat) to the next
/// multiple of `every` quarters: 0 when the block starts on one.
pub fn frames_to_boundary(quarters: f64, every: f64, frames_per_beat: f64) -> f64 {
    let k = (quarters / every).ceil() * every;
    let d = (k - quarters) * frames_per_beat;
    if d < 1e-6 {
        0.0
    } else {
        d
    }
}

/// A fixed-length recording's frames: `bars` of four beats.
pub fn fixed_length(bars: u32, frames_per_beat: f64) -> usize {
    ((bars as f64 * 4.0 * frames_per_beat).round() as usize).min(CAPACITY)
}

// ---- The DSP ----

pub struct Looper {
    s: LooperSettings,
    left: Vec<f32>,
    right: Vec<f32>,
    /// What it is doing now (the settings' state may still be waiting for its boundary).
    mode: State,
    /// A state change waiting for its boundary.
    pending: Option<State>,
    /// The loop's length in frames (0: empty), and how much of a recording is in.
    len: usize,
    recorded: usize,
    /// A fixed-length recording's length (0: free).
    fixed: usize,
    /// Where it reads, frames into the loop.
    pos: f64,
    /// The counters as last seen (NaN: not yet).
    seen: [f32; 3],
    monitor: f32,
    out: f32,
}

impl Default for Looper {
    fn default() -> Self {
        Self::new()
    }
}

impl Looper {
    /// Makes its buffer (allocates: control side).
    pub fn new() -> Self {
        Self {
            s: LooperSettings::default(),
            left: vec![0.0; CAPACITY],
            right: vec![0.0; CAPACITY],
            mode: State::Stop,
            pending: None,
            len: 0,
            recorded: 0,
            fixed: 0,
            pos: 0.0,
            seen: [f32::NAN; 3],
            monitor: 1.0,
            out: 1.0,
        }
    }

    /// What it is doing now.
    pub fn mode(&self) -> State {
        self.mode
    }

    /// The loop's length in frames.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether it makes sound with nothing coming in.
    pub fn sounding(&self) -> bool {
        self.s.on && self.len > 0 && matches!(self.mode, State::Play | State::Overdub)
    }

    pub fn set(&mut self, s: &LooperSettings) {
        let counters = [s.clear, s.double, s.half];
        let first = self.seen[0].is_nan();
        if !first {
            if counters[0] != self.seen[0] {
                self.len = 0;
                self.recorded = 0;
                self.pos = 0.0;
                self.mode = State::Stop;
                self.pending = None;
            }
            if counters[1] != self.seen[1] && self.len > 0 && self.len * 2 <= CAPACITY {
                let n = self.len;
                self.left.copy_within(0..n, n);
                self.right.copy_within(0..n, n);
                self.len = 2 * n;
            }
            if counters[2] != self.seen[2] && self.len >= 2 {
                self.len /= 2;
                self.pos = self.pos.rem_euclid(self.len as f64);
            }
        }
        self.seen = counters;
        if first {
            // A song opening: its loop is gone (loops are not saved), so it starts stopped.
            self.mode = State::Stop;
        } else if s.state != self.s.state {
            self.pending = Some(s.state);
        }
        self.s = *s;
        if first {
            self.monitor = self.monitor_gain();
            self.out = db_to_gain(s.output_db);
        }
    }

    /// Changes state now.
    fn apply(&mut self, to: State, frames_per_beat: f64) {
        let finish = |me: &mut Self| {
            if me.mode == State::Record {
                me.len = me.recorded;
                me.pos = 0.0;
            }
        };
        match to {
            State::Stop => {
                finish(self);
                self.mode = State::Stop;
                self.pos = 0.0;
            }
            State::Record => {
                if self.mode != State::Record {
                    self.mode = State::Record;
                    self.recorded = 0;
                    self.len = 0;
                    self.pos = 0.0;
                    self.fixed = if self.s.bars > 0 {
                        fixed_length(self.s.bars, frames_per_beat)
                    } else {
                        0
                    };
                }
            }
            State::Play | State::Overdub => {
                let from = self.mode;
                finish(self);
                if self.len == 0 {
                    if to == State::Overdub {
                        // Overdubbing nothing is recording.
                        self.apply(State::Record, frames_per_beat);
                    } else {
                        self.mode = State::Stop;
                    }
                    return;
                }
                if from == State::Stop {
                    self.pos = if self.s.reverse {
                        self.len as f64 - 1.0
                    } else {
                        0.0
                    };
                }
                self.mode = to;
            }
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            return;
        }
        let n = left.len().min(right.len());
        let fpb = clock.frames_per_beat.max(1.0);
        // Where in the block a waiting change happens.
        let mut change_at = self.pending.map(|_| {
            let every = match self.s.quantize {
                1 => 1.0,
                2 => 4.0,
                _ => 0.0,
            };
            if every > 0.0 && clock.playing {
                frames_to_boundary(clock.quarters, every, fpb).ceil() as usize
            } else {
                0
            }
        });
        let ratio = (self.s.speed / 12.0).exp2() as f64;
        let step = if self.s.reverse { -ratio } else { ratio };
        let feedback = self.s.feedback;
        let out_to = db_to_gain(self.s.output_db);
        let (out0, mon0) = (self.out, self.monitor);
        let mut mon_to = self.monitor_gain();
        for i in 0..n {
            if change_at == Some(i) {
                if let Some(to) = self.pending.take() {
                    self.apply(to, fpb);
                }
                change_at = None;
                mon_to = self.monitor_gain();
            }
            let t = (i + 1) as f32 / n as f32;
            let out = out0 + (out_to - out0) * t;
            let mon = mon0 + (mon_to - mon0) * t;
            let (x, y) = (left[i], right[i]);
            let (wl, wr) = match self.mode {
                State::Stop => (0.0, 0.0),
                State::Record => {
                    if self.recorded < CAPACITY {
                        self.left[self.recorded] = x;
                        self.right[self.recorded] = y;
                        self.recorded += 1;
                    }
                    if (self.fixed > 0 && self.recorded >= self.fixed) || self.recorded >= CAPACITY
                    {
                        // Its length is reached: it plays from the next frame.
                        self.apply(State::Play, fpb);
                        mon_to = self.monitor_gain();
                    }
                    (0.0, 0.0)
                }
                State::Play => {
                    let v = self.read(self.pos);
                    self.pos = (self.pos + step).rem_euclid(self.len as f64);
                    v
                }
                State::Overdub => {
                    let k = (self.pos as usize).min(self.len - 1);
                    let v = (self.left[k], self.right[k]);
                    self.left[k] = v.0 * feedback + x;
                    self.right[k] = v.1 * feedback + y;
                    self.pos = (self.pos + step).rem_euclid(self.len as f64);
                    v
                }
            };
            left[i] = x * mon + wl * out;
            right[i] = y * mon + wr * out;
        }
        self.out = out_to;
        self.monitor = mon_to;
    }

    fn monitor_gain(&self) -> f32 {
        match self.s.monitor {
            Monitor::Always => 1.0,
            Monitor::Never => 0.0,
            Monitor::Recording => {
                if matches!(self.mode, State::Record | State::Overdub) {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    /// The loop at a fractional frame (linear, wrapping round its end).
    #[inline]
    fn read(&self, pos: f64) -> (f32, f32) {
        let i = pos as usize % self.len;
        let f = (pos - pos.floor()) as f32;
        let j = (i + 1) % self.len;
        if f == 0.0 {
            return (self.left[i], self.right[i]);
        }
        (
            self.left[i] + (self.left[j] - self.left[i]) * f,
            self.right[i] + (self.right[j] - self.right[i]) * f,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(playing: bool, quarters: f64) -> Clock {
        Clock {
            playing,
            quarters,
            frames_per_beat: 24_000.0,
        }
    }

    fn ramp(from: usize, n: usize) -> Vec<f32> {
        (from..from + n).map(|i| ((i % 997) as f32) / 997.0 - 0.5).collect()
    }

    /// Runs `x` through in blocks of 64 from beat `q`, stopped transport; returns the left out.
    fn run(lp: &mut Looper, x: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
            lp.process(a, b, &clock(false, 0.0));
        }
        l
    }

    fn with(state: State, base: &LooperSettings) -> LooperSettings {
        LooperSettings { state, ..*base }
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = LooperSettings {
            state: State::Overdub,
            bars: 4,
            monitor: Monitor::Recording,
            clear: 3.0,
            ..Default::default()
        };
        assert_eq!(LooperSettings::from_floats(&s.to_floats()), s);
        let w = LooperSettings::from_floats(&[1.0, 9.0, 99.0, 7.0, 2.0, -40.0, 0.0, 5.0]);
        assert_eq!((w.state, w.bars, w.quantize), (State::Overdub, 16, 2));
        assert_eq!((w.feedback, w.speed, w.monitor), (1.0, -12.0, Monitor::Always));
        assert_eq!(frames_to_boundary(3.5, 4.0, 100.0), 50.0);
        assert_eq!(frames_to_boundary(4.0, 4.0, 100.0), 0.0);
        assert_eq!(fixed_length(1, 24_000.0), 96_000);
    }

    #[test]
    fn records_and_plays_back_its_loop_exactly() {
        let base = LooperSettings {
            quantize: 0,
            monitor: Monitor::Never,
            ..Default::default()
        };
        let mut lp = Looper::new();
        lp.set(&base);
        lp.set(&with(State::Record, &base));
        let take = ramp(0, 10_000); // not a multiple of the block
        let out = run(&mut lp, &take);
        assert!(out.iter().all(|v| *v == 0.0), "nothing heard while recording");
        assert_eq!(lp.mode(), State::Record);
        lp.set(&with(State::Play, &base));
        // Three passes of silence in: the loop comes back exactly, round and round.
        let out = run(&mut lp, &vec![0.0; 30_000]);
        assert_eq!(lp.len(), 10_000);
        for (i, v) in out.iter().enumerate() {
            assert_eq!(*v, take[i % 10_000], "frame {i}");
        }
        // Stop: silence; Play again: from the top.
        lp.set(&with(State::Stop, &base));
        assert!(run(&mut lp, &[0.0; 64]).iter().all(|v| *v == 0.0));
        lp.set(&with(State::Play, &base));
        assert_eq!(run(&mut lp, &[0.0; 64])[..], take[..64]);
    }

    #[test]
    fn overdub_layers_and_counters_edit_the_loop() {
        let base = LooperSettings {
            quantize: 0,
            monitor: Monitor::Never,
            ..Default::default()
        };
        let mut lp = Looper::new();
        lp.set(&base);
        lp.set(&with(State::Record, &base));
        run(&mut lp, &vec![0.25; 1000]);
        lp.set(&with(State::Overdub, &base));
        run(&mut lp, &vec![0.5; 1000]);
        lp.set(&with(State::Play, &base));
        let out = run(&mut lp, &[0.0; 1000]);
        assert!(out.iter().all(|v| (*v - 0.75).abs() < 1e-6));
        // Double, then half.
        lp.set(&LooperSettings {
            double: 1.0,
            ..with(State::Play, &base)
        });
        assert_eq!(lp.len(), 2000);
        lp.set(&LooperSettings {
            double: 1.0,
            half: 1.0,
            ..with(State::Play, &base)
        });
        assert_eq!(lp.len(), 1000);
        // Clear: empty and stopped.
        lp.set(&LooperSettings {
            double: 1.0,
            half: 1.0,
            clear: 1.0,
            ..with(State::Stop, &base)
        });
        assert!(lp.is_empty());
        assert!(!lp.sounding());
    }

    #[test]
    fn fixed_length_and_quantized_changes_land_on_the_grid() {
        let base = LooperSettings {
            quantize: 1,
            bars: 1,
            monitor: Monitor::Never,
            ..Default::default()
        };
        let mut lp = Looper::new();
        lp.set(&base);
        lp.set(&with(State::Record, &base));
        // The song plays from beat 0.5: recording starts on beat 1 (12_000 frames in) and
        // lasts one bar (96_000 frames), then it plays.
        let fpb = 24_000.0;
        let mut q = 0.5;
        let mut l = vec![0.0f32; 128];
        let mut r = vec![0.0f32; 128];
        let mut frames = 0usize;
        let mut started = None;
        while frames < 120_000 {
            l.fill(0.1);
            r.fill(0.1);
            let was = lp.mode();
            lp.process(&mut l, &mut r, &clock(true, q));
            if was == State::Stop && lp.mode() == State::Record {
                started = Some(frames);
            }
            frames += 128;
            q += 128.0 / fpb;
        }
        let s = started.expect("it started recording");
        assert!((s as i64 - 11_904).abs() <= 128, "{s}");
        assert_eq!(lp.len(), 96_000);
        assert_eq!(lp.mode(), State::Play);
    }

    #[test]
    fn speed_and_reverse_read_the_loop_differently() {
        let base = LooperSettings {
            quantize: 0,
            monitor: Monitor::Never,
            ..Default::default()
        };
        let mut lp = Looper::new();
        lp.set(&base);
        lp.set(&with(State::Record, &base));
        let take = ramp(0, 2000);
        run(&mut lp, &take);
        lp.set(&LooperSettings {
            reverse: true,
            ..with(State::Play, &base)
        });
        let out = run(&mut lp, &[0.0; 4]);
        assert_eq!(out[0], take[0]);
        assert_eq!(out[1], take[1999]);
        lp.set(&with(State::Stop, &base));
        run(&mut lp, &[0.0; 4]);
        lp.set(&LooperSettings {
            speed: 12.0,
            ..with(State::Play, &base)
        });
        let out = run(&mut lp, &[0.0; 4]);
        assert!((out[1] - take[2]).abs() < 1e-6);
        // Monitoring always: the input passes too.
        lp.set(&LooperSettings {
            monitor: Monitor::Always,
            ..with(State::Stop, &base)
        });
        run(&mut lp, &[0.0; 64]);
        assert_eq!(run(&mut lp, &[0.3; 64])[63], 0.3);
    }
}
