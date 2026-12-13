//! The audio interface's own channels, for devices: what the External Audio Effect sends out
//! and hears back, what the External Instrument plays over MIDI, and what the CV devices write
//! as DC to an output pair. The engine does no I/O; this is the meeting point between the
//! devices on the audio thread and the desktop app's audio callback
//! (`ripple_native::external`), which copies the interface's inputs in before each callback and
//! adds what the devices sent to its outputs after.
//!
//! # For a device (the API the External and CV devices use)
//!
//! Each block a device runs, [`crate::Ctx::io`] (an instrument: [`crate::Instrument::block`])
//! says where that block falls on the interface's clock: [`Io::frame`] is the engine frame
//! of its first sample, and [`Io::on`] whether this engine plays on an interface at all
//! (false in the browser, in offline renders, exports and tests without one). Then:
//!
//! - [`Io::write`]`(channel, samples)` **adds** a block to an output channel (0-based: 0 and 1
//!   are outputs 1/2, 2 and 3 are 3/4, ...), on the frames of the block. A CV device writing
//!   DC to a pair calls it twice with a block of its value. Several devices on one channel sum.
//!   What it writes is heard on the very callback whose frames they are, beside the mix.
//! - [`Io::read`]`(channel, out)` fills `out` with what the interface's input channel heard on
//!   the block's frames (false and silence until the input has arrived: the first block a
//!   device asks for a channel, or with no interface).
//! - [`Io::midi`]`(offset, port, bytes)` queues a MIDI message to the output port whose name
//!   hashes to `port` ([`port_key`]), to be sent as the frame `offset` into the block is heard.
//! - [`Bus::meter`] keeps a device's peaks and a ping's result where the page can read them, by
//!   a key of the device's id ([`key_of`]).
//!
//! A device that **reads** inputs must run inside the callback, never a block ahead
//! (the engine's `ahead`): its [`crate::Unit::live_only`] (or
//! [`crate::Instrument::live_only`]) says so. One that only writes may run ahead:
//! its frames are simply the next callback's, and they are kept until that callback takes them.
//!
//! # Real time
//!
//! The bus is made once, on the control side, when an interface first opens ([`open`]); in the
//! browser it is never made and every call above is a no-op. Its rings are atomics indexed by
//! engine frame (mod [`RING`]), so the audio thread, the workers rendering tracks side by side
//! and the callback share them without a lock, and nothing allocates.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;

/// Frames each channel's ring holds: far more than two of the largest callbacks.
pub const RING: usize = 1 << 14;
const MASK: u64 = RING as u64 - 1;
/// The interface channels devices can reach, each way.
pub const CHANNELS: usize = 32;
/// MIDI messages waiting to be sent at once.
pub const MIDI_QUEUE: usize = 1024;
/// Devices whose meters and pings the page can read at once.
pub const METERS: usize = 64;
/// A ping's or a device's latency can be up to this many frames (200 ms at 48 kHz).
pub const MAX_LATENCY: usize = 9600;

/// Where a block falls on the audio interface's clock (see the module's docs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Io {
    /// The engine frame of the block's first sample (the engine's running clock, not the
    /// timeline: it never jumps with the transport).
    pub frame: u64,
    /// Whether the engine plays on an audio interface (the desktop app's callback).
    pub on: bool,
}

impl Io {
    /// No interface: devices pass their sound through (the browser, offline renders).
    pub const NONE: Io = Io {
        frame: 0,
        on: false,
    };

    /// A block at engine frame `frame`, `on` an interface or not.
    pub const fn at(frame: u64, on: bool) -> Io {
        Io { frame, on }
    }

    /// The same, `offset` frames later (a stretch of the block).
    pub const fn later(self, offset: usize) -> Io {
        Io {
            frame: self.frame + offset as u64,
            on: self.on,
        }
    }

