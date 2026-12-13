//! CV Clock In (code 118) and CV Clock Out (code 119): a modular's clock and the song's.
//!
//! **Clock Out** sends pulses on the song's beat while it plays: `ppqn` a quarter note, each
//! high for its width (a share of the pulse's time) at its level, on the frame the beat
//! reaches it. A reset pulse goes to a second output when playback starts, and a run gate (high
//! while playing) to a third, as clock modules expect.
//!
//! **Clock In** listens to a clock on an interface input: a rising edge past the threshold
//! (falling back below half of it re-arms it) is a pulse, timed to the fraction of a frame,
//! and the tempo is the average pulse spacing over the last beat. The page reads it from the
//! board and, when the device follows, sets the song's tempo (as the Tempo Follower does).
//!
//! As Max for Live's CV Clock In and Out (CV Tools, studied through Ableton's public pages only).

use ripple_device_sdk::{Check, Field, Manifest, Saved, Value};
use super::cv_io::{self, board_slot, board_write, in_channel, out_channel};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;

/// Their codes: saved by the page in songs (`core/devices/cv-clock-in.js`,
/// `core/devices/cv-clock-out.js`). Never change them.
pub const CLOCK_IN: u16 = 118;
pub const CLOCK_OUT: u16 = 119;
pub const IN_FLOATS: usize = 6;
pub const OUT_FLOATS: usize = 8;
#[cfg(test)]
const FS: f64 = crate::SAMPLE_RATE as f64;

