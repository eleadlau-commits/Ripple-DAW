//! Simulated hardware, for tests on a PC or in CI without an audio interface or MIDI gear
//! (the `sim` feature; `tests/sim_*.rs`).
//!
//! [`Loopback`] is a virtual audio interface: a thread paced like a driver's (real time at
//! 48 kHz, 32 to 512 frames a buffer) runs the app's own audio callbacks
//! ([`audio::InputCallback`], [`audio::OutputCallback`], the very code the ASIO driver calls)
//! with input fed from buffers and the output captured. Optionally a loopback cable joins
//! outputs 1/2 to inputs 1/2, so a click played out comes back in after the reported latencies,
//! as on a real interface. It reports its latencies as cpal does (frames to a duration rounded
//! to the nanosecond), counts callbacks that miss their deadline (dropouts) and how long each
//! took.
//!
//! [`MidiPort`] is a virtual MIDI input: timestamped byte streams fed into
//! [`midi::MidiInputs::feed`], the same path the WinMM callback takes, on a thread that sleeps
//! to each message's time and may deliver it late (the stamp stays true, as a USB driver's).

use crate::audio::{self, InputCallback, OutputCallback, Shared};
use crate::midi::{MidiInputs, StampMap};
use ripple_engine::{Engine, SAMPLE_RATE};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A duration of `frames` as cpal reports a driver's latency: rounded to the nanosecond.
pub fn latency_ns(frames: u32) -> u64 {
    (frames as u64 * 1_000_000_000 + SAMPLE_RATE as u64 / 2) / SAMPLE_RATE as u64
}

/// How the virtual interface is set up.
#[derive(Debug, Clone)]
pub struct Options {
    /// Frames per callback (32 to 512).
    pub block: u32,
    /// Output and input channels.
    pub out_channels: usize,
    pub in_channels: usize,
    /// The latencies the driver reports, frames. On an ASIO interface each includes a buffer,
    /// so each is at least `block`.
    pub in_latency: u32,
    pub out_latency: u32,
    /// Outputs 1/2 cabled back to inputs 1/2.
    pub loopback: bool,
    /// Paced in real time (as a driver), or as fast as it goes (for sample-exact tests that
    /// don't measure time).
    pub real_time: bool,
    /// Device frames of output kept (and of input, from the sources).
    pub capture: usize,
    /// Cables from outputs to inputs through outboard gear ([`Cable`]), past the 1/2 loopback.
    pub cables: Vec<Cable>,
}

/// A cable from output channel `out` to input channel `inp` (0-based) through outboard gear
/// that adds `delay` frames and multiplies by `gain` (an External Audio Effect's hardware).
#[derive(Debug, Clone, Copy)]
pub struct Cable {
    pub out: usize,
    pub inp: usize,
    pub delay: usize,
    pub gain: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            block: 128,
            out_channels: 2,
            in_channels: 2,
            in_latency: 128 + 37,
            out_latency: 128 + 61,
            loopback: false,
            real_time: true,
            capture: SAMPLE_RATE as usize * 4,
            cables: Vec::new(),
        }
    }
}

impl Options {
    /// The defaults at `block` frames a buffer (each latency a buffer and a little more).
    pub fn at(block: u32) -> Self {
        Self {
            block,
            in_latency: block + 37,
            out_latency: block + 61,
            ..Default::default()
        }
    }
}

/// What a run measured.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub callbacks: u64,
    /// Callbacks that finished after their deadline (the end of their buffer's period): each
    /// an audible dropout on a real interface.
    pub overruns: u64,
    /// Callbacks that began late (the thread woke late: the machine, not the engine).
    pub late_starts: u64,
    /// Callbacks whose own work took longer than a period (the engine, not the machine).
    pub too_long: u64,
    pub mean_us: f64,
    pub worst_us: f64,
    /// The 99th percentile of callback time, µs.
    pub p99_us: f64,
    /// A buffer's period, µs.
    pub period_us: f64,
}

impl Report {
    /// Overruns as a share of the callbacks.
    pub fn overrun_rate(&self) -> f64 {
        self.overruns as f64 / self.callbacks.max(1) as f64
    }
    /// The mean callback's share of the period (the engine's load).
    pub fn load(&self) -> f64 {
        self.mean_us / self.period_us
    }
}

