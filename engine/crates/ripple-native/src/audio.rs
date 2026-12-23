//! The audio interface at 48 kHz: ASIO in the standard setup (build with the `asio` feature),
//! WASAPI (Windows' own audio, shared mode) as the fallback that needs no driver. Off Windows
//! the system's default audio is used, for development only. Shared by ripple-host, the
//! desktop app and ripple-bridge; which device to open and what to say about it is in
//! [`crate::audio_devices`].
//!
//! The engine lives in the output callback. When the driver asks for a reset the stream is
//! reopened and the engine carries on where it was ([`Audio::poll`]); [`Audio::restart`]
//! does the same when asked.
//!
//! ASIO loads one driver at a time, and cpal lists ASIO devices by loading each: while a
//! stream holds one driver, the list stops at the first other one. So the ASIO drivers are
//! listed by name from the registry ([`list`]: nothing is loaded), and a switch closes the
//! open driver before it looks for the next ([`Audio::set_device`]).

use crate::audio_devices::{self, Choice, Driver, Listed};
use crate::tap::{Choice as TapChoice, Tap};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use ripple_engine::{Engine, Input, SAMPLE_RATE};
use std::sync::atomic::{fence, AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub type Res<T> = Result<T, String>;

/// The build's main driver: ASIO with the `asio` feature, else WASAPI on Windows, else the
/// system's default audio.
pub fn main_driver() -> Driver {
    if cfg!(all(windows, feature = "asio")) {
        Driver::Asio
    } else if cfg!(windows) {
        Driver::Wasapi
    } else {
        Driver::System
    }
}

/// The drivers this build can open, the main one first.
pub fn drivers() -> Vec<Driver> {
    let mut d = vec![main_driver()];
    if cfg!(all(windows, feature = "asio")) {
        d.push(Driver::Wasapi);
    }
    d
}

/// The host of the build's main driver (ripple-host's `devices`).
pub fn host() -> cpal::Host {
    host_for(main_driver()).unwrap_or_else(|_| cpal::default_host())
}

/// The cpal host for a driver.
pub fn host_for(driver: Driver) -> Res<cpal::Host> {
    match driver {
        #[cfg(all(windows, feature = "asio"))]
        Driver::Asio => cpal::host_from_id(cpal::HostId::Asio).map_err(|e| e.to_string()),
        #[cfg(windows)]
        Driver::Wasapi => cpal::host_from_id(cpal::HostId::Wasapi).map_err(|e| e.to_string()),
        Driver::System => Ok(cpal::default_host()),
        #[allow(unreachable_patterns)]
        d => Err(format!("this build can't use {}", d.label())),
    }
}

/// The ASIO drivers installed, by name, read from the registry: none is loaded, so this works
/// while one is open (cpal's own list loads each, and stops at the first while another is
/// open: why only ASIO4ALL showed).
fn asio_names() -> Vec<String> {
    #[cfg(all(windows, feature = "asio"))]
    {
        asio_sys::Asio::new().driver_names()
    }
    #[cfg(not(all(windows, feature = "asio")))]
    {
        Vec::new()
    }
}

/// The devices there are, in the order they are offered and tried ([`audio_devices::order`]).
/// Safe to call while a device is open: ASIO's are listed by name without loading them.
pub fn list() -> Vec<Listed> {
    let mut all = Vec::new();
    for driver in drivers() {
        if driver == Driver::Asio {
            all.extend(
                asio_names()
                    .into_iter()
                    .map(|n| Listed::new(Driver::Asio, n, false)),
            );
            continue;
        }
        let Ok(host) = host_for(driver) else { continue };
        let default = host.default_output_device().map(|d| name_of(&d));
        if let Ok(devices) = host.output_devices() {
            for d in devices {
                let n = name_of(&d);
                if !n.is_empty() {
                    let is_default = default.as_deref() == Some(n.as_str());
                    all.push(Listed::new(driver, n, is_default));
                }
            }
        }
    }
    audio_devices::order(all)
}

/// The keys of the devices there are ([`list`]), for a picker.
pub fn device_names() -> Res<Vec<String>> {
    Ok(list().into_iter().map(|l| l.choice.key()).collect())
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
    /// The device open, and how it is reached.
    pub choice: Choice,
    pub options: Options,
    /// Whether inputs were asked for: a device that can't record (WASAPI) opens without them,
    /// and the next one that can opens with them again.
    pub want_record: bool,
    pub shared: Arc<Shared>,
    back_tx: mpsc::Sender<Engine>,
    back_rx: mpsc::Receiver<Engine>,
    streams: Option<Streams>,
    /// The engine while no stream plays it (a restart that failed): the next open takes it.
    parked: Option<Box<Engine>>,
    /// Why the device opened for playback only, its inputs asked for but refused (the
    /// sentence [`audio_devices::inputs_lost`] makes); none when it opened as asked.
    inputs_lost: Option<String>,
}

impl Audio {
    /// Opens the device a key names (`None`: the first of [`list`]) and starts `engine` on
    /// it. A part of a name finds the first device named like it (ripple-host's `--device`).
    pub fn start(key: Option<&str>, options: Options, engine: Engine) -> Res<Audio> {
        epoch(); // the clocks start before the first callback
        let choice = match key {
            Some(k) => Choice::parse(k, main_driver()),
            None => list()
                .into_iter()
                .next()
                .map(|l| l.choice)
                .ok_or_else(|| NO_DRIVER.to_string())?,
        };
        let (device, choice) = find(&choice).map_err(|e| audio_devices::explain(&choice, &e))?;
        let shared = Arc::new(Shared::default());
        let (back_tx, back_rx) = mpsc::channel();
        let mut a = Audio {
            device: device.clone(),
            choice: choice.clone(),
            options,
            want_record: options.record,
            shared,
            back_tx,
            back_rx,
            streams: None,
            parked: None,
            inputs_lost: None,
        };
        // With its inputs, else for playback only (and then it says why: `inputs_note`).
        let (st, o) = a
            .open_with(&device, &choice, engine)
            .map_err(|(_, e)| audio_devices::explain(&choice, &e))?;
        a.streams = Some(st);
        a.options = o;
        Ok(a)
    }

    /// Whether a stream is playing the engine (false after a restart that failed).
    pub fn running(&self) -> bool {
        self.streams.is_some()
    }

    /// Stops the streams and takes the engine back.
    fn take_engine(&mut self) -> Res<Engine> {
        if let Some(e) = self.parked.take() {
            return Ok(*e);
        }
        drop(self.streams.take()); // the engine comes back through back_rx
        self.back_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "the driver kept the engine".to_string())
    }

    /// Opens `device` with inputs (if wanted and it records) then without; on failure the
    /// engine comes back with the error.
    #[allow(clippy::result_large_err)] // the engine itself, handed back once
    fn open_with(
        &mut self,
        device: &cpal::Device,
        choice: &Choice,
        mut engine: Engine,
    ) -> Result<(Streams, Options), (Option<Engine>, String)> {
        let mut tries = vec![false];
        if self.want_record && choice.driver.records() {
            tries.insert(0, true);
        }
        let mut last = String::new();
        let mut refused: Option<String> = None;
        for rec in tries {
            let o = Options {
                record: rec,
                ..self.options
            };
            match open(
                device,
                choice.driver,
                &o,
                engine,
                &self.shared,
                &self.back_tx,
            ) {
                Ok(st) => {
                    // Its inputs were asked for and refused: it plays, and says so.
                    self.inputs_lost = refused
                        .filter(|_| !rec)
                        .map(|e| audio_devices::inputs_lost(choice, &e));
                    return Ok((st, o));
                }
                Err(e) => {
                    if rec {
                        refused = Some(e.clone());
                    }
                    last = e;
                    match self.back_rx.recv_timeout(Duration::from_secs(2)) {
                        Ok(e) => engine = e,
                        // A failed open drops its holder, which sends the engine back.
                        Err(_) => return Err((None, format!("{last}; and the engine was lost"))),
                    }
                }
            }
        }
        Err((Some(engine), last))
    }

    /// Call regularly: reopens the device when the driver asked for a reset. True if it did.
    pub fn poll(&mut self) -> Res<bool> {
        if !self.shared.reopen.swap(false, Ordering::Relaxed) {
            return Ok(false);
        }
        self.restart()?;
        Ok(true)
    }

    /// Closes the device and opens it again (Restart audio), the engine and the song carrying
    /// on where they were. The device is looked up afresh, so one plugged back in is found.
    /// If it won't open, the engine waits ([`Audio::running`] is false) for the next restart
    /// or another device.
    pub fn restart(&mut self) -> Res<()> {
        let engine = self.take_engine()?;
        let choice = self.choice.clone();
        let device = find(&choice)
            .map(|(d, _)| d)
            .unwrap_or_else(|_| self.device.clone());
        match self.open_with(&device, &choice, engine) {
            Ok((st, o)) => {
                self.streams = Some(st);
                self.options = o;
                self.device = device;
                Ok(())
            }
            Err((engine, e)) => {
                self.parked = engine.map(Box::new);
                Err(audio_devices::explain(&choice, &e))
            }
        }
    }

    /// Opens the device again with `frames` frames per callback. If the driver refuses, the
    /// old size is opened again and the error returned.
    pub fn set_buffer(&mut self, frames: u32) -> Res<()> {
        if frames == self.options.buffer && self.running() {
            return Ok(());
        }
        let engine = self.take_engine()?;
        let old = self.options.buffer;
        self.options.buffer = frames;
        let (device, choice) = (self.device.clone(), self.choice.clone());
        match self.open_with(&device, &choice, engine) {
            Ok((st, o)) => {
                self.streams = Some(st);
                self.options = o;
                Ok(())
            }
            Err((engine, e)) => {
                self.options.buffer = old;
                self.reopen_old(engine, &device, &choice);
                Err(audio_devices::explain(&choice, &e))
            }
        }
    }

    /// The device open now, by key ([`Choice::key`]: an ASIO driver's name, `WASAPI: …`).
    pub fn device_name(&self) -> String {
        self.choice.key()
    }

    /// Why the device plays without its inputs, when they were asked for and refused (a
    /// sentence for the UI); none when it opened as asked.
    pub fn inputs_note(&self) -> Option<String> {
        self.inputs_lost.clone()
    }

    /// Where the sound goes, in a sentence ([`audio_devices::route`]), and why it doesn't
    /// record when its inputs were refused.
    pub fn route(&self) -> String {
        if !self.running() {
            return format!(
                "{} is closed: no sound plays. Restart audio, or pick another device.",
                self.choice.label()
            );
        }
        let route = audio_devices::route(
            &self.choice,
            self.shared.out_channels.load(Ordering::Relaxed),
            if self.options.record {
                self.shared.in_channels.load(Ordering::Relaxed)
            } else {
                0
            },
        );
        match &self.inputs_lost {
            Some(n) => format!("{route} {n}"),
            None => route,
        }
    }

    /// Moves the engine to the device a key names (the first-run flow's choice). The open
    /// driver is closed first (ASIO loads one at a time), then the next is looked for and
    /// opened (with its inputs, else without). If it can't be, the old one is opened again and
    /// why returned. Opened without the inputs it was asked for, it says why
    /// (`Some`, [`Audio::inputs_note`]'s sentence): the UI shows it, never a silent fallback.
    pub fn set_device(&mut self, key: &str) -> Res<Option<String>> {
        let want = Choice::parse(key, main_driver());
        if want == self.choice && self.running() {
            return Ok(self.inputs_note());
        }
        let engine = self.take_engine()?;
        let found = find(&want);
        let (engine, err) = match found {
            Ok((next, choice)) => match self.open_with(&next, &choice, engine) {
                Ok((st, o)) => {
                    self.streams = Some(st);
                    self.options = o;
                    self.device = next;
                    self.choice = choice;
                    return Ok(self.inputs_note());
                }
                Err((engine, e)) => (engine, audio_devices::explain(&choice, &e)),
            },
            Err(e) => (Some(engine), audio_devices::explain(&want, &e)),
        };
        // Back to the one that was open.
        let (device, choice) = (self.device.clone(), self.choice.clone());
        let device = find(&choice).map(|(d, _)| d).unwrap_or(device);
        self.reopen_old(engine, &device, &choice);
        Err(err)
    }

    /// After a failed change: the device that was open, opened again (or the engine parked).
    fn reopen_old(&mut self, engine: Option<Engine>, device: &cpal::Device, choice: &Choice) {
        let Some(engine) = engine else { return };
        match self.open_with(device, choice, engine) {
            Ok((st, o)) => {
                self.streams = Some(st);
                self.options = o;
                self.device = device.clone();
            }
            Err((engine, _)) => self.parked = engine.map(Box::new),
        }
    }

    /// Stops the device; the engine is handed back.
    pub fn stop(mut self) -> Option<Engine> {
        self.take_engine().ok()
    }
}

