//! The audio interface: ASIO at 48 kHz in the standard setup (build with the `asio` feature;
//! without it the system's default driver is used, for development only). Shared by
//! ripple-host and the desktop app.
//!
//! The engine lives in the output callback. When the driver asks for a reset the stream is
//! reopened and the engine carries on where it was ([`Audio::poll`]).

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use ripple_engine::{Engine, Input, SAMPLE_RATE};
use std::sync::atomic::{fence, AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub type Res<T> = Result<T, String>;

/// The driver host: ASIO in the standard setup.
pub fn host() -> cpal::Host {
    #[cfg(feature = "asio")]
    {
        cpal::host_from_id(cpal::HostId::Asio).expect("ASIO is not available on this computer")
    }
    #[cfg(not(feature = "asio"))]
    {
        eprintln!("note: built without ASIO; using the default driver (development only)");
        cpal::default_host()
    }
}

/// How the device is opened.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Frames per callback.
    pub buffer: u32,
    /// Whether to open the inputs too (for recording and monitoring).
    pub record: bool,
}

/// An open audio interface playing an engine.
pub struct Audio {
    pub device: cpal::Device,
    pub options: Options,
    pub shared: Arc<Shared>,
    back_tx: mpsc::Sender<Engine>,
    back_rx: mpsc::Receiver<Engine>,
    streams: Option<Streams>,
}

impl Audio {
    /// Opens the device named like `name` (or the default) and starts `engine` on it.
    pub fn start(name: Option<&str>, options: Options, engine: Engine) -> Res<Audio> {
        epoch(); // the clocks start before the first callback
        let host = host();
        let device = pick_device(&host, name.map(str::to_lowercase).as_deref())?;
        let shared = Arc::new(Shared::default());
        let (back_tx, back_rx) = mpsc::channel();
        let streams = Some(open(&device, &options, engine, &shared, &back_tx)?);
        Ok(Audio {
            device,
            options,
            shared,
            back_tx,
            back_rx,
            streams,
        })
    }

    /// Call regularly: reopens the device when the driver asked for a reset. True if it did.
    pub fn poll(&mut self) -> Res<bool> {
        if !self.shared.reopen.swap(false, Ordering::Relaxed) {
            return Ok(false);
        }
        drop(self.streams.take()); // the engine comes back through back_rx
        let engine = self
            .back_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "the driver kept the engine after a reset")?;
        self.streams = Some(open(
            &self.device,
            &self.options,
            engine,
            &self.shared,
            &self.back_tx,
        )?);
        Ok(true)
    }

    /// Opens the device again with `frames` frames per callback. If the driver refuses, the
    /// old size is opened again and the error returned.
    pub fn set_buffer(&mut self, frames: u32) -> Res<()> {
        if frames == self.options.buffer {
            return Ok(());
        }
        drop(self.streams.take()); // the engine comes back through back_rx
        let engine = self
            .back_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "the driver kept the engine")?;
        let old = self.options.buffer;
        self.options.buffer = frames;
        // If `open` fails, the engine's holder is dropped with the half-made stream and sends
        // it back through back_rx, so the old size can be opened again.
        match open(
            &self.device,
            &self.options,
            engine,
            &self.shared,
            &self.back_tx,
        ) {
            Ok(st) => {
                self.streams = Some(st);
                Ok(())
            }
            Err(e) => {
                self.options.buffer = old;
                let engine = self
                    .back_rx
                    .recv_timeout(Duration::from_secs(2))
                    .map_err(|_| format!("{e}; and the engine was lost"))?;
                self.streams = Some(open(
                    &self.device,
                    &self.options,
                    engine,
                    &self.shared,
                    &self.back_tx,
                )?);
                Err(e)
            }
        }
    }

    /// Stops the device; the engine is handed back.
    pub fn stop(mut self) -> Option<Engine> {
        drop(self.streams.take());
        self.back_rx.recv_timeout(Duration::from_secs(2)).ok()
    }
}

/// The names of the drivers there are.
pub fn device_names() -> Res<Vec<String>> {
    let host = host();
    Ok(host
        .output_devices()
        .map_err(|e| e.to_string())?
        .map(|d| {
            d.description()
                .map(|x| x.name().to_string())
                .unwrap_or_default()
        })
        .collect())
}

