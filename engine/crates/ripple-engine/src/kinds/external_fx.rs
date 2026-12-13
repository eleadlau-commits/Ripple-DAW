//! External Audio Effect (Live's device of the same name): the track's sound goes out of a
//! pair (or one) of the audio interface's outputs to a hardware processor, and comes back in
//! through a pair (or one) of its inputs, with a gain each way, Dry/Wet and a phase invert.
//!
//! **Latency.** What comes back is late by the round trip: the interface's output and input
//! latencies, the converters and the hardware. Live asks for it by hand (Hardware Latency);
//! here the card's **Ping** measures it: the device sends a 63-frame maximum-length sequence
//! out ([`external::ping_at`]), keeps what comes back, and the lag where the cross-correlation
//! peaks is the round trip. The page saves it as the device's `latency` (one undo step), and
//! the device reports it for delay compensation, so the hardware's sound lines up with every
//! other track. The dry part is held back by the same latency, so Dry/Wet mixes in time.
//!
//! **Off an interface** (the browser, offline renders and exports) there is nowhere to send to:
//! the device passes its sound through, held back by its latency so the mix stays aligned.
//!
//! The device hears the interface's inputs, so its track always runs inside the audio callback
//! ([`Unit::live_only`]), never a block ahead.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, MakeCtx, Role, Unit};
use crate::external::{self, Meter, MAX_LATENCY, PING_LEN};
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/external-fx.js` has the same). Never
/// change it.
pub const CODE: u16 = 69;
/// On, Audio To (first output channel, -1 none) and whether it is a pair, Audio From (first
/// input channel, -1 none) and whether it is a pair, the gains out and back (dB), Dry/Wet,
/// invert, the latency (frames), and the device's key (two numbers: its meters and pings on the
/// page, [`external::Bus::meter`]).
pub const FLOATS: usize = 12;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/externalFx.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 69,
    key: "externalFx",
    name: "External Audio Effect",
    role: crate::chain::Role::Audio,
    about: "Sends the track’s sound out of your audio interface to a hardware effect and brings it back through the interface’s inputs. Set the gain each way, Dry/Wet and phase. Ping measures the round trip so delay compensation keeps the hardware in time. It works in the desktop app; in the browser the sound passes through.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("audioTo", "Audio To", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("audioTo", "Audio To", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("audioFrom", "Audio From", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("audioFrom", "Audio From", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("gainOut", "Gain out", -70.0, 24.0, 0.0, "dB")
            .param("External Audio Effect gain out"),
        Field::linear("gainIn", "Gain in", -70.0, 24.0, 0.0, "dB")
            .param("External Audio Effect gain in"),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 1.0, "%")
            .param("External Audio Effect dry/wet"),
        Field::flag("invert", "Invert", false),
        Field::int("latency", "Latency", 0.0, 9600.0, 0.0),
        Field::linear("id", "Id", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("id", "Id", 0.0, 1.0, 0.0, "").computed(),
    ],
    presets: &[
        ("Outboard Compressor (3/4)", &[("audioTo", Value::Name("3/4")), ("audioFrom", Value::Name("3/4"))]),
        ("Guitar Pedal (mono 3)", &[("audioTo", Value::Name("3")), ("audioFrom", Value::Name("3")), ("gainOut", Value::Num(-12.0)), ("gainIn", Value::Num(6.0))]),
        ("Spring Reverb Send (50%)", &[("audioTo", Value::Name("3/4")), ("audioFrom", Value::Name("3/4")), ("mix", Value::Num(0.5))]),
    ],
    check: Check {
        card: "external-fx",
        heard: &[],
    },
    round_trip: Some(|v| ExternalFxSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "externalFx", FLOATS, Role::Audio, |m| {
    Box::new(ExternalFx::new(m))
})
.manifest(&MANIFEST)
.bench("External Audio Effect (off an interface: through, 5 ms late)", || {
    ExternalFxSettings {
        latency: 240,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// The highest gain each way, dB.
pub const GAIN_MAX: f32 = 24.0;
/// Frames the dry delay holds (a power of two past the longest latency and block).
const LINE: usize = 1 << 14;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExternalFxSettings {
    pub on: bool,
    /// First interface output channel (0-based), or none.
    pub to: Option<usize>,
    pub to_stereo: bool,
    /// First interface input channel (0-based), or none.
    pub from: Option<usize>,
    pub from_stereo: bool,
    pub gain_out: f32,
    pub gain_in: f32,
    pub mix: f32,
    pub invert: bool,
    /// The round trip, frames (0..=[`MAX_LATENCY`]).
    pub latency: usize,
    /// The device's key ([`external::key_of`] its id), for its meters on the page.
    pub key: u32,
}

impl Default for ExternalFxSettings {
    fn default() -> Self {
        Self {
            on: true,
            to: None,
            to_stereo: true,
            from: None,
            from_stereo: true,
            gain_out: 0.0,
            gain_in: 0.0,
            mix: 1.0,
            invert: false,
            latency: 0,
            key: 0,
        }
    }
}

/// A channel number from the page (-1 or anything not a channel: none).
pub(crate) fn channel_of(x: f32) -> Option<usize> {
    (x.is_finite() && x >= 0.0 && x < external::CHANNELS as f32).then_some(x as usize)
}

/// A latency in frames from the page, held to its range.
pub(crate) fn latency_of(x: f32) -> usize {
    if x.is_finite() {
        x.round().clamp(0.0, MAX_LATENCY as f32) as usize
    } else {
        0
    }
}

/// A gain in dB from the page, held to its range.
pub(crate) fn gain_db_of(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(-70.0, GAIN_MAX)
    } else {
        0.0
    }
}

impl ExternalFxSettings {
    pub fn from_floats(v: &[f32]) -> Self {
        let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
        let flag = |i: usize| g(i) != 0.0;
        Self {
            on: flag(0),
            to: channel_of(g(1)),
            to_stereo: flag(2),
            from: channel_of(g(3)),
            from_stereo: flag(4),
            gain_out: gain_db_of(g(5)),
            gain_in: gain_db_of(g(6)),
            mix: if g(7).is_finite() {
                g(7).clamp(0.0, 1.0)
            } else {
                1.0
            },
            invert: flag(8),
            latency: latency_of(g(9)),
            key: external::floats_key(v.get(10..12).unwrap_or(&[])),
        }
    }

    pub fn to_floats(&self) -> [f32; FLOATS] {
        let ch = |c: Option<usize>| c.map_or(-1.0, |c| c as f32);
        let k = external::key_floats(self.key);
        [
            self.on as u8 as f32,
            ch(self.to),
            self.to_stereo as u8 as f32,
            ch(self.from),
            self.from_stereo as u8 as f32,
            self.gain_out,
            self.gain_in,
            self.mix,
            self.invert as u8 as f32,
            self.latency as f32,
            k[0],
            k[1],
        ]
    }
}

/// A ping on its way: when it went out, and what came back since.
pub(crate) struct Ping {
    /// Its number (reported with the result).
    pub number: u32,
    /// The engine frame its first frame went out on (None: it goes with the next block).
    pub start: Option<u64>,
    /// What came back from `start` on (the first input channel), and how much.
    pub heard: Box<[f32]>,
    pub got: usize,
    /// The correlation worked out so far: the next lag, and the best one.
    pub lag: usize,
    pub best: (usize, f32),
}

/// Frames a ping listens for: the longest latency, the sequence and a little more.
pub(crate) const PING_LISTEN: usize = MAX_LATENCY + PING_LEN + 64;
/// Lags of the correlation worked out each block (spread over blocks, so a block costs little).
const LAGS_A_BLOCK: usize = 1024;

impl Ping {
    pub fn new() -> Self {
        Self {
            number: 0,
            start: None,
            heard: vec![0.0; PING_LISTEN].into_boxed_slice(),
            got: 0,
            lag: 0,
            best: (0, 0.0),
        }
    }

    pub fn reset(&mut self, number: u32) {
        self.number = number;
        self.start = None;
        self.got = 0;
        self.lag = 0;
        self.best = (0, 0.0);
    }

    /// Keeps `xs` (heard on frames from `frame`) where they fall after the start.
    pub fn listen(&mut self, frame: u64, xs: &[f32]) {
        let Some(start) = self.start else { return };
        for (i, &x) in xs.iter().enumerate() {
            let at = (frame + i as u64).wrapping_sub(start) as usize;
            if at < PING_LISTEN {
                self.heard[at] = x;
                self.got = self.got.max(at + 1);
            }
        }
    }

    /// Works on the correlation once everything is heard; the round trip (or
    /// [`external::PING_FAILED`]) when done.
    pub fn work(&mut self, ping: &[f32; PING_LEN]) -> Option<i32> {
        if self.got < PING_LISTEN {
            return None;
        }
        let end = (self.lag + LAGS_A_BLOCK).min(MAX_LATENCY + 1);
        self.best = external::best_lag(&self.heard, ping, self.lag..end, self.best);
        self.lag = end;
        (end > MAX_LATENCY).then(|| {
            if external::heard_back(self.best.1) {
                self.best.0 as i32
            } else {
                external::PING_FAILED
            }
        })
    }
}

/// The dry sound held back by the latency: a ring of [`LINE`] frames each side.
pub(crate) struct Line {
    buf: [Box<[f32]>; 2],
    at: usize,
}

impl Line {
    pub fn new() -> Self {
        Self {
            buf: [
                vec![0.0; LINE].into_boxed_slice(),
                vec![0.0; LINE].into_boxed_slice(),
            ],
            at: 0,
        }
    }

    /// Puts frame `x` in and gives back the one `delay` frames ago (each side).
    #[inline]
    pub fn step(&mut self, l: f32, r: f32, delay: usize) -> (f32, f32) {
        let mask = LINE - 1;
        self.buf[0][self.at] = l;
        self.buf[1][self.at] = r;
        let j = self.at.wrapping_sub(delay) & mask;
        let out = (self.buf[0][j], self.buf[1][j]);
        self.at = (self.at + 1) & mask;
        out
    }
}

pub struct ExternalFx {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ExternalFxSettings,
    line: Line,
    /// The send and the return for a block.
    send: [Box<[f32]>; 2],
    back: [Box<[f32]>; 2],
    ping_table: [f32; PING_LEN],
    ping: Ping,
    /// The last ping number seen on its meter (a new one starts a ping).
    asked: u32,
    meter: Option<&'static Meter>,
    meter_key: u32,
}

impl ExternalFx {
    pub fn new(m: &MakeCtx) -> Self {
        let n = m.max_block.max(1);
        let buf = || vec![0.0f32; n].into_boxed_slice();
        Self {
            fs: m.sample_rate,
            s: ExternalFxSettings::default(),
            line: Line::new(),
            send: [buf(), buf()],
            back: [buf(), buf()],
            ping_table: external::ping_table(),
            ping: Ping::new(),
            asked: 0,
            meter: None,
            meter_key: 0,
        }
    }

    /// One stretch of at most the block size it was made for.
    fn run(&mut self, left: &mut [f32], right: &mut [f32], io: external::Io) {
        let n = left.len().min(right.len());
        let s = self.s;
        let late = s.latency;
        let bus = io.bus().filter(|_| s.on);
        let Some(bus) = bus else {
            // Through, held back by the latency (delay compensation counts on it).
            for i in 0..n {
                let (l, r) = self.line.step(left[i], right[i], late);
                left[i] = l;
                right[i] = r;
            }
            return;
        };
        if self.meter_key != s.key {
            self.meter_key = s.key;
            self.meter = bus.meter(s.key, io.frame);
            // A ping asked before this device met its meter is not its own (another engine's
            // device of the same key, a real-time render's or the live one's): never re-run it.
            self.asked = self.meter.map_or(self.asked, |m| m.wanted());
        }
        // A new ping the page asked for goes out with this block.
        if let Some(m) = self.meter {
            let want = m.wanted();
            if want != self.asked {
                self.asked = want;
                if want != 0 {
                    self.ping.reset(want);
                    self.ping.start = Some(io.frame);
                }
            }
        }
        // Once out, a ping runs to its end (settings sent meanwhile without it don't stop it).
        let pinging = self.ping.start.is_some();
        // What goes out.
        let (sl, sr) = self.send.split_at_mut(1);
        let (sl, sr) = (&mut sl[0][..n], &mut sr[0][..n]);
        let g_out = external::db_gain(s.gain_out);
        if pinging {
            let start = self.ping.start.unwrap_or(io.frame);
            for (i, x) in sl.iter_mut().enumerate() {
                let k = (io.frame + i as u64).wrapping_sub(start) as usize;
                *x = self.ping_table.get(k).copied().unwrap_or(0.0);
            }
            sr.copy_from_slice(sl);
        } else {
            for i in 0..n {
                sl[i] = left[i] * g_out;
                sr[i] = right[i] * g_out;
            }
        }
        let mut out_peak = 0.0f32;
        if let Some(to) = s.to {
            if s.to_stereo {
                io.write(to, sl);
                io.write(to + 1, sr);
            } else {
                for i in 0..n {
                    sl[i] = 0.5 * (sl[i] + sr[i]);
                }
                io.write(to, sl);
            }
            out_peak = sl.iter().chain(sr.iter()).fold(0.0, |m, x| m.max(x.abs()));
        }
        // What comes back.
        let (bl, br) = self.back.split_at_mut(1);
        let (bl, br) = (&mut bl[0][..n], &mut br[0][..n]);
        match s.from {
            Some(from) => {
                io.read(from, bl);
                if s.from_stereo {
                    io.read(from + 1, br);
                } else {
                    br.copy_from_slice(bl);
                }
            }
            None => {
                bl.fill(0.0);
                br.fill(0.0);
            }
        }
        if pinging {
            self.ping.listen(io.frame, bl);
            if let Some(result) = self.ping.work(&self.ping_table) {
                if let Some(m) = self.meter {
                    m.pinged(self.ping.number, result);
                }
                self.ping.start = None;
            }
        }
        let g_in = external::db_gain(s.gain_in) * if s.invert { -1.0 } else { 1.0 };
        // While a ping is out, its echo is not played.
        let wet = if pinging { 0.0 } else { s.mix };
        let dry = 1.0 - s.mix;
        let mut in_peak = 0.0f32;
        for i in 0..n {
            let (dl, dr) = self.line.step(left[i], right[i], late);
            let (rl, rr) = (bl[i] * g_in, br[i] * g_in);
            in_peak = in_peak.max(rl.abs()).max(rr.abs());
            left[i] = dl * dry + rl * wet;
            right[i] = dr * dry + rr * wet;
        }
        if let Some(m) = self.meter {
            m.peaks(io.frame, out_peak, in_peak);
        }
    }
}

impl Unit for ExternalFx {
    fn set(&mut self, v: &[f32]) {
        self.s = ExternalFxSettings::from_floats(v);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], ctx: &Ctx) {
        let max = self.send[0].len();
        let n = left.len().min(right.len());
        let mut at = 0;
        while at < n {
            let len = (n - at).min(max);
            self.run(
                &mut left[at..at + len],
                &mut right[at..at + len],
                ctx.io.later(at),
            );
            at += len;
        }
    }
    fn latency(&self) -> usize {
        if self.s.on {
            self.s.latency
        } else {
            0
        }
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        // The hardware may ring (a spring, a tape echo): heard back for 5 s after the sound.
        if self.s.on {
            self.s.latency as u64 + 5 * self.fs as u64
        } else {
            0
        }
    }
    fn live_only(&self) -> bool {
        self.s.on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make() -> ExternalFx {
        ExternalFx::new(&MakeCtx {
            max_block: 128,
            lookahead: false,
            sample_rate: crate::SAMPLE_RATE as f32,
        })
    }

    #[test]
    fn settings_round_trip_and_hold_their_ranges() {
        let s = ExternalFxSettings {
            on: true,
            to: Some(2),
            to_stereo: false,
            from: Some(4),
            from_stereo: true,
            gain_out: -6.0,
            gain_in: 3.0,
            mix: 0.75,
            invert: true,
            latency: 1234,
            key: external::key_of("fx-1"),
        };
        assert_eq!(ExternalFxSettings::from_floats(&s.to_floats()), s);
        let wild = ExternalFxSettings::from_floats(&[
            1.0,
            -1.0,
            1.0,
            999.0,
            0.0,
            f32::NAN,
            90.0,
            2.0,
            0.0,
            1e9,
        ]);
        assert_eq!(wild.to, None);
        assert_eq!(wild.from, None);
        assert_eq!(wild.gain_out, 0.0);
        assert_eq!(wild.gain_in, GAIN_MAX);
        assert_eq!(wild.mix, 1.0);
        assert_eq!(wild.latency, MAX_LATENCY);
        assert_eq!(wild.key, 0);
    }

    #[test]
    fn off_an_interface_it_passes_through_late_by_its_latency() {
        let mut u = make();
        let s = ExternalFxSettings {
            to: Some(2),
            from: Some(2),
            latency: 100,
            ..Default::default()
        };
        u.set(&s.to_floats());
        assert_eq!(Unit::latency(&u), 100);
        assert!(u.live_only());
        let ctx = Ctx {
            clock: crate::effects::Clock::STOPPED,
            keys: [None; crate::chain::SIDECHAINS],
            lookahead: false,
            cpu: None,
            io: external::Io::NONE,
            sample_rate: crate::SAMPLE_RATE as f32,
        };
        let mut l = vec![0.0f32; 300];
        let mut r = vec![0.0f32; 300];
        l[10] = 1.0;
        r[10] = -1.0;
        u.process(&mut l, &mut r, &ctx);
        assert_eq!(l[110], 1.0);
        assert_eq!(r[110], -1.0);
        assert_eq!(l.iter().filter(|x| **x != 0.0).count(), 1);
        // Off: no latency, no live.
        u.set(&ExternalFxSettings { on: false, ..s }.to_floats());
        assert_eq!(Unit::latency(&u), 0);
        assert!(!u.live_only());
    }

    #[test]
    fn a_ping_finds_its_echo_spread_over_blocks() {
        let table = external::ping_table();
        let mut p = Ping::new();
        p.reset(3);
        p.start = Some(1000);
        let delay = 777;
        let mut frame = 1000u64;
        let mut done = None;
        while done.is_none() {
            let block: Vec<f32> = (0..128)
                .map(|i| {
                    let k = (frame + i as u64 - 1000) as usize;
                    k.checked_sub(delay).map_or(0.0, |j| 0.3 * external::ping_at(j))
                })
                .collect();
            p.listen(frame, &block);
            done = p.work(&table);
            frame += 128;
            assert!(frame < 1000 + 200 * 128, "it finishes");
        }
        assert_eq!(done, Some(delay as i32));
    }
}