    /// The bus, while this block plays on an interface that is open.
    #[inline]
    pub fn bus(&self) -> Option<&'static Bus> {
        if self.on {
            bus().filter(|b| b.attached.load(Ordering::Relaxed))
        } else {
            None
        }
    }

    /// Adds `xs` to output channel `channel` on this block's frames. False with no interface
    /// (or a channel past the interface's).
    #[inline]
    pub fn write(&self, channel: usize, xs: &[f32]) -> bool {
        self.bus().is_some_and(|b| b.write(self.frame, channel, xs))
    }

    /// What input channel `channel` heard on this block's frames; false (and silence) while it
    /// hasn't arrived.
    #[inline]
    pub fn read(&self, channel: usize, out: &mut [f32]) -> bool {
        match self.bus() {
            Some(b) => b.read(self.frame, channel, out),
            None => {
                out.fill(0.0);
                false
            }
        }
    }

    /// Queues a MIDI message (`bytes[..len]`, len 1..=3) for the port with key `port`, heard
    /// `offset` frames into the block. False if there is no interface or the queue is full.
    #[inline]
    pub fn midi(&self, offset: usize, port: u32, bytes: [u8; 3], len: u8) -> bool {
        self.bus().is_some_and(|b| {
            b.push_midi(MidiOut {
                frame: self.frame + offset as u64,
                port,
                bytes,
                len,
            })
        })
    }

    /// The interface's input and output channel counts (0, 0 with none).
    pub fn channels(&self) -> (usize, usize) {
        self.bus().map_or((0, 0), |b| {
            (
                b.in_channels.load(Ordering::Relaxed) as usize,
                b.out_channels.load(Ordering::Relaxed) as usize,
            )
        })
    }
}

/// A MIDI message for an output port, stamped with the engine frame it is to be heard on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiOut {
    pub frame: u64,
    /// The port's key ([`port_key`] of its name).
    pub port: u32,
    pub bytes: [u8; 3],
    pub len: u8,
}

impl MidiOut {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..(self.len as usize).clamp(1, 3)]
    }
}

struct MidiSlot {
    /// 0: empty; otherwise the frame + 1 (written last, so a reader that sees it sees the rest).
    stamp: AtomicU64,
    port: AtomicU32,
    msg: AtomicU32,
}

/// One device's meters and its last ping, for the page (keyed by [`key_of`] its id).
pub struct Meter {
    key: AtomicU32,
    /// The engine frame it was last written on (a slot unseen for 10 s may be taken over).
    seen: AtomicU64,
    /// The peaks of what it sent and heard back (f32 bits, held with a slow fall).
    pub out_peak: AtomicU32,
    pub in_peak: AtomicU32,
    /// The number of the last ping it finished, and its result: frames of round trip, or
    /// [`PING_FAILED`].
    pub ping: AtomicU32,
    pub result: AtomicI32,
    /// The ping the page asked for last ([`Bus::ask_ping`]): a device starts one when it sees a
    /// new number here.
    pub want: AtomicU32,
}

/// A ping that heard nothing back.
pub const PING_FAILED: i32 = -1;

/// What a meter shows, as [`Bus::meters`] lists them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeterRead {
    pub key: u32,
    pub out_peak: f32,
    pub in_peak: f32,
    pub ping: u32,
    pub result: i32,
}

impl Meter {
    /// A block's peaks: each held, falling 1.5 dB a block of 128 frames-ish below a new peak.
    pub fn peaks(&self, frame: u64, out: f32, inp: f32) {
        self.seen.store(frame, Ordering::Relaxed);
        for (cell, x) in [(&self.out_peak, out), (&self.in_peak, inp)] {
            let was = f32::from_bits(cell.load(Ordering::Relaxed));
            cell.store(fall(was, x).to_bits(), Ordering::Relaxed);
        }
    }

    /// The ping asked for last (0: none yet).
    pub fn wanted(&self) -> u32 {
        self.want.load(Ordering::Acquire)
    }

