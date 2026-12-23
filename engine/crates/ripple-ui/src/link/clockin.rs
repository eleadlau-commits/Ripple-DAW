//! Following MIDI clock (N7e), as the page's midiclock.js (Live's Sync in): the tempo from the
//! ticks (24 a quarter note), Start, Continue and Stop for the transport, the Song Position
//! Pointer for where to play from, and a phase-locked loop that keeps the song's beat on the
//! clock's. Fed by the desktop's own MIDI inputs (ripple-bridge `take_midi_clock`: each
//! message stamped where it was played, with the beat the engine was heard on at its stamp).
//!
//! The loop, as midiclock.js's (keep the two alike):
//! - **Tempo**: a least-squares line through the last 8 beats of tick times, so USB jitter
//!   averages out; told when it moved by more than the tolerance from the tempo last told, at
//!   most once a beat, rounded to a thousandth.
//! - **Phase**: each tick says where the clock's beat is (from the pointer, or 0 at Start, plus a
//!   24th a tick); the engine's beat at the tick's time on the fitted line is compared with it;
//!   once a beat the mean error, if over the deadband, nudges the transport (the engine's
//!   NudgePhase). Measures wait a few ticks after a nudge while it lands.
//! - **Deadband** from the measured noise: three standard errors of it, within 0.25 to 1.2 ms.
//!
//! Plain arithmetic, tested; [`crate::app::Workspace`] does what it asks.

/// Ticks a quarter note.
pub const PPQ: usize = 24;
/// Ticks the tempo's line is fitted through (8 beats).
pub const FIT: usize = PPQ * 8;
/// Phase errors under this (seconds) are always left alone.
pub const DEADBAND: f64 = 0.00025;
/// The deadband never grows past this (seconds).
pub const MAX_DEADBAND: f64 = 0.0012;
/// Ticks to wait after a nudge before measuring again.
const SETTLE_TICKS: usize = 8;

/// The deadband (seconds) for a noise of `noise` (seconds): three of it, kept in range.
pub fn deadband(noise: f64) -> f64 {
    let n = if noise.is_finite() { noise } else { 0.0 };
    (3.0 * n).clamp(DEADBAND, MAX_DEADBAND)
}

/// The mean of `errs` and its standard error.
pub fn mean_and_error(errs: &[f64]) -> (f64, f64) {
    let n = errs.len() as f64;
    if errs.is_empty() {
        return (0.0, 0.0);
    }
    let mean = errs.iter().sum::<f64>() / n;
    if errs.len() < 2 {
        return (mean, 0.0);
    }
    let v = errs.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / (n - 1.0);
    (mean, (v / n).sqrt())
}

/// The least-squares line t = a + b·n through tick times at tick numbers: (a, b), or None.
pub fn fit_line(ns: &[f64], times: &[f64]) -> Option<(f64, f64)> {
    let n = times.len();
    if n < 2 {
        return None;
    }
    let mn = ns.iter().sum::<f64>() / n as f64;
    let mt = times.iter().sum::<f64>() / n as f64;
    let (mut num, mut den) = (0.0, 0.0);
    for i in 0..n {
        let d = ns[i] - mn;
        num += d * (times[i] - mt);
        den += d * d;
    }
    if den <= 0.0 {
        return None;
    }
    let b = num / den;
    Some((mt - b * mn, b))
}

/// What a clock message means.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Message {
    Tick,
    Start,
    Continue,
    Stop,
    /// The Song Position Pointer: quarter notes from bar one.
    Position(f64),
}

/// midiclock.js clockMessage.
pub fn message(data: &[u8]) -> Option<Message> {
    Some(match data.first()? {
        0xf8 => Message::Tick,
        0xfa => Message::Start,
        0xfb => Message::Continue,
        0xfc => Message::Stop,
        0xf2 => {
            let lsb = *data.get(1).unwrap_or(&0) as u32 & 0x7f;
            let msb = *data.get(2).unwrap_or(&0) as u32 & 0x7f;
            Message::Position(((msb << 7) | lsb) as f64 / 4.0)
        }
        _ => return None,
    })
}

/// What following asks of the transport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Tempo(f64),
    Start,
    Continue,
    Stop,
    Position(f64),
    /// Move the playing transport by this many frames.
    Nudge(i64),
}

/// The clock follower (midiclock.js createClockIn).
#[derive(Clone, Debug)]
pub struct ClockIn {
    /// Tempo moves smaller than this (bpm) aren't told.
    pub tolerance: f64,
    /// Frames a second.
    pub rate: f64,
    ns: Vec<f64>,
    times: Vec<f64>,
    tick: usize,
    origin: f64,
    running: bool,
    told: Option<f64>,
    since_told: usize,
    errs: Vec<f64>,
    hold: usize,
    noise_var: f64,
    last: Option<f64>,
    /// The last phase error measured (seconds, the clock ahead positive).
    pub error: Option<f64>,
    /// Nudges sent.
    pub nudges: usize,
    /// The measured noise and the deadband it set (seconds).
    pub noise: f64,
    pub deadband: f64,
}