pub const NO_DRIVER: &str =
    "no ASIO driver found. Install your audio interface's own driver from its \
maker's website (it includes ASIO), or ASIO4ALL (asio4all.org) for built-in sound, then try again";

/// The moment every clock here counts from: [`now_ns`].
fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// Nanoseconds since the app's clock started (the same clock on every thread).
pub fn now_ns() -> u64 {
    epoch().elapsed().as_nanos() as u64
}

/// Where the engine's clock stood when an audio callback began.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClockPoint {
    /// The engine clock's frame the callback's block starts on ([`Engine::clock`]).
    pub frame: u64,
    /// When the callback began ([`now_ns`]).
    pub ns: u64,
    /// The callback's frames.
    pub block: u32,
    /// The timeline frame the block starts on, and whether the transport rolls.
    pub position: u64,
    pub rolling: bool,
}

/// The engine's clock against the system's, published by each audio callback, so another
/// thread (a MIDI input) can tell which engine frame a moment falls on. A sequence lock:
/// one writer that never waits, readers that retry.
#[derive(Default)]
pub struct AudioClock {
    seq: AtomicU64,
    frame: AtomicU64,
    ns: AtomicU64,
    block: AtomicU64,
    position: AtomicU64,
}

impl AudioClock {
    /// From the audio callback (the one writer). Never blocks.
    pub fn publish(&self, p: ClockPoint) {
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        self.frame.store(p.frame, Ordering::Relaxed);
        self.ns.store(p.ns, Ordering::Relaxed);
        self.block.store(p.block as u64, Ordering::Relaxed);
        self.position
            .store(p.position | (p.rolling as u64) << 63, Ordering::Relaxed);
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    /// The last point published, or `None` before the first callback.
    pub fn read(&self) -> Option<ClockPoint> {
        for _ in 0..64 {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 % 2 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let p = ClockPoint {
                frame: self.frame.load(Ordering::Relaxed),
                ns: self.ns.load(Ordering::Relaxed),
                block: self.block.load(Ordering::Relaxed) as u32,
                position: self.position.load(Ordering::Relaxed) & !(1 << 63),
                rolling: self.position.load(Ordering::Relaxed) >> 63 == 1,
            };
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == s1 {
                return (s1 != 0).then_some(p);
            }
        }
        None
    }
}

/// What the audio callbacks and the control loop share. Atomics only.
#[derive(Default)]
pub struct Shared {
    pub callbacks: AtomicU64,
    pub busy_ns: AtomicU64,
    pub worst_ns: AtomicU64,
    /// Callbacks the driver reported as overloaded (an audible dropout).
    pub late: AtomicU64,
    /// Times the driver asked for the stream to be reopened (ASIO reset/resync requests).
    pub resets: AtomicU64,
    /// Set by a reset request; the control loop reopens the device.
    pub reopen: AtomicBool,
    /// Blocks where the input had not arrived in time (or overflowed) and silence was used.
    pub input_gaps: AtomicU64,
    /// The interface's latencies as the driver reports them, in nanoseconds.
    pub in_latency_ns: AtomicU64,
    pub out_latency_ns: AtomicU64,
    /// The output's channels (2 and more: Ext. Out and Cue Out use the pairs past 1/2).
    pub out_channels: AtomicU32,
    /// The engine's clock as of the last callback, for MIDI timestamps.
    pub clock: AudioClock,
}

impl Shared {
    fn error(&self, e: cpal::Error) {
        match e.kind() {
            ErrorKind::StreamInvalidated => {
                self.resets.fetch_add(1, Ordering::Relaxed);
                self.reopen.store(true, Ordering::Relaxed);
            }
            _ => {
                self.late.fetch_add(1, Ordering::Relaxed);
            }
        }
        eprintln!("audio: {e}");
    }