/// The pulses a quarter note either can use.
pub const PPQN: [u32; 8] = [1, 2, 4, 8, 12, 16, 24, 48];

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/cvClockIn.js`) and the plug-in's fields come from it.
pub const CLOCK_IN_MANIFEST: Manifest = Manifest {
    code: 118,
    key: "cvClockIn",
    name: "CV Clock In",
    role: crate::chain::Role::Audio,
    about: "Listens to a clock pulse from a modular on an interface input. When it follows, the song’s tempo follows the clock. A rising edge past the threshold counts as a pulse. Desktop app only.",
    fields: &[
        Field::flag("on", "On", true),
        Field::int("input", "Input", 0.0, 32.0, 0.0),
        Field::choice("ppqn", "Ppqn", &["1", "2", "4", "8", "12", "16", "24", "48"], 6).saved(Saved::NumericChoice),
        Field::linear("threshold", "Threshold", 0.1, 10.0, 1.0, "V")
            .param("CV Clock In threshold"),
        Field::flag("follow", "Follow", true),
    ],
    presets: &[
        ("24 PPQN", &[("input", Value::Num(1.0)), ("ppqn", Value::Num(24.0))]),
        ("Quarter Notes", &[("input", Value::Num(1.0)), ("ppqn", Value::Num(1.0))]),
        ("Sixteenths", &[("input", Value::Num(1.0)), ("ppqn", Value::Num(4.0))]),
    ],
    check: Check {
        card: "cv-clock-in",
        heard: &[],
    },
    round_trip: Some(|v| ClockInSettings::from_floats(v).map(|s| s.to_floats().to_vec()).unwrap_or_default()),
    ..Manifest::NONE
};

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/cvClockOut.js`) and the plug-in's fields come from it.
pub const CLOCK_OUT_MANIFEST: Manifest = Manifest {
    code: 119,
    key: "cvClockOut",
    name: "CV Clock Out",
    role: crate::chain::Role::Audio,
    about: "Sends the song’s beat to a modular as clock pulses on an interface output, with a reset pulse when playback starts and a run gate while it plays. Set the pulses per quarter note and their width. Desktop app only.",
    fields: &[
        Field::flag("on", "On", true),
        Field::int("out", "Out", 0.0, 32.0, 0.0),
        Field::choice("ppqn", "Ppqn", &["1", "2", "4", "8", "12", "16", "24", "48"], 6).saved(Saved::NumericChoice),
        Field::linear("width", "Width", 0.01, 0.99, 0.5, "")
            .param("CV Clock Out width"),
        Field::linear("level", "Level", 0.0, 10.0, 5.0, "V")
            .param("CV Clock Out level"),
        Field::int("reset", "Reset", 0.0, 32.0, 0.0),
        Field::int("run", "Run", 0.0, 32.0, 0.0),
    ],
    presets: &[
        ("24 PPQN Clock", &[("out", Value::Num(3.0)), ("ppqn", Value::Num(24.0))]),
        ("Sixteenths, Reset and Run", &[("out", Value::Num(3.0)), ("ppqn", Value::Num(4.0)), ("reset", Value::Num(4.0)), ("run", Value::Num(5.0))]),
        ("Quarter Note Triggers", &[("out", Value::Num(3.0)), ("ppqn", Value::Num(1.0)), ("width", Value::Num(0.05))]),
    ],
    check: Check {
        card: "cv-clock-out",
        heard: &[],
    },
    round_trip: Some(|v| ClockOutSettings::from_floats(v).map(|s| s.to_floats().to_vec()).unwrap_or_default()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[
    KindInfo::new(CLOCK_IN, "cvClockIn", IN_FLOATS, Role::Audio, |m| {
        Box::new(ClockInUnit::at_rate(m.max_block, m.sample_rate))
    })
.manifest(&CLOCK_IN_MANIFEST)
    .bench("CV Clock In (24 PPQN)", || {
        ClockInSettings {
            input: 1,
            ..Default::default()
        }
        .to_floats()
        .to_vec()
    }),
    KindInfo::new(CLOCK_OUT, "cvClockOut", OUT_FLOATS, Role::Audio, |m| {
        Box::new(ClockOutUnit::new(m.max_block))
    })
.manifest(&CLOCK_OUT_MANIFEST)
    .bench("CV Clock Out (24 PPQN, reset, run)", || {
        ClockOutSettings {
            out: 3,
            reset: 4,
            run: 5,
            ..Default::default()
        }
        .to_floats()
        .to_vec()
    }),
];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

fn ppqn_of(v: f32) -> u32 {
    PPQN[(v.max(0.0) as usize).min(PPQN.len() - 1)]
}

fn ppqn_index(p: u32) -> f32 {
    PPQN.iter().position(|&x| x == p).unwrap_or(6) as f32
}

// ---- Clock Out ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockOutSettings {
    pub on: bool,
    pub out: u8,
    pub ppqn: u32,
    /// The share of each pulse's time it is high, 0.01..0.99.
    pub width: f32,
    /// Volts while high, 0..10.
    pub level: f32,
    /// Where the reset pulse goes (0: none).
    pub reset: u8,
    /// Where the run gate goes (0: none).
    pub run: u8,
    pub slot: f32,
}

impl Default for ClockOutSettings {
    fn default() -> Self {
        Self {
            on: true,
            out: 0,
            ppqn: 24,
            width: 0.5,
            level: 5.0,
            reset: 0,
            run: 0,
            slot: 0.0,
        }
    }
}

impl ClockOutSettings {
    /// on, out, ppqn (index of [`PPQN`]), width, level, reset out, run out, board slot.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < OUT_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            out: out_channel(v[1]),
            ppqn: ppqn_of(v[2]),
            width: v[3].clamp(0.01, 0.99),
            level: v[4].clamp(0.0, 10.0),
            reset: out_channel(v[5]),
            run: out_channel(v[6]),
            slot: v[7],
        })
    }

    pub fn to_floats(&self) -> [f32; OUT_FLOATS] {
        [
            self.on as u32 as f32,
            self.out as f32,
            ppqn_index(self.ppqn),
            self.width,
            self.level,
            self.reset as f32,
            self.run as f32,
            self.slot,
        ]
    }
}