/// The device a choice names, found among its driver's: the one named exactly (case aside),
/// else the first named like it. With the choice as listed. Call with no ASIO driver open
/// (other than this one): cpal loads each in turn to list them.
pub fn find(choice: &Choice) -> Res<(cpal::Device, Choice)> {
    let host = host_for(choice.driver)?;
    let devices: Vec<cpal::Device> = host.output_devices().map_err(|e| e.to_string())?.collect();
    if devices.is_empty() {
        return Err(NO_DRIVER.into());
    }
    let want = choice.name.to_lowercase();
    let exact = devices
        .iter()
        .position(|d| name_of(d).to_lowercase() == want);
    let like = || {
        devices
            .iter()
            .position(|d| name_of(d).to_lowercase().contains(&want))
    };
    let i = exact.or_else(like).ok_or_else(|| {
        format!(
            "no device named like \"{}\" was found (its driver didn't load)",
            choice.name
        )
    })?;
    let d = devices[i].clone();
    let listed = Choice::new(choice.driver, name_of(&d));
    Ok((d, listed))
}

/// A driver's name as the device list shows it.
pub fn name_of(d: &cpal::Device) -> String {
    d.description()
        .map(|x| x.name().to_string())
        .unwrap_or_default()
}

pub const NO_DRIVER: &str = "no audio device found. Install your audio interface's own driver \
from its maker's website (it includes ASIO), or plug in a device Windows can play through";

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
    /// The interface's input channels (Link Audio's come after them, from
    /// [`link_audio_channel`]).
    pub in_channels: AtomicU32,
    /// The Tempo Follower's input ([`crate::tempo_follow`]): the chosen channel, mono.
    pub follow: Tap,
    pub follow_channel: TapChoice,
    /// Link Audio ([`crate::link::audio`]): the master going out, stereo interleaved, and the
    /// peer's channel coming in, played as two more input channels.
    pub link_send: Tap,
    pub link_recv: Tap,
}