    /// Input plus output latency in frames: how far recordings move earlier.
    pub fn record_offset(&self) -> u64 {
        let ns = self.in_latency_ns.load(Ordering::Relaxed)
            + self.out_latency_ns.load(Ordering::Relaxed);
        ns * SAMPLE_RATE as u64 / 1_000_000_000
    }
}

/// Holds the engine inside the output callback. When the stream is dropped (to reopen the
/// device) the callback is dropped with it, on the control thread, and this sends the engine
/// back so playback carries on where it was.
struct Returning {
    engine: Option<Engine>,
    back: mpsc::Sender<Engine>,
}

impl Drop for Returning {
    fn drop(&mut self) {
        if let Some(e) = self.engine.take() {
            let _ = self.back.send(e);
        }
    }
}

/// The open device: output, and input when recording.
pub struct Streams {
    _output: cpal::Stream,
    _input: Option<cpal::Stream>,
}

/// The driver named (by part of its name), else the default, else the first there is.
pub fn pick_device(host: &cpal::Host, name: Option<&str>) -> Res<cpal::Device> {
    let devices: Vec<cpal::Device> = host.output_devices().map_err(|e| e.to_string())?.collect();
    if devices.is_empty() {
        return Err(NO_DRIVER.into());
    }
    let name_of = |d: &cpal::Device| {
        d.description()
            .map(|x| x.name().to_string())
            .unwrap_or_default()
    };
    match name {
        Some(want) => devices
            .into_iter()
            .find(|d| name_of(d).to_lowercase().contains(want))
            .ok_or_else(|| format!("no driver named like \"{want}\"; the device list shows them")),
        None => Ok(host
            .default_output_device()
            .unwrap_or_else(|| devices.into_iter().next().expect("not empty"))),
    }
}

/// Opens the output (and, when recording, the input) at the standard rate and the asked buffer.
pub fn open(
    device: &cpal::Device,
    o: &Options,
    engine: Engine,
    shared: &Arc<Shared>,
    back: &mpsc::Sender<Engine>,
) -> Res<Streams> {
    let out_cfg = device.default_output_config().map_err(|e| e.to_string())?;
    let out = StreamConfig {
        channels: out_cfg.channels(),
        sample_rate: SAMPLE_RATE,
        buffer_size: BufferSize::Fixed(o.buffer),
    };
    let name = device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_default();

    // The input reaches the output callback through a lock-free ring.
    let mut input_parts = None;
    if o.record {
        let in_cfg = device
            .default_input_config()
            .map_err(|e| format!("{name} has no inputs to record from: {e}"))?;
        let cfg = StreamConfig {
            channels: in_cfg.channels(),
            sample_rate: SAMPLE_RATE,
            buffer_size: BufferSize::Fixed(o.buffer),
        };
        input_parts = Some((in_cfg.sample_format(), cfg));
    }
    let in_channels = input_parts.as_ref().map_or(0, |(_, c)| c.channels as usize);
    let (ring_tx, ring_rx) =
        rtrb::RingBuffer::<f32>::new((o.buffer as usize * 8).max(8192) * in_channels.max(1));

    println!(
        "{name}: {} out{} at {SAMPLE_RATE} Hz, {} frame buffer ({:.2} ms), {:?}",
        out.channels,
        if in_channels > 0 {
            format!(", {in_channels} in")
        } else {
            String::new()
        },
        o.buffer,
        o.buffer as f64 / SAMPLE_RATE as f64 * 1e3,
        out_cfg.sample_format()
    );

    let holder = Returning {
        engine: Some(engine),
        back: back.clone(),
    };
    // The input first: cpal's ASIO runs the streams' callbacks in the order they were made, each
    // buffer switch, so this way the output's block finds this same switch's input waiting
    // instead of the one before it (a whole buffer of monitoring latency).
    let input = match input_parts {
        None => None,
        Some((format, cfg)) => Some(match format {
            SampleFormat::F32 => build_input::<f32>(device, &cfg, ring_tx, shared),
            SampleFormat::I32 => build_input::<i32>(device, &cfg, ring_tx, shared),
            SampleFormat::I16 => build_input::<i16>(device, &cfg, ring_tx, shared),
            f => return Err(format!("unsupported input sample format {f}")),
        }?),
    };
    let output = match out_cfg.sample_format() {
        SampleFormat::F32 => {
            build_output::<f32>(device, &out, holder, in_channels, ring_rx, shared)
        }
        SampleFormat::I32 => {
            build_output::<i32>(device, &out, holder, in_channels, ring_rx, shared)
        }
        SampleFormat::I16 => {
            build_output::<i16>(device, &out, holder, in_channels, ring_rx, shared)
        }
        f => return Err(format!("unsupported sample format {f}")),
    }?;
    if let Some(i) = &input {
        i.play().map_err(|e| e.to_string())?;
    }
    output.play().map_err(|e| e.to_string())?;
    Ok(Streams {
        _output: output,
        _input: input,
    })
}

fn build_input<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut ring: rtrb::Producer<f32>,
    shared: &Arc<Shared>,
) -> Res<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let s = shared.clone();
    let e = shared.clone();
    device
        .build_input_stream::<T, _, _>(
            *config,
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                let ts = info.timestamp();
                let lat = ts.callback.saturating_duration_since(ts.capture);
                s.in_latency_ns
                    .store(lat.as_nanos() as u64, Ordering::Relaxed);
                if ring.slots() < data.len() {
                    s.input_gaps.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                for &x in data {
                    let _ = ring.push(<f32 as FromSample<T>>::from_sample_(x));
                }
            },
            move |err| e.error(err),
            None,
        )
        .map_err(|e| e.to_string())
}