/// What the device played and heard, by device frame (a sample played at device frame `t` is
/// at `output[ch][t]`; one captured there is at `input[ch][t]`).
#[derive(Debug, Default)]
pub struct Capture {
    pub output: Vec<Vec<f32>>,
    pub input: Vec<Vec<f32>>,
    /// The engine's clock (its frame) at device frame 0.
    pub engine_frame0: u64,
}

/// A running virtual interface.
pub struct Loopback {
    pub shared: Arc<Shared>,
    pub options: Options,
    stop: Arc<AtomicBool>,
    done: Arc<AtomicU64>,
    thread: Option<JoinHandle<(Capture, Report)>>,
    back: mpsc::Receiver<Engine>,
}

impl Loopback {
    /// Starts `engine` on the virtual interface, its inputs playing `sources` (one per input
    /// channel, indexed by the device frame it is captured at; shorter ones end in silence).
    pub fn start(engine: Engine, options: Options, sources: Vec<Vec<f32>>) -> Loopback {
        Self::start_with(engine, options, sources, Arc::new(Shared::default()))
    }

    /// [`Loopback::start`] with the callbacks' shared state given (to hand to MIDI and sync
    /// before the device starts, as the desktop app does).
    pub fn start_with(
        engine: Engine,
        o: Options,
        sources: Vec<Vec<f32>>,
        shared: Arc<Shared>,
    ) -> Loopback {
        assert!(
            (32..=512).contains(&o.block),
            "32 to 512 frames a buffer, as the app offers"
        );
        assert!(o.in_latency >= o.block && o.out_latency >= o.block);
        assert!(o.out_channels >= 2);
        let _ = audio::now_ns(); // the clocks start before the first callback
        let (back_tx, back) = mpsc::channel();
        let (ring_tx, ring_rx) = audio::input_ring(o.block, o.in_channels);
        let mut input = InputCallback::new(ring_tx, shared.clone());
        let frame0 = engine.clock();
        let mut output = OutputCallback::with_engine(
            engine,
            &back_tx,
            o.out_channels,
            o.in_channels,
            ring_rx,
            shared.clone(),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicU64::new(0));
        let (stop_t, done_t, opts) = (stop.clone(), done.clone(), o.clone());
        let thread = std::thread::Builder::new()
            .name("virtual audio".into())
            .spawn(move || {
                let o = opts;
                let b = o.block as usize;
                let cap = o.capture;
                // Everything allocated before the first callback, as a driver's buffers.
                let mut out_wire: Vec<Vec<f32>> = vec![vec![0.0; cap + b]; o.out_channels];
                let mut in_seen: Vec<Vec<f32>> = vec![vec![0.0; cap + b]; o.in_channels];
                let mut inter_in = vec![0.0f32; b * o.in_channels];
                let mut inter_out = vec![0.0f32; b * o.out_channels];
                let mut times: Vec<u32> = Vec::with_capacity(1 << 20);
                let period =
                    Duration::from_nanos(o.block as u64 * 1_000_000_000 / SAMPLE_RATE as u64);
                let (lat_in, lat_out) = (latency_ns(o.in_latency), latency_ns(o.out_latency));
                let mut report = Report {
                    period_us: period.as_secs_f64() * 1e6,
                    ..Default::default()
                };
                let t0 = Instant::now();
                let mut deadline = t0;
                let mut k: u64 = 0;
                while !stop_t.load(Ordering::Relaxed) {
                    let t = k as usize * b; // device frame of this callback
                    if o.real_time {
                        wait_until(deadline);
                        if Instant::now() > deadline + period / 4 {
                            report.late_starts += 1;
                        }
                    }
                    let began = Instant::now();
                    // The input: captured from device frame t - in_latency on.
                    for i in 0..b {
                        let c = (t + i).checked_sub(o.in_latency as usize);
                        for ch in 0..o.in_channels {
                            let mut x = 0.0;
                            if let Some(c) = c {
                                x = sources
                                    .get(ch)
                                    .and_then(|s| s.get(c))
                                    .copied()
                                    .unwrap_or(0.0);
                                if o.loopback && ch < 2 {
                                    x += out_wire[ch].get(c).copied().unwrap_or(0.0);
                                }
                                for k in o.cables.iter().filter(|k| k.inp == ch) {
                                    let at = c.checked_sub(k.delay);
                                    let y = at.and_then(|a| out_wire.get(k.out)?.get(a).copied());
                                    x += k.gain * y.unwrap_or(0.0);
                                }
                                if let Some(v) = in_seen[ch].get_mut(c) {
                                    *v = x;
                                }
                            }
                            inter_in[i * o.in_channels + ch] = x;
                        }
                    }
                    if o.in_channels > 0 {
                        input.run(&inter_in, lat_in);
                    }
                    output.run(&mut inter_out, lat_out);
                    // The output: heard from device frame t + out_latency on.
                    for i in 0..b {
                        let at = t + o.out_latency as usize + i;
                        for ch in 0..o.out_channels {
                            if let Some(v) = out_wire[ch].get_mut(at) {
                                *v = inter_out[i * o.out_channels + ch];
                            }
                        }
                    }
                    let took = began.elapsed();
                    if times.len() < times.capacity() {
                        times.push(took.as_micros() as u32);
                    }
                    report.callbacks += 1;
                    if took > period {
                        report.too_long += 1;
                    }
                    if o.real_time {
                        let end = deadline.max(began) + period;
                        if Instant::now() > end {
                            report.overruns += 1;
                        }
                        deadline += period;
                        // Fallen behind by more than a buffer (a stall): carry on from now, as
                        // a driver does after a dropout.
                        if Instant::now() > deadline + period {
                            deadline = Instant::now();
                        }
                    }
                    k += 1;
                    done_t.store(k, Ordering::Release);
                }
                drop(output); // the engine goes back
                if !times.is_empty() {
                    report.mean_us =
                        times.iter().map(|&x| x as f64).sum::<f64>() / times.len() as f64;
                    times.sort_unstable();
                    report.worst_us = *times.last().unwrap() as f64;
                    report.p99_us = times[(times.len() * 99 / 100).min(times.len() - 1)] as f64;
                }
                for v in out_wire.iter_mut().chain(in_seen.iter_mut()) {
                    v.truncate(cap);
                }
                (
                    Capture {
                        output: out_wire,
                        input: in_seen,
                        engine_frame0: frame0,
                    },
                    report,
                )
            })
            .expect("a thread for the virtual interface");
        Loopback {
            shared,
            options: o,
            stop,
            done,
            thread: Some(thread),
            back,
        }
    }