/// The first of Link Audio's two input channels (left, right) for an interface with
/// `in_channels` inputs: past them, and never input 1 or 2, so a track left on input 1 never
/// records a peer by mistake.
pub fn link_audio_channel(in_channels: usize) -> usize {
    in_channels.max(2)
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
        ns_to_frames(
            self.in_latency_ns.load(Ordering::Relaxed)
                + self.out_latency_ns.load(Ordering::Relaxed),
        )
    }
}

/// Nanoseconds to the nearest frame. The driver reports its latencies in frames and cpal hands
/// them over as durations rounded to the nanosecond (100 frames: 2,083,333 ns), so rounding
/// down here would lose a frame of the round trip (found by the loopback device's sample-exact
/// record alignment test, `tests/sim_audio.rs`).
pub fn ns_to_frames(ns: u64) -> u64 {
    ((ns as u128 * SAMPLE_RATE as u128 + 500_000_000) / 1_000_000_000) as u64
}

/// Holds the engine inside the output callback. When the stream is dropped (to reopen the
/// device) the callback is dropped with it, on the control thread, and this sends the engine
/// back so playback carries on where it was.
struct Returning {
    engine: Option<Engine>,
    back: mpsc::Sender<Engine>,
}

/// Whether an engine on an interface renders the tracks nothing live reaches a block ahead
/// ([`Engine::set_anticipative`]); on unless a test turns it off.
static ANTICIPATIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Sets whether engines put on an interface from now on render ahead (on by default).
pub fn set_anticipative(on: bool) {
    ANTICIPATIVE.store(on, Ordering::Relaxed);
}

