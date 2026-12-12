//! The audio interface's channels for devices, on the desktop app's side: the External Audio
//! Effect and External Instrument (and the CV devices) reach the interface's own inputs and
//! outputs, and MIDI outputs, through [`ripple_engine::external`]'s bus; this module is the
//! other end of that bus.
//!
//! - [`Interface`] runs inside the audio callback ([`crate::audio::OutputCallback`]): before
//!   the engine plays a callback it copies the input channels devices asked for onto the bus
//!   at the callback's engine frames ([`Interface::before`]); after, it adds what devices sent
//!   to each output channel into the callback's outputs ([`Interface::after`]). Nothing
//!   allocates; it is a copy of the channels in use.
//! - [`MidiSender`] is a thread that takes the MIDI messages devices queued (the External
//!   Instrument's notes) and sends each to its port as the frame it is stamped with is heard:
//!   the audio clock ([`crate::audio::AudioClock`]) gives the moment a callback's frames start,
//!   plus the output latency. So a hardware synth hears its note when Ripple's own sound of that
//!   frame comes out, and what it plays back arrives the measured round trip later.
//! - [`status`] is what the page shows: the interface's channel counts and each device's
//!   meters and last ping ([`ripple_engine::external::Bus::meters`]).
//!
//! # The API for devices (W3's CV devices and any other)
//!
//! A device in `ripple-engine` uses [`ripple_engine::external::Io`] from its block's context
//! ([`ripple_engine::chain::Ctx::io`]): `io.write(channel, &block)` adds a block to an output
//! channel (0-based; a pair is two channels, `2k` and `2k + 1`), `io.read(channel, &mut block)`
//! reads an input channel, `io.midi(offset, port, bytes, len)` queues MIDI. Nothing in this
//! crate needs to change for a new device: whatever channels devices write or read are routed
//! here. In a test, [`Interface`] can be driven directly (see `tests/sim_external.rs`), or the
//! simulated interface ([`crate::sim::Loopback`]) runs the real callback with cables from
//! outputs to inputs.

use crate::audio::{self, Shared};
use crate::midi::MidiOutputs;
use ripple_engine::external::{self, Bus, MidiOut};
use ripple_engine::SAMPLE_RATE;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The callback's end of the bus. Made with the callback (control side); dropping it closes
/// the bus, and devices pass their sound through until an interface opens again.
pub struct Interface {
    bus: &'static Bus,
    opened: u64,
}

impl Interface {
    /// The bus opened for an interface with these channels (the rings start clean).
    pub fn open(in_channels: usize, out_channels: usize) -> Self {
        let bus = external::open();
        let opened = bus.attach(in_channels, out_channels);
        Self { bus, opened }
    }

    pub fn bus(&self) -> &'static Bus {
        self.bus
    }

    /// Before the engine plays a callback of `frames` from engine frame `frame`: the input
    /// channels devices want, from the callback's planar input (`channels` channels of
    /// `frames`). Real-time safe.
    pub fn before(&self, frame: u64, planar: &[f32], channels: usize, frames: usize) {
        let mut wanted = self.bus.wanted();
        while wanted != 0 {
            let c = wanted.trailing_zeros() as usize;
            wanted &= wanted - 1;
            if c >= channels {
                break;
            }
            if let Some(xs) = planar.get(c * frames..(c + 1) * frames) {
                self.bus.put_input(frame, c, xs);
            }
        }
        self.bus.input_until(frame + frames as u64);
        // A real-time render plays the same frames now: its devices hear these inputs, and
        // what they send goes out with this callback ([`render_step`]).
        render_step(self.opened, frame, frames);
    }

    /// After the engine played the callback: what devices sent, added to each output channel
    /// (`out(c)` gives channel `c`'s buffer for the callback, `None` past the interface's).
    /// Real-time safe.
    pub fn after<'a>(
        &self,
        frame: u64,
        frames: usize,
        mut out: impl FnMut(usize) -> Option<&'a mut [f32]>,
    ) {
        let mut sent = self.bus.sent();
        while sent != 0 {
            let c = sent.trailing_zeros() as usize;
            sent &= sent - 1;
            if let Some(buf) = out(c) {
                let n = frames.min(buf.len());
                self.bus.take_output(frame, c, &mut buf[..n]);
            }
        }
    }
}

impl Drop for Interface {
    fn drop(&mut self) {
        // A render this interface played can go no further: its callbacks are over.
        if SLOT.owner.load(Ordering::Acquire) == self.opened {
            let _ = SLOT.state.compare_exchange(
                PLAYING,
                ABANDONED,
                Ordering::AcqRel,
                Ordering::Relaxed,
            );
        }
        self.bus.detach(self.opened);
    }
}