    /// Callbacks run so far.
    pub fn callbacks(&self) -> u64 {
        self.done.load(Ordering::Acquire)
    }

    /// Device frames played so far.
    pub fn frames(&self) -> u64 {
        self.callbacks() * self.options.block as u64
    }

    /// Waits (calling `each` about every 5 ms, as the app's control loop runs) until the device
    /// has played `frames` device frames.
    pub fn run_until(&self, frames: u64, mut each: impl FnMut()) {
        while self.frames() < frames {
            if self.thread.as_ref().is_some_and(|t| t.is_finished()) {
                panic!("the virtual interface stopped");
            }
            each();
            std::thread::sleep(Duration::from_millis(if self.options.real_time {
                5
            } else {
                1
            }));
        }
    }

    /// Stops it: the engine back, what was played and heard, and the timing.
    pub fn stop(mut self) -> (Engine, Capture, Report) {
        self.stop.store(true, Ordering::Relaxed);
        let (cap, report) = self
            .thread
            .take()
            .unwrap()
            .join()
            .expect("the virtual interface's thread");
        let engine = self
            .back
            .recv_timeout(Duration::from_secs(2))
            .expect("the engine comes back");
        (engine, cap, report)
    }
}

/// Held by a test while it runs the interface in real time, so tests of one binary (run in
/// parallel by default) don't steal each other's cores and miss deadlines that aren't theirs.
pub fn exclusive() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs `f` up to `n` times until it passes (timing on a shared machine: best of `n`), and
/// fails with its last reason if it never does.
pub fn best_of(n: usize, mut f: impl FnMut() -> Result<(), String>) {
    let mut why = String::new();
    for k in 0..n {
        match f() {
            Ok(()) => return,
            Err(e) => {
                println!("attempt {} of {n}: {e}", k + 1);
                why = e;
            }
        }
    }
    panic!("{why}");
}