/// How many blocks ahead engines put on an interface from now on render (M23); 0, the
/// default, picks by the buffer ([`ripple_engine::ahead::default_depth`]: up to 10.7 ms, four blocks at most).
static ANTICIPATIVE_DEPTH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Sets how many blocks ahead (1 to 8; 0 by the buffer) engines put on an interface from now
/// on render the tracks nothing live reaches.
pub fn set_anticipative_depth(blocks: usize) {
    ANTICIPATIVE_DEPTH.store(blocks, Ordering::Relaxed);
}

/// The depth for an interface at `buffer` frames (a simulated device without one: a block).
fn depth_for(buffer: Option<u32>) -> usize {
    match (ANTICIPATIVE_DEPTH.load(Ordering::Relaxed), buffer) {
        (0, Some(b)) => ripple_engine::ahead::default_depth(b as usize),
        (0, None) => 1,
        (d, _) => d,
    }
}

impl Returning {
    fn new(mut engine: Engine, back: &mpsc::Sender<Engine>, buffer: Option<u32>) -> Self {
        // Its callbacks keep one length: the tracks nothing live reaches go ahead, several
        // blocks deep (fewer while anything is armed or monitoring).
        engine.set_anticipative(ANTICIPATIVE.load(Ordering::Relaxed));
        // The rings sized for the interface's buffer and the depth (M25), here on the control
        // side before the callback has it.
        match buffer {
            Some(b) => engine.size_ahead(depth_for(buffer), b as usize),
            None => engine.set_anticipative_depth(depth_for(buffer)),
        }
        // On an interface: the External and CV devices reach its channels.
        engine.set_interface(true);
        Self {
            engine: Some(engine),
            back: back.clone(),
        }
    }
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

/// The frames of a WASAPI shared-mode callback: Windows' audio engine period (10 ms), which
/// the app can't choose; the engine's rings are sized for it.
pub const WASAPI_PERIOD: u32 = 480;

/// Opens the output (and, when recording, the input) at the standard rate and the asked buffer.
///
/// ASIO runs the interface at 48 kHz itself. WASAPI is opened in shared mode at 48 kHz with
/// Windows' sample-rate conversion on (cpal asks for AUTOCONVERTPCM), so a device that runs at
/// 44.1 or 96 kHz is converted at the edge by Windows and the engine stays at 48 kHz; its
/// callbacks come at Windows' period, whatever buffer was asked for.
pub fn open(
    device: &cpal::Device,
    driver: Driver,
    o: &Options,
    engine: Engine,
    shared: &Arc<Shared>,
    back: &mpsc::Sender<Engine>,
) -> Res<Streams> {
    let (buffer_size, ring_block) = match driver {
        Driver::Wasapi => (BufferSize::Default, WASAPI_PERIOD),
        _ => (BufferSize::Fixed(o.buffer), o.buffer),
    };
    // Held from the start: an open that fails anywhere (a device without the inputs asked
    // for, too) drops it, which sends the engine back for the next try.
    let holder = Returning::new(engine, back, Some(ring_block));
    let out_cfg = device.default_output_config().map_err(|e| e.to_string())?;
    let out = StreamConfig {
        channels: out_cfg.channels(),
        sample_rate: SAMPLE_RATE,
        buffer_size,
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
            buffer_size,
        };
        input_parts = Some((in_cfg.sample_format(), cfg));
    }
    let in_channels = input_parts.as_ref().map_or(0, |(_, c)| c.channels as usize);
    let (ring_tx, ring_rx) = input_ring(o.buffer, in_channels);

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
    ring: rtrb::Producer<f32>,
    shared: &Arc<Shared>,
) -> Res<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut cb = InputCallback::new(ring, shared.clone());
    let e = shared.clone();
    device
        .build_input_stream::<T, _, _>(
            *config,
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                let ts = info.timestamp();
                let lat = ts.callback.saturating_duration_since(ts.capture);
                cb.run(data, lat.as_nanos() as u64);
            },
            move |err| e.error(err),
            None,
        )
        .map_err(|e| e.to_string())
}