// ---- Real-time renders: a second engine played in step with the interface ----
//
// An export or freeze whose song holds a device that hears the interface (an External device,
// CV In) can't be rendered offline: the hardware's sound exists only as the interface plays.
// So its engine ([`crate::export::render_realtime`]) is handed to the audio callback here, and
// each callback, once the inputs are in and before the live engine plays, it plays the same
// frames on the same engine clock: its External devices send out with the callback's outputs
// and hear the callback's inputs, as the live song's do. The hand-off is one slot of atomics:
// the callback never allocates, frees, locks or waits for it, and the job goes back to the
// control side (which frees it) when it finishes, is cancelled or its interface closes.

/// A render the callback plays ([`begin_render`]). Its [`Played::play`] runs on the audio
/// thread: real-time safe, like the engine's own blocks.
pub trait Played: Send {
    /// Plays `frames` frames from engine frame `frame` (the live engine's clock for this
    /// callback). True once it has finished (or was cancelled): it is then handed back.
    fn play(&mut self, frame: u64, frames: usize) -> bool;
    /// The job as itself, once it is back on the control side.
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any + Send>;
}

const IDLE: u8 = 0;
const READY: u8 = 1;
const CLAIMING: u8 = 2;
const PLAYING: u8 = 3;
const DONE: u8 = 4;
const ABANDONED: u8 = 5;

struct Slot {
    job: AtomicPtr<Box<dyn Played>>,
    state: AtomicU8,
    /// The interface playing it ([`Interface`]'s number from [`Bus::attach`]).
    owner: AtomicU64,
}

static SLOT: Slot = Slot {
    job: AtomicPtr::new(std::ptr::null_mut()),
    state: AtomicU8::new(IDLE),
    owner: AtomicU64::new(0),
};

/// The callback's turn (from [`Interface::before`]): a waiting render is taken by the first
/// interface to see it, and played by that one only.
fn render_step(opened: u64, frame: u64, frames: usize) {
    match SLOT.state.load(Ordering::Acquire) {
        READY => {
            if SLOT
                .state
                .compare_exchange(READY, CLAIMING, Ordering::AcqRel, Ordering::Relaxed)
                .is_err()
            {
                return;
            }
            SLOT.owner.store(opened, Ordering::Release);
            SLOT.state.store(PLAYING, Ordering::Release);
        }
        PLAYING if SLOT.owner.load(Ordering::Acquire) == opened => {}
        _ => return,
    }
    let job = SLOT.job.load(Ordering::Acquire);
    // SAFETY: while the slot is PLAYING and this interface owns it, nothing else touches the
    // job: the control side takes it back only once it is DONE or ABANDONED.
    if !job.is_null() && unsafe { (*job).play(frame, frames) } {
        SLOT.state.store(DONE, Ordering::Release);
    }
}

/// How a render handed to the callback ended ([`Rendering::poll`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It played to its end (or saw its cancel and stopped).
    Finished,
    /// Its interface closed before it finished.
    Closed,
}

/// Why [`begin_render`] gave the job back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    /// No interface is open to play it.
    NoInterface,
    /// Another render is playing.
    Rendering,
}

/// A render handed to the callback: [`Rendering::poll`] until it comes back.
pub struct Rendering {
    _one: (),
}

/// Hands `job` to the audio callback (control side). Refused while no interface is open or
/// another render plays; the job comes back with the reason.
pub fn begin_render(job: Box<dyn Played>) -> Result<Rendering, (Box<dyn Played>, Busy)> {
    // One left behind (its interface closed while nobody waited for it) is freed here.
    if matches!(SLOT.state.load(Ordering::Acquire), DONE | ABANDONED) {
        drop(take_back());
    }
    if !external::bus().is_some_and(Bus::attached) {
        return Err((job, Busy::NoInterface));
    }
    if SLOT
        .state
        .compare_exchange(IDLE, CLAIMING, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return Err((job, Busy::Rendering));
    }
    SLOT.job
        .store(Box::into_raw(Box::new(job)), Ordering::Release);
    SLOT.owner.store(0, Ordering::Release);
    SLOT.state.store(READY, Ordering::Release);
    Ok(Rendering { _one: () })
}

/// The job, once the callback has let go of it (DONE or ABANDONED), the slot made idle.
fn take_back() -> Option<Box<dyn Played>> {
    let p = SLOT.job.swap(std::ptr::null_mut(), Ordering::AcqRel);
    SLOT.state.store(IDLE, Ordering::Release);
    // SAFETY: `p` came from Box::into_raw in begin_render, and the callback no longer uses it.
    (!p.is_null()).then(|| *unsafe { Box::from_raw(p) })
}

impl Rendering {
    /// The job back, and how it ended, once the callback has let go of it.
    pub fn poll(&self) -> Option<(Box<dyn Played>, Ended)> {
        let ended = match SLOT.state.load(Ordering::Acquire) {
            DONE => Ended::Finished,
            ABANDONED => Ended::Closed,
            _ => return None,
        };
        take_back().map(|j| (j, ended))
    }