/// Whether the clock is high `quarters` into the song.
#[inline]
pub fn clock_high(quarters: f64, ppqn: u32, width: f32) -> bool {
    let t = quarters * ppqn as f64;
    // A hair of slack, so a pulse due on this very frame isn't lost to rounding.
    (t + 1e-9).rem_euclid(1.0) < width as f64
}

/// How long the reset pulse lasts: 5 ms.
pub const RESET_FRAMES: u32 = 240;

pub struct ClockOutUnit {
    s: ClockOutSettings,
    was_playing: bool,
    high: bool,
    reset_left: u32,
    pulses: u32,
    clock: Vec<f32>,
    reset: Vec<f32>,
    run: Vec<f32>,
}

impl ClockOutUnit {
    pub fn new(max_block: usize) -> Self {
        Self {
            s: ClockOutSettings::default(),
            was_playing: false,
            high: false,
            reset_left: 0,
            pulses: 0,
            clock: vec![0.0; max_block],
            reset: vec![0.0; max_block],
            run: vec![0.0; max_block],
        }
    }

    /// One block of the clock, reset and run outputs (volts) into its buffers.
    pub fn render(&mut self, n: usize, clock: &crate::effects::Clock) -> [&[f32]; 3] {
        let s = self.s;
        let n = n.min(self.clock.len());
        if clock.playing && !self.was_playing {
            self.reset_left = RESET_FRAMES;
        }
        self.was_playing = clock.playing;
        let fpb = clock.frames_per_beat.max(1.0);
        for i in 0..n {
            let h = clock.playing && clock_high(clock.quarters + i as f64 / fpb, s.ppqn, s.width);
            if h && !self.high {
                self.pulses = self.pulses.wrapping_add(1);
            }
            self.high = h;
            self.clock[i] = if h { s.level } else { 0.0 };
            self.reset[i] = if self.reset_left > 0 {
                self.reset_left -= 1;
                s.level
            } else {
                0.0
            };
            self.run[i] = if clock.playing { s.level } else { 0.0 };
        }
        [&self.clock[..n], &self.reset[..n], &self.run[..n]]
    }

    /// Pulses sent so far.
    pub fn pulses(&self) -> u32 {
        self.pulses
    }
}

impl Unit for ClockOutUnit {
    fn always(&self) -> bool {
        self.s.on && (self.s.out != 0 || self.s.reset != 0 || self.s.run != 0)
    }
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = ClockOutSettings::from_floats(&clean::<OUT_FLOATS>(v)) {
            self.s = s;
        }
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], ctx: &Ctx) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = l.len().min(self.clock.len());
        self.render(n, &ctx.clock);
        for (buf, ch) in [
            (&mut self.clock, s.out),
            (&mut self.reset, s.reset),
            (&mut self.run, s.run),
        ] {
            if ch != 0 {
                for x in &mut buf[..n] {
                    *x = cv_io::volts_to_sample(*x);
                }
                cv_io::send(ctx.io, ch, &buf[..n]);
            }
        }
        if let Some(slot) = board_slot(s.slot) {
            board_write(slot, 0, self.pulses as f32);
            board_write(slot, 1, ctx.clock.playing as u32 as f32);
        }
    }
}

// ---- Clock In ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockInSettings {
    pub on: bool,
    pub input: u8,
    pub ppqn: u32,
    /// Volts a pulse must rise past, 0.1..10.
    pub threshold: f32,
    /// Whether the song's tempo follows it (the page acts on it).
    pub follow: bool,
    pub slot: f32,
}

impl Default for ClockInSettings {
    fn default() -> Self {
        Self {
            on: true,
            input: 0,
            ppqn: 24,
            threshold: 1.0,
            follow: true,
            slot: 0.0,
        }
    }
}