fn build_output<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    holder: Returning,
    in_channels: usize,
    ring: rtrb::Consumer<f32>,
    shared: &Arc<Shared>,
) -> Res<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let mut cb = OutputCallback::new(
        holder,
        config.channels as usize,
        in_channels,
        ring,
        shared.clone(),
    );
    let e = shared.clone();
    device
        .build_output_stream::<T, _, _>(
            *config,
            move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
                let ts = info.timestamp();
                let lat = ts.playback.saturating_duration_since(ts.callback);
                cb.run(out, lat.as_nanos() as u64);
            },
            move |err| e.error(err),
            None,
        )
        .map_err(|e| e.to_string())
}

/// The input ring between the input and output callbacks: room for several buffers.
pub fn input_ring(buffer: u32, in_channels: usize) -> (rtrb::Producer<f32>, rtrb::Consumer<f32>) {
    rtrb::RingBuffer::<f32>::new((buffer as usize * 8).max(8192) * in_channels.max(1))
}

/// The input callback's work: the interface's interleaved input into the ring for the output
/// callback. The driver's callback runs it, and so does the loopback device of the simulated
/// hardware tests (`sim` feature), so they test this very code.
pub struct InputCallback {
    ring: rtrb::Producer<f32>,
    shared: Arc<Shared>,
}