impl Default for ClockIn {
    fn default() -> Self {
        ClockIn::new(0.02, 48_000.0)
    }
}

impl ClockIn {
    pub fn new(tolerance: f64, rate: f64) -> Self {
        ClockIn {
            tolerance,
            rate,
            ns: Vec::with_capacity(FIT + 1),
            times: Vec::with_capacity(FIT + 1),
            tick: 0,
            origin: 0.0,
            running: false,
            told: None,
            since_told: 0,
            errs: Vec::with_capacity(PPQ),
            hold: 0,
            noise_var: 0.0,
            last: None,
            error: None,
            nudges: 0,
            noise: 0.0,
            deadband: DEADBAND,
        }
    }

    /// The tempo last told.
    pub fn bpm(&self) -> Option<f64> {
        self.told
    }

    fn reset(&mut self) {
        self.ns.clear();
        self.times.clear();
        self.errs.clear();
        self.tick = 0;
        self.hold = 0;
        self.since_told = 0;
        self.last = None;
    }

    fn on_tick(&mut self, t: f64, beat: Option<f64>, out: &mut Vec<Act>) {
        self.ns.push(self.tick as f64);
        self.times.push(t);
        if self.times.len() > FIT {
            self.ns.remove(0);
            self.times.remove(0);
        }
        let line = if self.times.len() >= PPQ {
            fit_line(&self.ns, &self.times)
        } else {
            None
        };
        if let Some((_, b)) = line {
            self.since_told += 1;
            if self.since_told >= PPQ {
                self.since_told = 0;
                let bpm = 60.0 / (b * PPQ as f64);
                if bpm > 20.0
                    && bpm < 999.0
                    && self
                        .told
                        .is_none_or(|told| (bpm - told).abs() > self.tolerance)
                {
                    let told = (bpm * 1000.0).round() / 1000.0;
                    self.told = Some(told);
                    out.push(Act::Tempo(told));
                }
            }
        }
        if let (true, Some((a, b)), Some(heard)) = (self.running, line, beat) {
            if heard.is_finite() {
                if self.hold > 0 {
                    self.hold -= 1;
                } else {
                    let bps = self.told.unwrap_or(60.0 / (b * PPQ as f64)) / 60.0;
                    let fitted = a + b * self.tick as f64;
                    let want = self.origin + self.tick as f64 / PPQ as f64;
                    self.errs.push(want - (heard + (fitted - t) * bps));
                    if self.errs.len() >= PPQ {
                        let (mean, se) = mean_and_error(&self.errs);
                        self.errs.clear();
                        let seconds = mean / bps;
                        let mut v = (se / bps).powi(2);
                        if let Some(last) = self.last {
                            v = v.max((seconds - last).powi(2) / 2.0);
                        }
                        self.noise_var = if self.noise_var > 0.0 {
                            self.noise_var + (v - self.noise_var) * 0.25
                        } else {
                            v
                        };
                        self.noise = self.noise_var.sqrt();
                        self.deadband = deadband(self.noise);
                        self.error = Some(seconds);
                        self.last = Some(seconds);
                        if seconds.abs() > self.deadband {
                            self.nudges += 1;
                            self.hold = SETTLE_TICKS;
                            self.last = None;
                            out.push(Act::Nudge((seconds * self.rate).round() as i64));
                        }
                    }
                }
            }
        }
        self.tick += 1;
    }