fn build_output<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut holder: Returning,
    in_channels: usize,
    mut ring: rtrb::Consumer<f32>,
    shared: &Arc<Shared>,
) -> Res<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    // Allocated here, before audio starts; the callback only reuses them.
    let max = holder
        .engine
        .as_ref()
        .map_or(4096, |e| e.config().max_block)
        * 4;
    let mut left = vec![0.0f32; max];
    let mut right = vec![0.0f32; max];
    let mut planar = vec![0.0f32; max * in_channels.max(1)];
    // The interface's pairs past 1/2 (Ext. Out, Cue Out): 3/4 is pair 1, and so on.
    let pairs = (channels / 2)
        .saturating_sub(1)
        .min(ripple_engine::EXT_PAIRS);
    let mut ext: Vec<[Vec<f32>; 2]> = (0..pairs)
        .map(|_| [vec![0.0f32; max], vec![0.0f32; max]])
        .collect();
    shared
        .out_channels
        .store(channels as u32, Ordering::Relaxed);
    let s = shared.clone();
    let e = shared.clone();
    device
        .build_output_stream::<T, _, _>(
            *config,
            move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
                let start = Instant::now();
                flush_denormals();
                let ts = info.timestamp();
                let lat = ts.playback.saturating_duration_since(ts.callback);
                s.out_latency_ns
                    .store(lat.as_nanos() as u64, Ordering::Relaxed);
                let Some(engine) = holder.engine.as_mut() else {
                    return;
                };
                let frames = (out.len() / channels).min(max);
                // One wait deadline for every sandboxed plug-in in this callback.
                ripple_vst3::sandbox::begin_callback(frames);
                // The input for this block, planar. Silence if it hasn't arrived.
                let need = frames * in_channels;
                let have = in_channels > 0 && ring.slots() >= need;
                if in_channels > 0 {
                    // A block behind (an earlier block found no input and its frames came in
                    // late): drop the oldest, so the input doesn't stay a block late for good.
                    let extra = ring.slots().saturating_sub(need);
                    if have && extra >= need {
                        if let Ok(old) = ring.read_chunk(extra - extra % in_channels) {
                            old.commit_all();
                        }
                    }
                    if have {
                        for f in 0..frames {
                            for c in 0..in_channels {
                                planar[c * frames + f] = ring.pop().unwrap_or(0.0);
                            }
                        }
                    } else {
                        planar[..need].fill(0.0);
                        s.input_gaps.fetch_add(1, Ordering::Relaxed);
                    }
                }
                let input = Input {
                    data: &planar[..need],
                    channels: in_channels,
                    frames,
                };
                s.clock.publish(ClockPoint {
                    frame: engine.clock(),
                    ns: start.saturating_duration_since(epoch()).as_nanos() as u64,
                    block: frames as u32,
                    position: engine.position(),
                    rolling: engine.rolling(),
                });
                {
                    let mut it = ext.iter_mut();
                    let mut outs: [[&mut [f32]; 2]; ripple_engine::EXT_PAIRS] =
                        std::array::from_fn(|_| match it.next() {
                            Some([l, r]) => [&mut l[..frames], &mut r[..frames]],
                            None => [&mut [][..], &mut [][..]],
                        });
                    engine.process_outputs(
                        input,
                        &mut left[..frames],
                        &mut right[..frames],
                        &mut outs[..pairs],
                    );
                }
                for (i, frame) in out.chunks_mut(channels).take(frames).enumerate() {
                    for (c, x) in frame.iter_mut().enumerate() {
                        *x = T::from_sample(match c {
                            0 => left[i],
                            1 => right[i],
                            _ => ext.get(c / 2 - 1).map_or(0.0, |p| p[c % 2][i]),
                        });
                    }
                }
                let ns = start.elapsed().as_nanos() as u64;
                s.callbacks.fetch_add(1, Ordering::Relaxed);
                s.busy_ns.fetch_add(ns, Ordering::Relaxed);
                s.worst_ns.fetch_max(ns, Ordering::Relaxed);
            },
            move |err| e.error(err),
            None,
        )
        .map_err(|e| e.to_string())
}