    /// Takes the job back before any callback started it (no interface is playing): None
    /// once one has.
    pub fn withdraw(&self) -> Option<Box<dyn Played>> {
        SLOT.state
            .compare_exchange(READY, CLAIMING, Ordering::AcqRel, Ordering::Relaxed)
            .ok()
            .and_then(|_| take_back())
    }

    /// Whether a callback has started playing it.
    pub fn started(&self) -> bool {
        SLOT.state.load(Ordering::Acquire) != READY
    }
}

/// Where the External Instrument's MIDI goes: an output by name.
pub trait PortOut: Send {
    /// Sends one message to the output whose [`external::port_key`] is `port`; false if there
    /// is none.
    fn send_key(&mut self, port: u32, msg: &[u8]) -> bool;
}

impl PortOut for MidiOutputs {
    fn send_key(&mut self, port: u32, msg: &[u8]) -> bool {
        let Some(name) = self
            .names()
            .iter()
            .find(|n| external::port_key(n) == port)
            .cloned()
        else {
            return false;
        };
        self.send_to(&name, msg)
    }
}

/// When a message stamped with engine frame `frame` is to be sent (ns on [`audio::now_ns`]'s
/// clock): when that frame is heard, by the last callback's clock point and the output
/// latency. A frame before the point is due at once (the point's time).
pub fn due_ns(frame: u64, point: &audio::ClockPoint, out_latency_ns: u64) -> u64 {
    let ahead = frame as i64 - point.frame as i64;
    let ns = ahead as f64 * 1e9 / SAMPLE_RATE as f64;
    (point.ns as f64 + ns + out_latency_ns as f64).max(point.ns as f64) as u64
}

/// The thread that sends the devices' MIDI on time (see the module's docs).
pub struct MidiSender {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MidiSender {
    /// Sends the bus's MIDI to `out` until dropped.
    pub fn start(shared: Arc<Shared>, out: Arc<Mutex<dyn PortOut>>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::Builder::new()
            .name("external midi".into())
            .spawn(move || run(shared, out, s))
            .ok();
        Self { stop, thread }
    }
}

impl Drop for MidiSender {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(shared: Arc<Shared>, out: Arc<Mutex<dyn PortOut>>, stop: Arc<AtomicBool>) {
    let mut waiting: Vec<(u64, MidiOut)> = Vec::with_capacity(external::MIDI_QUEUE);
    while !stop.load(Ordering::Relaxed) {
        if let Some(bus) = external::bus() {
            let late = shared.out_latency_ns.load(Ordering::Relaxed);
            let point = shared.clock.read();
            while let Some(m) = bus.pop_midi() {
                let due = point.map_or(0, |p| due_ns(m.frame, &p, late));
                waiting.push((due, m));
            }
            if !waiting.is_empty() {
                // In time order; one stamp keeps the order they came in (a stable sort).
                waiting.sort_by_key(|w| w.0);
                let now = audio::now_ns();
                let n = waiting.iter().take_while(|w| w.0 <= now).count();
                if n > 0 {
                    if let Ok(mut o) = out.lock() {
                        for (_, m) in waiting.drain(..n) {
                            o.send_key(m.port, m.bytes());
                        }
                    }
                }
            }
        }
        // The next message's time, or a millisecond.
        let now = audio::now_ns();
        let wait = waiting
            .first()
            .map_or(1_000_000, |w| w.0.saturating_sub(now).min(1_000_000));
        std::thread::sleep(Duration::from_nanos(wait.max(100_000)));
    }
}

/// For the page's status: the interface's channels, and each External device's meters and
/// last ping (by its key, [`external::key_of`] its id). Null before an interface opened.
pub fn status() -> Value {
    let Some(bus) = external::bus() else {
        return Value::Null;
    };
    let meters: Vec<Value> = bus
        .meters()
        .map(|m| {
            json!({
                "key": m.key,
                "out": (m.out_peak * 1000.0).round() / 1000.0,
                "in": (m.in_peak * 1000.0).round() / 1000.0,
                "ping": m.ping,
                "result": m.result,
            })
        })
        .collect();
    json!({
        "open": bus.attached(),
        "ins": bus.in_channels.load(Ordering::Relaxed),
        "outs": bus.out_channels.load(Ordering::Relaxed),
        "meters": meters,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_is_due_when_its_frame_is_heard() {
        let p = audio::ClockPoint {
            frame: 48_000,
            ns: 1_000_000_000,
            block: 128,
            position: 0,
            rolling: true,
        };
        // 480 frames on: 10 ms after the point, plus 5 ms of output latency.
        assert_eq!(due_ns(48_480, &p, 5_000_000), 1_015_000_000);
        // A frame already past goes at once.
        assert_eq!(due_ns(47_000, &p, 0), 1_000_000_000);
    }
}