impl InputCallback {
    pub fn new(ring: rtrb::Producer<f32>, shared: Arc<Shared>) -> Self {
        Self { ring, shared }
    }

    /// One block of input, `in_latency_ns` after it was captured.
    #[inline]
    pub fn run<T>(&mut self, data: &[T], in_latency_ns: u64)
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        let s = &self.shared;
        s.in_latency_ns.store(in_latency_ns, Ordering::Relaxed);
        if self.ring.slots() < data.len() {
            s.input_gaps.fetch_add(1, Ordering::Relaxed);
            return;
        }
        for &x in data {
            let _ = self.ring.push(<f32 as FromSample<T>>::from_sample_(x));
        }
    }
}

/// The output callback's work: the engine plays a block with this switch's input, and the
/// block goes out interleaved. The driver's callback runs it, and so does the loopback device
/// of the simulated hardware tests (`sim` feature). Its buffers are made here, before audio
/// starts; [`OutputCallback::run`] only reuses them.
pub struct OutputCallback {
    holder: Returning,
    channels: usize,
    in_channels: usize,
    ring: rtrb::Consumer<f32>,
    shared: Arc<Shared>,
    max: usize,
    left: Vec<f32>,
    right: Vec<f32>,
    planar: Vec<f32>,
    pairs: usize,
    ext: Vec<[Vec<f32>; 2]>,
    /// Link Audio coming in, interleaved, before it is split into the planar input.
    link: Vec<f32>,
    /// The interface's channels for devices ([`crate::external`]).
    io: crate::external::Interface,
}

impl OutputCallback {
    fn new(
        holder: Returning,
        channels: usize,
        in_channels: usize,
        ring: rtrb::Consumer<f32>,
        shared: Arc<Shared>,
    ) -> Self {
        let max = holder
            .engine
            .as_ref()
            .map_or(4096, |e| e.config().max_block)
            * 4;
        // The interface's pairs past 1/2 (Ext. Out, Cue Out): 3/4 is pair 1, and so on.
        let pairs = (channels / 2)
            .saturating_sub(1)
            .min(ripple_engine::EXT_PAIRS);
        shared
            .out_channels
            .store(channels as u32, Ordering::Relaxed);
        shared
            .in_channels
            .store(in_channels as u32, Ordering::Relaxed);
        let with_link = link_audio_channel(in_channels) + 2;
        Self {
            holder,
            channels,
            in_channels,
            ring,
            shared,
            max,
            left: vec![0.0f32; max],
            right: vec![0.0f32; max],
            planar: vec![0.0f32; max * with_link],
            pairs,
            ext: (0..pairs)
                .map(|_| [vec![0.0f32; max], vec![0.0f32; max]])
                .collect(),
            link: vec![0.0f32; max * 2],
            io: crate::external::Interface::open(in_channels, channels),
        }
    }

    /// An output callback for `engine` (the simulated devices'): `channels` out, `in_channels`
    /// in through `ring`; the engine goes back through `back` when it is dropped.
    pub fn with_engine(
        engine: Engine,
        back: &mpsc::Sender<Engine>,
        channels: usize,
        in_channels: usize,
        ring: rtrb::Consumer<f32>,
        shared: Arc<Shared>,
    ) -> Self {
        Self::new(
            Returning::new(engine, back, None),
            channels,
            in_channels,
            ring,
            shared,
        )
    }