impl ClockInSettings {
    /// on, input, ppqn (index of [`PPQN`]), threshold (V), follow, board slot.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < IN_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            input: in_channel(v[1]),
            ppqn: ppqn_of(v[2]),
            threshold: v[3].clamp(0.1, 10.0),
            follow: v[4] != 0.0,
            slot: v[5],
        })
    }

    pub fn to_floats(&self) -> [f32; IN_FLOATS] {
        [
            self.on as u32 as f32,
            self.input as f32,
            ppqn_index(self.ppqn),
            self.threshold,
            self.follow as u32 as f32,
            self.slot,
        ]
    }
}

/// Beats a minute for pulses `spacing` frames apart at `ppqn`, at sample rate `fs`.
pub fn bpm_of(spacing: f64, ppqn: u32, fs: f64) -> f64 {
    if spacing <= 0.0 {
        0.0
    } else {
        60.0 * fs / (spacing * ppqn as f64)
    }
}

/// A clock follower: pulses in, tempo out (no allocation).
#[derive(Debug, Clone)]
pub struct ClockFollower {
    /// The sample rate, Hz.
    fs: f64,
    armed: bool,
    last: f64,
    /// The frame the follower is at (frames heard in all).
    at: f64,
    prev: f32,
    spacings: [f64; 48],
    count: usize,
    next: usize,
    pub pulses: u32,
}

impl Default for ClockFollower {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl ClockFollower {
    /// One hearing pulses at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs: fs as f64,
            armed: true,
            last: -1.0,
            at: 0.0,
            prev: 0.0,
            spacings: [0.0; 48],
            count: 0,
            next: 0,
            pulses: 0,
        }
    }

    /// Hears a block of volts.
    pub fn hear(&mut self, volts: &[f32], threshold: f32, ppqn: u32) {
        let keep = (ppqn as usize).clamp(1, self.spacings.len());
        for &v in volts {
            if self.armed && v >= threshold && self.prev < threshold {
                // Where between the frames it crossed.
                let frac = ((threshold - self.prev) / (v - self.prev)).clamp(0.0, 1.0) as f64;
                let t = self.at - 1.0 + frac;
                if self.last >= 0.0 {
                    let gap = t - self.last;
                    // A gap far from the average restarts it (the clock stopped or jumped).
                    let avg = self.average();
                    if avg > 0.0 && !(0.5 * avg..2.0 * avg).contains(&gap) {
                        self.count = 0;
                    }
                    self.spacings[self.next % keep] = gap;
                    self.next = (self.next + 1) % keep;
                    self.count = (self.count + 1).min(keep);
                }
                self.last = t;
                self.armed = false;
                self.pulses = self.pulses.wrapping_add(1);
            } else if !self.armed && v < 0.5 * threshold {
                self.armed = true;
            }
            self.prev = v;
            self.at += 1.0;
        }
        // Silent for two seconds: no clock.
        if self.last >= 0.0 && self.at - self.last > 2.0 * self.fs {
            self.count = 0;
            self.last = -1.0;
        }
    }

    fn average(&self) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        self.spacings[..self.count].iter().sum::<f64>() / self.count as f64
    }

    /// The tempo it hears (0: none yet).
    pub fn bpm(&self, ppqn: u32) -> f64 {
        bpm_of(self.average(), ppqn, self.fs)
    }
}

pub struct ClockInUnit {
    fs: f32,
    s: ClockInSettings,
    follower: ClockFollower,
    buf: Vec<f32>,
}

impl ClockInUnit {
    pub fn new(max_block: usize) -> Self {
        Self::at_rate(max_block, crate::SAMPLE_RATE as f32)
    }

    /// One hearing pulses at sample rate `fs`.
    pub fn at_rate(max_block: usize, fs: f32) -> Self {
        Self {
            fs,
            s: ClockInSettings::default(),
            follower: ClockFollower::at_rate(fs),
            buf: vec![0.0; max_block],
        }
    }
}