    /// A ping numbered `ping` finished with `result`.
    pub fn pinged(&self, ping: u32, result: i32) {
        self.result.store(result, Ordering::Relaxed);
        self.ping.store(ping, Ordering::Release);
    }

    /// The last ping finished, if any: (its number, its result).
    pub fn last_ping(&self) -> (u32, i32) {
        let p = self.ping.load(Ordering::Acquire);
        (p, self.result.load(Ordering::Relaxed))
    }
}

/// A held peak meter's next value: the new peak, or the held one falling.
pub fn fall(held: f32, peak: f32) -> f32 {
    let held = if held.is_finite() { held } else { 0.0 };
    let peak = if peak.is_finite() { peak.abs() } else { 0.0 };
    peak.max(held * 0.84)
}

/// The meeting point (see the module's docs). One per process, made by [`open`].
pub struct Bus {
    out: Box<[AtomicU32]>,
    inp: Box<[AtomicU32]>,
    /// Output channels a device has written (bit per channel), input channels one has read.
    sent: AtomicU64,
    wanted: AtomicU64,
    pub in_channels: AtomicU32,
    pub out_channels: AtomicU32,
    attached: AtomicBool,
    /// Counts the times an interface opened it (a closing one only closes its own).
    opened: AtomicU64,
    /// Input has been put in for the frames before this one.
    in_until: AtomicU64,
    midi: Box<[MidiSlot]>,
    midi_w: AtomicUsize,
    midi_r: AtomicUsize,
    /// MIDI messages dropped because the queue was full.
    pub midi_dropped: AtomicU64,
    meters: Box<[Meter]>,
}

static BUS: OnceLock<Bus> = OnceLock::new();

/// The bus, once an interface has opened it.
#[inline]
pub fn bus() -> Option<&'static Bus> {
    BUS.get()
}

/// The bus, made the first time (control side: allocates once, about 4 MB).
pub fn open() -> &'static Bus {
    BUS.get_or_init(Bus::new)
}

fn zeros(n: usize) -> Box<[AtomicU32]> {
    (0..n).map(|_| AtomicU32::new(0)).collect()
}

/// Adds `x` to an f32 held as bits (a compare-and-swap loop: lock-free).
#[inline]
fn add_f32(cell: &AtomicU32, x: f32) {
    let mut cur = cell.load(Ordering::Relaxed);
    loop {
        let new = (f32::from_bits(cur) + x).to_bits();
        match cell.compare_exchange_weak(cur, new, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return,
            Err(c) => cur = c,
        }
    }
}

impl Bus {
    fn new() -> Self {
        Self {
            out: zeros(CHANNELS * RING),
            inp: zeros(CHANNELS * RING),
            sent: AtomicU64::new(0),
            wanted: AtomicU64::new(0),
            in_channels: AtomicU32::new(0),
            out_channels: AtomicU32::new(0),
            attached: AtomicBool::new(false),
            opened: AtomicU64::new(0),
            in_until: AtomicU64::new(0),
            midi: (0..MIDI_QUEUE)
                .map(|_| MidiSlot {
                    stamp: AtomicU64::new(0),
                    port: AtomicU32::new(0),
                    msg: AtomicU32::new(0),
                })
                .collect(),
            midi_w: AtomicUsize::new(0),
            midi_r: AtomicUsize::new(0),
            midi_dropped: AtomicU64::new(0),
            meters: (0..METERS)
                .map(|_| Meter {
                    key: AtomicU32::new(0),
                    seen: AtomicU64::new(0),
                    out_peak: AtomicU32::new(0),
                    in_peak: AtomicU32::new(0),
                    ping: AtomicU32::new(0),
                    result: AtomicI32::new(0),
                    want: AtomicU32::new(0),
                })
                .collect(),
        }
    }

    // ---- The interface's side (ripple_native::external) ----