    /// One message played at `t` seconds (any steady clock), with the engine's heard beat at
    /// `t` (None: stopped). What it asks, in order (none if it wasn't clock).
    pub fn feed(&mut self, data: &[u8], t: f64, beat: Option<f64>) -> Vec<Act> {
        let mut out = Vec::new();
        let Some(m) = message(data) else {
            return out;
        };
        match m {
            Message::Tick => self.on_tick(t, beat, &mut out),
            Message::Position(b) => {
                self.origin = b;
                self.reset();
                out.push(Act::Position(b));
            }
            Message::Start => {
                self.origin = 0.0;
                self.reset();
                self.running = true;
                out.push(Act::Start);
            }
            Message::Continue => {
                self.reset();
                self.running = true;
                out.push(Act::Continue);
            }
            Message::Stop => {
                self.running = false;
                out.push(Act::Stop);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tick stream at `bpm` from `t0` for `beats`, with `jitter(i)` seconds added.
    fn ticks(bpm: f64, beats: usize, jitter: impl Fn(usize) -> f64) -> Vec<f64> {
        let dt = 60.0 / bpm / PPQ as f64;
        (0..beats * PPQ)
            .map(|i| i as f64 * dt + jitter(i))
            .collect()
    }

    #[test]
    fn messages_read_as_midiclock_js_reads_them() {
        assert_eq!(message(&[0xf8]), Some(Message::Tick));
        assert_eq!(message(&[0xfa]), Some(Message::Start));
        assert_eq!(message(&[0xfb]), Some(Message::Continue));
        assert_eq!(message(&[0xfc]), Some(Message::Stop));
        // 16th notes: 0x10 | 0x01 << 7 = 144 sixteenths = 36 beats.
        assert_eq!(message(&[0xf2, 0x10, 0x01]), Some(Message::Position(36.0)));
        assert_eq!(message(&[0x90, 60, 100]), None);
    }

    #[test]
    fn a_steady_clock_tells_one_tempo_and_then_nothing() {
        let mut c = ClockIn::default();
        let mut told = Vec::new();
        for t in ticks(123.0, 16, |_| 0.0) {
            for a in c.feed(&[0xf8], t, None) {
                if let Act::Tempo(b) = a {
                    told.push(b);
                }
            }
        }
        assert_eq!(told, vec![123.0]);
        assert_eq!(c.bpm(), Some(123.0));
    }

    #[test]
    fn usb_jitter_averages_out() {
        let mut c = ClockIn::default();
        let mut told = Vec::new();
        // ±1 ms, as a USB keyboard's ticks come.
        for t in ticks(97.5, 24, |i| if i % 2 == 0 { 0.001 } else { -0.001 }) {
            for a in c.feed(&[0xf8], t, None) {
                if let Act::Tempo(b) = a {
                    told.push(b);
                }
            }
        }
        assert!(told.len() <= 2, "{told:?}");
        assert!((c.bpm().unwrap() - 97.5).abs() < 0.03, "{:?}", c.bpm());
    }

    #[test]
    fn start_stop_and_the_pointer_go_to_the_transport() {
        let mut c = ClockIn::default();
        assert_eq!(c.feed(&[0xf2, 8, 0], 0.0, None), vec![Act::Position(2.0)]);
        assert_eq!(c.feed(&[0xfa], 0.0, None), vec![Act::Start]);
        assert_eq!(c.feed(&[0xfc], 0.0, None), vec![Act::Stop]);
        assert_eq!(c.feed(&[0xfb], 0.0, None), vec![Act::Continue]);
        assert!(c.feed(&[0x80, 1, 2], 0.0, None).is_empty());
    }

    #[test]
    fn a_late_engine_is_nudged_onto_the_clock_and_a_locked_one_left_alone() {
        let bpm = 120.0;
        let late = 0.005; // the engine 5 ms behind the clock
        let mut c = ClockIn::default();
        c.feed(&[0xfa], 0.0, None);
        let mut nudges = Vec::new();
        for (i, t) in ticks(bpm, 8, |_| 0.0).into_iter().enumerate() {
            let heard = (t - late) * bpm / 60.0;
            let _ = i;
            for a in c.feed(&[0xf8], t, Some(heard)) {
                if let Act::Nudge(f) = a {
                    nudges.push(f);
                }
            }
        }
        assert!(!nudges.is_empty());
        // 5 ms at 48 kHz: 240 frames forward.
        assert!((nudges[0] - 240).abs() <= 2, "{nudges:?}");
        // On the clock: no nudge.
        let mut c = ClockIn::default();
        c.feed(&[0xfa], 0.0, None);
        let mut any = false;
        for t in ticks(bpm, 8, |_| 0.0) {
            any |= c
                .feed(&[0xf8], t, Some(t * bpm / 60.0))
                .iter()
                .any(|a| matches!(a, Act::Nudge(_)));
        }
        assert!(!any);
        assert!(c.error.unwrap().abs() < 1e-6);
    }

    #[test]
    fn the_deadband_follows_the_noise() {
        assert_eq!(deadband(0.0), DEADBAND);
        assert_eq!(deadband(f64::NAN), DEADBAND);
        assert_eq!(deadband(1.0), MAX_DEADBAND);
        assert!((deadband(0.0002) - 0.0006).abs() < 1e-12);
        let (m, se) = mean_and_error(&[1.0, 3.0]);
        assert_eq!(m, 2.0);
        assert!((se - 1.0).abs() < 1e-12);
        let (a, b) = fit_line(&[0.0, 1.0, 2.0], &[1.0, 3.0, 5.0]).unwrap();
        assert!((a - 1.0).abs() < 1e-12 && (b - 2.0).abs() < 1e-12);
    }
}