/// Treats tiny numbers as zero on this thread (flush-to-zero and denormals-are-zero), as
/// every DAW does on its audio thread: a decaying filter or a plug-in's reverb tail then never
/// slows to a crawl on denormal arithmetic. Cheap enough to do each callback, which also covers
/// a driver that changes threads.
#[inline]
fn flush_denormals() {
    #[cfg(target_arch = "x86_64")]
    #[allow(deprecated)]
    // SAFETY: only sets the FTZ (bit 15) and DAZ (bit 6) flags of this thread's MXCSR.
    unsafe {
        use std::arch::x86_64::{_mm_getcsr, _mm_setcsr};
        _mm_setcsr(_mm_getcsr() | 0x8040);
    }
}

/// What each of the engine's worker threads runs as it starts ([`ripple_engine::pool`]): on
/// Windows it joins MMCSS's "Pro Audio" task, as ASIO drivers put their own audio thread, so
/// the scheduler treats the workers like the audio thread. (Each worker also takes the audio
/// thread's flush-to-zero flags with every block, from the pool.)
pub fn worker_init(_worker: usize) {
    #[cfg(windows)]
    {
        #[link(name = "avrt")]
        extern "system" {
            fn AvSetMmThreadCharacteristicsW(task: *const u16, index: *mut u32) -> isize;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(thread: isize, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
        let task: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
        let mut index = 0u32;
        // SAFETY: a NUL-terminated task name and a valid out-pointer; both calls only change
        // this thread's scheduling.
        unsafe {
            if AvSetMmThreadCharacteristicsW(task.as_ptr(), &mut index) == 0 {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            }
        }
    }
}

/// Flushes denormals on this thread while it lives (an offline render), then puts the
/// thread's floating-point flags back as they were.
pub struct FlushDenormals {
    #[cfg(target_arch = "x86_64")]
    was: u32,
}

impl FlushDenormals {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        #[cfg(target_arch = "x86_64")]
        #[allow(deprecated)]
        // SAFETY: reads this thread's MXCSR; flush_denormals only sets FTZ and DAZ.
        let was = unsafe { std::arch::x86_64::_mm_getcsr() };
        flush_denormals();
        Self {
            #[cfg(target_arch = "x86_64")]
            was,
        }
    }
}

impl Drop for FlushDenormals {
    fn drop(&mut self) {
        #[cfg(target_arch = "x86_64")]
        #[allow(deprecated)]
        // SAFETY: restores the flags this thread had when the guard was made.
        unsafe {
            std::arch::x86_64::_mm_setcsr(self.was);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denormals_flush_while_the_guard_lives_and_come_back_after() {
        let tiny = std::hint::black_box(1e-39f32); // a denormal
        let half = |x: f32| std::hint::black_box(x) * std::hint::black_box(0.5);
        assert!(half(tiny) > 0.0);
        {
            let _g = FlushDenormals::new();
            #[cfg(target_arch = "x86_64")]
            assert_eq!(half(tiny), 0.0, "flushed");
        }
        assert!(half(tiny) > 0.0, "back as it was");
    }

    #[test]
    fn the_clock_reads_back_what_was_published() {
        let c = AudioClock::default();
        assert_eq!(c.read(), None, "nothing before the first callback");
        let p = ClockPoint {
            frame: 4800,
            ns: 123_456_789,
            block: 128,
            position: 96_000,
            rolling: true,
        };
        c.publish(p);
        assert_eq!(c.read(), Some(p));
        let q = ClockPoint {
            rolling: false,
            frame: 4928,
            ..p
        };
        c.publish(q);
        assert_eq!(c.read(), Some(q));
        assert!(now_ns() < now_ns() + 1);
    }
}