    /// An interface with these channels opened: the rings start clean. Returns its number,
    /// for [`Bus::detach`].
    pub fn attach(&self, in_channels: usize, out_channels: usize) -> u64 {
        self.attached.store(false, Ordering::Relaxed);
        for c in self.out.iter().chain(self.inp.iter()) {
            c.store(0, Ordering::Relaxed);
        }
        self.in_until.store(0, Ordering::Relaxed);
        self.in_channels
            .store(in_channels.min(CHANNELS) as u32, Ordering::Relaxed);
        self.out_channels
            .store(out_channels.min(CHANNELS) as u32, Ordering::Relaxed);
        self.attached.store(true, Ordering::Release);
        self.opened.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// The interface `opened` (what [`Bus::attach`] returned) closed: devices pass their sound
    /// through until one opens again. One opened since stays open.
    pub fn detach(&self, opened: u64) {
        if self.opened.load(Ordering::Acquire) == opened {
            self.attached.store(false, Ordering::Release);
        }
    }

    pub fn attached(&self) -> bool {
        self.attached.load(Ordering::Acquire)
    }

    /// Input channels some device has asked for (bit per channel).
    pub fn wanted(&self) -> u64 {
        self.wanted.load(Ordering::Relaxed)
    }

    /// Output channels some device has written to (bit per channel).
    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// The callback's input for channel `channel` from engine frame `frame` (before the engine
    /// plays the callback).
    pub fn put_input(&self, frame: u64, channel: usize, xs: &[f32]) {
        if channel >= CHANNELS {
            return;
        }
        let base = channel * RING;
        for (i, x) in xs.iter().enumerate() {
            let at = ((frame + i as u64) & MASK) as usize;
            self.inp[base + at].store(x.to_bits(), Ordering::Relaxed);
        }
    }

    /// Input is in for every frame before `frame` (after [`Bus::put_input`] for a callback).
    pub fn input_until(&self, frame: u64) {
        self.in_until.store(frame, Ordering::Release);
    }

    /// Adds what devices sent to output channel `channel` on frames `frame..` to `out`, and
    /// clears it (after the engine has played the callback).
    pub fn take_output(&self, frame: u64, channel: usize, out: &mut [f32]) {
        if channel >= CHANNELS {
            return;
        }
        // A load, and a store only where something was sent: no device writes these frames now
        // (one on the audio thread wrote them before; the workers rendering ahead write later
        // frames, at most a ring of blocks on, far inside [`RING`]), so no add is lost, and a
        // channel once used but silent now costs a read a frame instead of a locked swap.
        let base = channel * RING;
        for (i, o) in out.iter_mut().enumerate() {
            let cell = &self.out[base + ((frame + i as u64) & MASK) as usize];
            let bits = cell.load(Ordering::Relaxed);
            if bits != 0 {
                cell.store(0, Ordering::Relaxed);
            }
            *o += f32::from_bits(bits);
        }
    }

    /// The next MIDI message waiting, oldest first (one reader).
    pub fn pop_midi(&self) -> Option<MidiOut> {
        let r = self.midi_r.load(Ordering::Relaxed);
        let s = &self.midi[r % MIDI_QUEUE];
        let stamp = s.stamp.load(Ordering::Acquire);
        if stamp == 0 {
            return None;
        }
        let port = s.port.load(Ordering::Relaxed);
        let m = s.msg.load(Ordering::Relaxed).to_le_bytes();
        s.stamp.store(0, Ordering::Release);
        self.midi_r.store(r.wrapping_add(1), Ordering::Release);
        Some(MidiOut {
            frame: stamp - 1,
            port,
            bytes: [m[0], m[1], m[2]],
            len: m[3],
        })
    }

    /// Every meter in use: its key, peaks and last ping.
    pub fn meters(&self) -> impl Iterator<Item = MeterRead> + '_ {
        self.meters.iter().filter_map(|m| {
            let key = m.key.load(Ordering::Relaxed);
            (key != 0).then(|| {
                let (ping, result) = m.last_ping();
                MeterRead {
                    key,
                    out_peak: f32::from_bits(m.out_peak.load(Ordering::Relaxed)),
                    in_peak: f32::from_bits(m.in_peak.load(Ordering::Relaxed)),
                    ping,
                    result,
                }
            })
        })
    }