    /// One block: fills `out` (interleaved), `out_latency_ns` before it is heard.
    #[inline]
    pub fn run<T>(&mut self, out: &mut [T], out_latency_ns: u64)
    where
        T: SizedSample + FromSample<f32>,
    {
        let start = Instant::now();
        flush_denormals();
        let s = &self.shared;
        s.out_latency_ns.store(out_latency_ns, Ordering::Relaxed);
        let Some(engine) = self.holder.engine.as_mut() else {
            return;
        };
        let (channels, in_channels, ring) = (self.channels, self.in_channels, &mut self.ring);
        let frames = (out.len() / channels).min(self.max);
        // One wait deadline for every sandboxed plug-in in this callback.
        ripple_vst3::sandbox::begin_callback(frames);
        // The input for this block, planar. Silence if it hasn't arrived.
        let need = frames * in_channels;
        let have = in_channels > 0 && ring.slots() >= need;
        let planar = &mut self.planar;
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
        // The Tempo Follower's channel.
        if s.follow.on.load(Ordering::Relaxed) {
            if let Some(c) = s.follow_channel.get().filter(|&c| c < in_channels) {
                s.follow
                    .write(planar[c * frames..(c + 1) * frames].iter().copied());
            }
        }
        // Link Audio's channels, past the interface's (silence where the peer's are late).
        let mut channels_in = in_channels;
        if s.link_recv.on.load(Ordering::Relaxed) {
            let lc = link_audio_channel(in_channels);
            planar[need..lc * frames].fill(0.0);
            let got = s.link_recv.read(&mut self.link[..frames * 2]) / 2;
            let (l, r) = planar[lc * frames..(lc + 2) * frames].split_at_mut(frames);
            for f in 0..frames {
                let (a, b) = if f < got {
                    (self.link[2 * f], self.link[2 * f + 1])
                } else {
                    (0.0, 0.0)
                };
                l[f] = a;
                r[f] = b;
            }
            channels_in = lc + 2;
        }
        let input = Input {
            data: &planar[..frames * channels_in],
            channels: channels_in,
            frames,
        };
        s.clock.publish(ClockPoint {
            frame: engine.clock(),
            ns: start.saturating_duration_since(epoch()).as_nanos() as u64,
            block: frames as u32,
            position: engine.position(),
            rolling: engine.rolling(),
        });
        // The input channels devices hear ([`crate::external`]), at this callback's frames.
        let frame0 = engine.clock();
        self.io.before(frame0, input.data, input.channels, frames);
        let (left, right, ext, pairs) =
            (&mut self.left, &mut self.right, &mut self.ext, self.pairs);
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
        // What devices sent to the interface's outputs.
        {
            let (mut l, mut r) = (Some(&mut left[..frames]), Some(&mut right[..frames]));
            let mut ext_it: [[Option<&mut [f32]>; 2]; ripple_engine::EXT_PAIRS] =
                std::array::from_fn(|_| [None, None]);
            for (slot, [el, er]) in ext_it.iter_mut().zip(ext.iter_mut()) {
                *slot = [Some(&mut el[..frames]), Some(&mut er[..frames])];
            }
            self.io.after(frame0, frames, |c| match c {
                0 => l.take(),
                1 => r.take(),
                _ => ext_it.get_mut(c / 2 - 1).and_then(|p| p[c % 2].take()),
            });
        }
        // Link Audio going out: the master, to the peers that asked for it.
        if s.link_send.on.load(Ordering::Relaxed) {
            s.link_send.write((0..frames * 2).map(|i| {
                if i % 2 == 0 {
                    left[i / 2]
                } else {
                    right[i / 2]
                }
            }));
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
        // A callback longer than the engine's largest block (never at the sizes asked for)
        // plays silence past it rather than what the buffer held.
        if let Some(rest) = out.get_mut(frames * channels..) {
            rest.fill(T::EQUILIBRIUM);
        }
        // Waits for sandboxed plug-ins begun from here on (workers rendering ahead) have their
        // own limits again, until the next callback starts.
        ripple_vst3::sandbox::end_callback();
        let ns = start.elapsed().as_nanos() as u64;
        s.callbacks.fetch_add(1, Ordering::Relaxed);
        s.busy_ns.fetch_add(ns, Ordering::Relaxed);
        s.worst_ns.fetch_max(ns, Ordering::Relaxed);
    }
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