/// Sleeps most of the way, then spins: a driver's period is shorter than a sleep's slop.
fn wait_until(deadline: Instant) {
    loop {
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        let left = deadline - now;
        if left > Duration::from_micros(400) {
            std::thread::sleep(left - Duration::from_micros(300));
        } else {
            std::hint::spin_loop();
        }
    }
}

/// The first device frame where channel `ch` of `v` passes `threshold` (in size), at or after
/// `from`.
pub fn onset(v: &[f32], from: usize, threshold: f32) -> Option<usize> {
    v.iter()
        .skip(from)
        .position(|x| x.abs() >= threshold)
        .map(|i| i + from)
}

/// One message on a virtual MIDI port: when it is played (µs from the port's opening), its
/// bytes, and how much later it is delivered (µs; the stamp stays true).
#[derive(Debug, Clone)]
pub struct Timed {
    pub at_us: u64,
    pub bytes: Vec<u8>,
    pub late_us: u64,
}

impl Timed {
    pub fn new(at_us: u64, bytes: &[u8]) -> Self {
        Self {
            at_us,
            bytes: bytes.to_vec(),
            late_us: 0,
        }
    }
}

/// A virtual MIDI input: plays a script of timestamped messages into [`MidiInputs`], as the
/// WinMM callback does (`feed`, with the port's [`StampMap`]), on its own thread.
pub struct MidiPort {
    pub name: String,
    /// When it was opened ([`audio::now_ns`]).
    pub opened_ns: u64,
}

impl MidiPort {
    pub fn open(name: &str) -> Self {
        Self {
            name: name.into(),
            opened_ns: audio::now_ns(),
        }
    }

    /// [`audio::now_ns`] of a moment `us` after the port opened.
    pub fn ns_at(&self, us: u64) -> u64 {
        self.opened_ns + us * 1000
    }

    /// Plays `script` (in time order of delivery) into `inputs`, sleeping to each message's
    /// delivery time; returns when the last is delivered.
    pub fn play(&self, inputs: &MidiInputs, script: &[Timed]) {
        let mut map = StampMap::default();
        let mut order: Vec<&Timed> = script.iter().collect();
        order.sort_by_key(|m| m.at_us + m.late_us);
        for m in order {
            let due = self.opened_ns + (m.at_us + m.late_us) * 1000;
            loop {
                let now = audio::now_ns();
                if now >= due {
                    break;
                }
                std::thread::sleep(Duration::from_nanos((due - now).min(2_000_000)));
            }
            inputs.feed(&self.name, &mut map, m.at_us, audio::now_ns(), &m.bytes);
        }
    }
}

/// A small deterministic random source for jitter (xorshift).
pub struct Rand(u64);

impl Rand {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    /// Uniform in 0..1.
    pub fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latencies_round_as_cpal_does() {
        assert_eq!(latency_ns(100), 2_083_333);
        assert_eq!(latency_ns(48), 1_000_000);
        // Two of them back to frames: the record offset loses nothing.
        let s = Shared::default();
        s.in_latency_ns.store(latency_ns(100), Ordering::Relaxed);
        s.out_latency_ns.store(latency_ns(150), Ordering::Relaxed);
        assert_eq!(s.record_offset(), 250);
        assert_eq!(audio::ns_to_frames(latency_ns(1)), 1);
        assert_eq!(audio::ns_to_frames(10_000), 0);
        assert_eq!(audio::ns_to_frames(11_000), 1);
    }

    #[test]
    fn a_buffer_cabled_back_arrives_after_both_latencies() {
        let (engine, _ctl) = ripple_engine::new(crate::config(64));
        let o = Options {
            block: 64,
            loopback: true,
            real_time: false,
            capture: 4096,
            ..Default::default()
        };
        let mut src = vec![0.0; 4096];
        src[300] = 0.5;
        let dev = Loopback::start(engine, o.clone(), vec![src.clone(), src]);
        dev.run_until(4096, || {});
        let (_, cap, r) = dev.stop();
        assert!(r.callbacks >= 64);
        assert_eq!(onset(&cap.input[0], 0, 0.25), Some(300));
        assert_eq!(cap.engine_frame0, 0);
    }
}