    // ---- The devices' side ----

    /// Adds `xs` to output channel `channel` from engine frame `frame`.
    pub fn write(&self, frame: u64, channel: usize, xs: &[f32]) -> bool {
        if channel >= self.out_channels.load(Ordering::Relaxed) as usize {
            return false;
        }
        let bit = 1u64 << channel;
        if self.sent.load(Ordering::Relaxed) & bit == 0 {
            self.sent.fetch_or(bit, Ordering::Relaxed);
        }
        let base = channel * RING;
        for (i, &x) in xs.iter().enumerate() {
            if x != 0.0 {
                add_f32(&self.out[base + ((frame + i as u64) & MASK) as usize], x);
            }
        }
        true
    }

    /// What input channel `channel` heard from engine frame `frame` (silence and false while
    /// it hasn't come in).
    pub fn read(&self, frame: u64, channel: usize, out: &mut [f32]) -> bool {
        if channel >= self.in_channels.load(Ordering::Relaxed) as usize {
            out.fill(0.0);
            return false;
        }
        let bit = 1u64 << channel;
        if self.wanted.load(Ordering::Relaxed) & bit == 0 {
            self.wanted.fetch_or(bit, Ordering::Relaxed);
        }
        let until = self.in_until.load(Ordering::Acquire);
        let end = frame + out.len() as u64;
        // In, and not yet written over by a later callback's.
        if end > until || until - frame > (RING / 2) as u64 {
            out.fill(0.0);
            return false;
        }
        let base = channel * RING;
        for (i, o) in out.iter_mut().enumerate() {
            let at = ((frame + i as u64) & MASK) as usize;
            *o = f32::from_bits(self.inp[base + at].load(Ordering::Relaxed));
        }
        true
    }

    /// Queues a MIDI message (many writers, one reader; never waits). False when full.
    pub fn push_midi(&self, m: MidiOut) -> bool {
        let mut w = self.midi_w.load(Ordering::Relaxed);
        loop {
            let r = self.midi_r.load(Ordering::Acquire);
            if w.wrapping_sub(r) >= MIDI_QUEUE {
                self.midi_dropped.fetch_add(1, Ordering::Relaxed);
                return false;
            }
            match self.midi_w.compare_exchange_weak(
                w,
                w.wrapping_add(1),
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(now) => w = now,
            }
        }
        let s = &self.midi[w % MIDI_QUEUE];
        s.port.store(m.port, Ordering::Relaxed);
        let [a, b, c] = m.bytes;
        s.msg
            .store(u32::from_le_bytes([a, b, c, m.len]), Ordering::Relaxed);
        s.stamp.store(m.frame + 1, Ordering::Release);
        true
    }