impl Unit for ClockInUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = ClockInSettings::from_floats(&clean::<IN_FLOATS>(v)) {
            if s.ppqn != self.s.ppqn {
                self.follower = ClockFollower::at_rate(self.fs);
            }
            self.s = s;
        }
    }
    fn live_only(&self) -> bool {
        self.s.on && self.s.input != 0
    }
    fn always(&self) -> bool {
        self.s.on && self.s.input != 0
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], ctx: &Ctx) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = l.len().min(self.buf.len());
        cv_io::receive(ctx.io, s.input, &mut self.buf[..n]);
        for x in &mut self.buf[..n] {
            *x = cv_io::sample_to_volts(*x);
        }
        self.follower.hear(&self.buf[..n], s.threshold, s.ppqn);
        if let Some(slot) = board_slot(s.slot) {
            board_write(slot, 0, self.follower.bpm(s.ppqn) as f32);
            board_write(slot, 1, self.follower.pulses as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Clock;

    #[test]
    fn settings_round_trip() {
        let s = ClockOutSettings {
            out: 3,
            ppqn: 4,
            width: 0.2,
            level: 8.0,
            reset: 5,
            run: 6,
            slot: 2.0,
            ..Default::default()
        };
        assert_eq!(ClockOutSettings::from_floats(&s.to_floats()), Some(s));
        let s = ClockInSettings {
            input: 2,
            ppqn: 48,
            threshold: 2.0,
            follow: false,
            slot: 3.0,
            ..Default::default()
        };
        assert_eq!(ClockInSettings::from_floats(&s.to_floats()), Some(s));
    }

    /// The clock pulses at 24 PPQN at 120 bpm: a pulse every 1000 frames, on the beat.
    #[test]
    fn the_clock_pulses_at_24_ppqn_at_120_bpm() {
        let mut u = ClockOutUnit::new(256);
        u.set(
            &ClockOutSettings {
                out: 3,
                ..Default::default()
            }
            .to_floats(),
        );
        let fpb = FS / 2.0;
        let mut rises = Vec::new();
        let mut prev = 0.0;
        let mut at = 0usize;
        // Two seconds in blocks of an odd size, from the song's start.
        while at < 96_000 {
            let n = 97.min(96_000 - at);
            let clock = Clock {
                playing: true,
                quarters: at as f64 / fpb,
                frames_per_beat: fpb,
            };
            let [c, reset, run] = u.render(n, &clock);
            assert!(run.iter().all(|&x| x == 5.0));
            if at == 0 {
                assert_eq!(reset[0], 5.0, "a reset pulse at the start");
            }
            for (i, &x) in c.iter().enumerate() {
                if x > 0.0 && prev == 0.0 {
                    rises.push(at + i);
                }
                prev = x;
            }
            at += n;
        }
        assert_eq!(rises.len(), 96, "2 s at 120 bpm is 4 beats of 24");
        assert_eq!(rises[0], 0);
        assert!(rises.windows(2).all(|w| w[1] - w[0] == 1000), "{rises:?}");
        // High for half of each pulse.
        assert_eq!(u.pulses(), 96);
        // Stopped: silent.
        let [c, _, run] = u.render(256, &Clock::STOPPED);
        assert!(c.iter().chain(run).all(|&x| x == 0.0));
    }

    #[test]
    fn clock_in_hears_the_tempo() {
        // Clock Out's pulses at 24 PPQN and 133 bpm into Clock In.
        let mut out = ClockOutUnit::new(512);
        out.set(&ClockOutSettings::default().to_floats());
        let mut f = ClockFollower::default();
        let fpb = FS * 60.0 / 133.0;
        let mut at = 0;
        while at < 96_000 {
            let clock = Clock {
                playing: true,
                quarters: at as f64 / fpb,
                frames_per_beat: fpb,
            };
            let [c, ..] = out.render(512, &clock);
            f.hear(c, 1.0, 24);
            at += 512;
        }
        assert!((f.bpm(24) - 133.0).abs() < 0.05, "{}", f.bpm(24));
        // Silence: the tempo goes.
        f.hear(&vec![0.0; 100_000], 1.0, 24);
        assert_eq!(f.bpm(24), 0.0);
    }
}