    /// The meter for the device with key `key` (taking a free slot, or one unseen for 10 s;
    /// `None` when all are busy or for key 0). Lock-free: fine on the audio thread.
    pub fn meter(&self, key: u32, frame: u64) -> Option<&Meter> {
        if key == 0 {
            return None;
        }
        if let Some(m) = self
            .meters
            .iter()
            .find(|m| m.key.load(Ordering::Relaxed) == key)
        {
            return Some(m);
        }
        let stale = 10 * crate::STANDARD_RATE as u64;
        for m in self.meters.iter() {
            let k = m.key.load(Ordering::Relaxed);
            let old = frame.saturating_sub(m.seen.load(Ordering::Relaxed)) > stale;
            if (k == 0 || old)
                && m.key
                    .compare_exchange(k, key, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
            {
                m.seen.store(frame, Ordering::Relaxed);
                m.out_peak.store(0, Ordering::Relaxed);
                m.in_peak.store(0, Ordering::Relaxed);
                m.ping.store(0, Ordering::Relaxed);
                m.result.store(0, Ordering::Relaxed);
                m.want.store(0, Ordering::Relaxed);
                return Some(m);
            }
        }
        None
    }

    /// The page asks the device with key `key` for ping number `ping` (control side). False
    /// if no such device has played on the interface yet.
    pub fn ask_ping(&self, key: u32, ping: u32) -> bool {
        match self.find_meter(key) {
            Some(m) => {
                m.want.store(ping, Ordering::Release);
                true
            }
            None => false,
        }
    }

    /// The meter of key `key`, if one holds it (control side, for the page's status).
    pub fn find_meter(&self, key: u32) -> Option<&Meter> {
        self.meters
            .iter()
            .find(|m| key != 0 && m.key.load(Ordering::Relaxed) == key)
    }
}

// ---- Keys: names and ids as numbers a device's settings can carry ----

/// FNV-1a of a string, never 0 (0 means none).
pub fn key_of(s: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h.max(1)
}

/// A MIDI output port's key (its name's [`key_of`]).
pub fn port_key(name: &str) -> u32 {
    key_of(name)
}

/// A key as two numbers of 16 bits (exact in an f32), as the page sends it.
pub fn key_floats(k: u32) -> [f32; 2] {
    [(k >> 16) as f32, (k & 0xffff) as f32]
}

/// The key two numbers of 16 bits give (0 for anything else).
pub fn floats_key(v: &[f32]) -> u32 {
    let half = |x: Option<&f32>| match x {
        Some(&x) if x.is_finite() && (0.0..65536.0).contains(&x) => x as u32,
        _ => 0,
    };
    (half(v.first()) << 16) | half(v.get(1))
}

// ---- The ping: a round trip measured by cross-correlation ----

/// The ping's frames: a maximum-length sequence of 63 (x⁶ + x⁵ + 1), ±[`PING_LEVEL`]. Its
/// autocorrelation is 63 at lag 0 and -1 elsewhere, so its echo stands out by 36 dB even
/// through filters that smear an impulse.
pub const PING_LEN: usize = 63;
pub const PING_LEVEL: f32 = 0.25;

/// The ping's frame `i` (0 past its end).
pub fn ping_at(i: usize) -> f32 {
    if i >= PING_LEN {
        return 0.0;
    }
    // A 6-bit LFSR from state 1: bit i of its output sequence.
    let mut s: u8 = 0b100000;
    let mut bit = 0;
    for _ in 0..=i {
        bit = s & 1;
        let fb = (s ^ (s >> 1)) & 1;
        s = (s >> 1) | (fb << 5);
    }
    if bit == 1 {
        PING_LEVEL
    } else {
        -PING_LEVEL
    }
}

/// The ping's frames, worked out once.
pub fn ping_table() -> [f32; PING_LEN] {
    std::array::from_fn(ping_at)
}

/// The cross-correlation of `heard` with the ping at `lag` (the ping starting at `heard[lag]`).
pub fn correlate(heard: &[f32], ping: &[f32; PING_LEN], lag: usize) -> f32 {
    heard
        .get(lag..lag + PING_LEN)
        .map_or(0.0, |h| h.iter().zip(ping).map(|(a, b)| a * b).sum())
}

/// The lag whose correlation is largest in size among `lags`, with that size: the round trip.
pub fn best_lag(
    heard: &[f32],
    ping: &[f32; PING_LEN],
    lags: std::ops::Range<usize>,
    best: (usize, f32),
) -> (usize, f32) {
    lags.fold(best, |b, lag| {
        let c = correlate(heard, ping, lag).abs();
        if c > b.1 {
            (lag, c)
        } else {
            b
        }
    })
}

/// Whether a correlation peak of `peak` is a real echo: at least a tenth of what a ping
/// heard back at -20 dB would give (anything quieter is noise or nothing cabled).
pub fn heard_back(peak: f32) -> bool {
    peak >= 0.1 * 0.1 * PING_LEN as f32 * PING_LEVEL * PING_LEVEL
}

/// The first frame of `heard` from `from` whose size passes `threshold` (an External
/// Instrument's ping: a note's attack).
pub fn onset(heard: &[f32], from: usize, threshold: f32) -> Option<usize> {
    heard
        .iter()
        .skip(from)
        .position(|x| x.abs() >= threshold)
        .map(|i| i + from)
}

/// Decibels to a gain (-inf below -70 dB).
pub fn db_gain(db: f32) -> f32 {
    if !db.is_finite() || db <= -70.0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ping_is_a_maximum_length_sequence() {
        let p = ping_table();
        let ones = p.iter().filter(|&&x| x > 0.0).count();
        assert_eq!(ones, 32, "an m-sequence of 63 has 32 ones");
        // Periodic autocorrelation: 63 at 0, -1 elsewhere (in units of the level squared).
        let unit = PING_LEVEL * PING_LEVEL;
        for lag in 0..PING_LEN {
            let c: f32 = (0..PING_LEN)
                .map(|i| p[i] * p[(i + lag) % PING_LEN])
                .sum::<f32>()
                / unit;
            let want = if lag == 0 { 63.0 } else { -1.0 };
            assert!((c - want).abs() < 1e-3, "lag {lag}: {c}");
        }
    }

    #[test]
    fn correlation_finds_a_delayed_and_filtered_echo() {
        let p = ping_table();
        let mut heard = vec![0.0f32; 4000];
        let delay = 1234;
        for i in 0..PING_LEN {
            heard[delay + i] = -0.5 * p[i]; // inverted, -6 dB
        }
        // A one-pole low-pass (a converter's smear), and a little noise.
        let mut y = 0.0;
        // The engine's clock::Rng (xorshift, seed 7).
        let mut r = 7u64;
        let mut unit = || {
            r ^= r >> 12;
            r ^= r << 25;
            r ^= r >> 27;
            (r.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
        };
        for h in heard.iter_mut() {
            y += 0.7 * (*h - y);
            *h = y + 0.001 * (unit() as f32 * 2.0 - 1.0);
        }
        let (lag, peak) = best_lag(&heard, &p, 0..3000, (0, 0.0));
        assert!((lag as i64 - delay as i64).abs() <= 1, "{lag}");
        assert!(heard_back(peak));
        let silence = vec![0.0f32; 4000];
        assert!(!heard_back(best_lag(&silence, &p, 0..3000, (0, 0.0)).1));
    }

    #[test]
    fn keys_round_trip_through_floats() {
        for s in ["dev-12", "Moog Sub 37", ""] {
            let k = key_of(s);
            assert_ne!(k, 0);
            assert_eq!(floats_key(&key_floats(k)), k);
        }
        assert_eq!(floats_key(&[f32::NAN, 1.0]), 1);
        // The page's keyOf (core/devices/external-fx.js) gives the same numbers.
        assert_eq!(key_of("Moog"), 1_633_964_939);
        assert_eq!(key_of("externalFx-1"), 2_274_726_398);
        assert_eq!(key_of("Prophet Rev2 – MIDI"), 1_308_929_598);
        assert_eq!(floats_key(&[]), 0);
    }

    #[test]
    fn meters_fall_and_hold() {
        assert_eq!(fall(0.0, 0.5), 0.5);
        assert!((fall(0.5, 0.1) - 0.42).abs() < 1e-6);
        assert_eq!(fall(f32::NAN, -0.3), 0.3);
        assert_eq!(db_gain(0.0), 1.0);
        assert_eq!(db_gain(-80.0), 0.0);
    }
}
