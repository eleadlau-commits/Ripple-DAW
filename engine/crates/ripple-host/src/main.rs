//! ripple-host: plays Ripple's engine through the audio interface.
//!
//!   ripple-host devices
//!   ripple-host plugins [FOLDER...]       the VST3 plug-ins installed (or in the folders)
//!   ripple-host play [--buffer 128] [--seconds 10] FILE.wav...   each file on its own track
//!   ripple-host play [--buffer 128] --demo 32                    32 tracks of test tones
//!   ripple-host record [--input 1|1-2] [--out takes] [--demo 4 | FILE.wav...]
//!       plays the backing (if any) and records input 1 (or the pair 1-2) to a 48 kHz 32-bit
//!       WAV in the out folder, lined up for the interface's latency
//!   --fx NAME (play and record, any number of times): that VST3 effect on every track, found
//!       by part of its name in the standard VST3 folder
//!
//! The standard setup is ASIO at 48 kHz (build with `--features asio`). Without the feature it
//! uses the system's default driver, which is for development only.
//!
//! While it plays it prints, once a second, how much of each audio callback the engine used and
//! how many callbacks the driver reported as late (dropouts) and how often it asked for a reset.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use ripple_engine::{
    new, Clip, Command, Config, Controller, Engine, Input, Sample, TrackInput, SAMPLE_RATE,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn host() -> cpal::Host {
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("devices") => devices(),
        Some("plugins") => plugins(&args[1..]),
        Some("play") => options(&args[1..], false).and_then(run),
        Some("record") => options(&args[1..], true).and_then(run),
        _ => Err("usage: ripple-host devices | play [--device NAME] [--buffer N] [--seconds S] (--demo TRACKS | FILE.wav...) | record [--input 1|1-2] [--out DIR] [--buffer N] [--seconds S] [--demo TRACKS | FILE.wav...] | plugins [FOLDER...]; play and record take --fx NAME".into()),
    };
    if let Err(e) = result {
        eprintln!("ripple-host: {e}");
        std::process::exit(1);
    }
}

type Res<T> = Result<T, String>;

const NO_DRIVER: &str = "no ASIO driver found. Install your audio interface's own driver from its \
maker's website (it includes ASIO), or ASIO4ALL (asio4all.org) for built-in sound, then run \
`ripple-host devices` again";

/// Lists the VST3 plug-ins in the standard folder (or the folders given).
fn plugins(folders: &[String]) -> Res<()> {
    let folders: Vec<std::path::PathBuf> = if folders.is_empty() {
        ripple_vst3::standard_folders()
    } else {
        folders.iter().map(Into::into).collect()
    };
    let found = ripple_vst3::find(&folders);
    if found.is_empty() {
        println!("no VST3 plug-ins in {folders:?}");
    }
    for path in found {
        match ripple_vst3::Module::load(&path) {
            Ok(m) => {
                for c in m.classes() {
                    let kind = if c.is_instrument() {
                        "instrument"
                    } else {
                        "effect"
                    };
                    println!(
                        "{:<32} {:<20} {kind:<10} {}",
                        c.name,
                        c.vendor,
                        path.display()
                    );
                }
            }
            Err(e) => println!("could not open: {e}"),
        }
    }
    Ok(())
}

/// Finds an installed VST3 effect by part of its name.
fn find_fx(name: &str) -> Res<(Arc<ripple_vst3::Module>, ripple_vst3::ClassInfo)> {
    for path in ripple_vst3::find(&ripple_vst3::standard_folders()) {
        let Ok(m) = ripple_vst3::Module::load(&path) else {
            continue;
        };
        if let Some(c) = m
            .classes()
            .into_iter()
            .find(|c| !c.is_instrument() && c.name.to_lowercase().contains(name))
        {
            return Ok((m, c));
        }
    }
    Err(format!(
        "no installed VST3 effect named like '{name}' (see ripple-host plugins)"
    ))
}

fn devices() -> Res<()> {
    let host = host();
    println!("host: {:?}", host.id());
    let mut found = false;
    for d in host.output_devices().map_err(|e| e.to_string())? {
        found = true;
        let name = d
            .description()
            .map(|x| x.name().to_string())
            .unwrap_or_else(|_| "?".into());
        let id = d.id().map(|x| x.to_string()).unwrap_or_default();
        match d.default_output_config() {
            Ok(c) => println!(
                "  {name} [{id}]: {} ch, {} Hz, {:?}, buffer {:?}",
                c.channels(),
                c.sample_rate(),
                c.sample_format(),
                c.buffer_size()
            ),
            Err(e) => println!("  {name} [{id}]: {e}"),
        }
    }
    if !found {
        return Err(NO_DRIVER.into());
    }
    Ok(())
}

struct Options {
    buffer: u32,
    seconds: f64,
    demo: Option<usize>,
    files: Vec<String>,
    /// Recording: the input to record (from 0) and where the takes go.
    record: Option<TrackInput>,
    out: std::path::PathBuf,
    /// Part of a driver's name, to pick one when several are installed.
    device: Option<String>,
    /// VST3 effects (part of their names) to put on every track.
    fx: Vec<String>,
}

/// "1" is input 1 (mono), "1-2" the pair 1 and 2. Numbered from 1, like the interface's labels.
fn parse_input(s: &str) -> Res<TrackInput> {
    let bad = || format!("--input takes a channel like 1, or a pair like 1-2 (got {s})");
    let (a, b) = match s.split_once('-') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    let a: u16 = a.trim().parse().map_err(|_| bad())?;
    if a == 0 {
        return Err(bad());
    }
    match b {
        None => Ok(TrackInput {
            channel: a - 1,
            stereo: false,
        }),
        Some(b) if b.trim().parse::<u16>().ok() == Some(a + 1) => Ok(TrackInput {
            channel: a - 1,
            stereo: true,
        }),
        Some(_) => Err(bad()),
    }
}

fn options(args: &[String], record: bool) -> Res<Options> {
    let mut o = Options {
        buffer: 128,
        seconds: 10.0,
        demo: None,
        files: vec![],
        record: record.then_some(TrackInput {
            channel: 0,
            stereo: false,
        }),
        out: "takes".into(),
        device: None,
        fx: vec![],
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match a.as_str() {
            "--buffer" => {
                o.buffer = value("--buffer")?
                    .parse()
                    .map_err(|_| "--buffer takes a number of frames")?
            }
            "--seconds" => {
                o.seconds = value("--seconds")?
                    .parse()
                    .map_err(|_| "--seconds takes a number")?
            }
            "--demo" => {
                o.demo = Some(
                    value("--demo")?
                        .parse()
                        .map_err(|_| "--demo takes a number of tracks")?,
                )
            }
            "--device" => o.device = Some(value("--device")?.to_lowercase()),
            "--fx" => o.fx.push(value("--fx")?.to_lowercase()),
            "--input" if record => o.record = Some(parse_input(value("--input")?)?),
            "--out" if record => o.out = value("--out")?.into(),
            f => o.files.push(f.to_string()),
        }
    }
    if !record && o.demo.is_none() && o.files.is_empty() {
        return Err("give WAV files to play, or --demo TRACKS".into());
    }
    Ok(o)
}

/// Reads a WAV file in the standard setup's rate. Other rates are refused: Ripple converts audio
/// to 48 kHz when it is imported, so the engine never resamples.
fn load_wav(path: &str) -> Res<Sample> {
    let mut r = hound::WavReader::open(path).map_err(|e| format!("{path}: {e}"))?;
    let spec = r.spec();
    if spec.sample_rate != SAMPLE_RATE {
        return Err(format!(
            "{path}: {} Hz; Ripple's standard is {SAMPLE_RATE} Hz (convert it on import)",
            spec.sample_rate
        ));
    }
    let data: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<_, _>>()
        }
    }
    .map_err(|e| format!("{path}: {e}"))?;
    let ch = spec.channels as usize;
    let left: Vec<f32> = data.chunks(ch).map(|f| f[0]).collect();
    let right: Vec<f32> = data
        .chunks(ch)
        .map(|f| f[if ch > 1 { 1 } else { 0 }])
        .collect();
    Ok(Sample::new(left, right))
}

fn tone(freq: f32, seconds: f64) -> Sample {
    let n = (seconds * SAMPLE_RATE as f64) as usize;
    let w = 2.0 * std::f32::consts::PI * freq / SAMPLE_RATE as f32;
    let data: Vec<f32> = (0..n).map(|i| (i as f32 * w).sin() * 0.02).collect();
    Sample::new(data.clone(), data)
}

/// What the audio callbacks and the control loop share. Atomics only.
#[derive(Default)]
struct Shared {
    callbacks: AtomicU64,
    busy_ns: AtomicU64,
    worst_ns: AtomicU64,
    /// Callbacks the driver reported as overloaded (an audible dropout).
    late: AtomicU64,
    /// Times the driver asked for the stream to be reopened (ASIO reset/resync requests).
    resets: AtomicU64,
    /// Set by a reset request; the control loop reopens the device.
    reopen: AtomicBool,
    /// Blocks where the input had not arrived in time (or overflowed) and silence was used.
    input_gaps: AtomicU64,
    /// The interface's latencies as the driver reports them, in nanoseconds.
    in_latency_ns: AtomicU64,
    out_latency_ns: AtomicU64,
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
    fn record_offset(&self) -> u64 {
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
struct Streams {
    _output: cpal::Stream,
    _input: Option<cpal::Stream>,
}

fn run(o: Options) -> Res<()> {
    let mut samples: Vec<Sample> = match o.demo {
        Some(n) => (0..n)
            .map(|i| tone(110.0 * (1.0 + i as f32 * 0.25), o.seconds))
            .collect(),
        None => o.files.iter().map(|f| load_wav(f)).collect::<Res<_>>()?,
    };
    let backing = samples.len();
    let record_track = o.record.map(|_| backing);
    let tracks = backing + record_track.map_or(0, |_| 1);
    let (engine, mut ctl) = new(Config {
        max_block: 4096,
        tracks: tracks.max(1),
        clips_per_track: 16,
        queue: tracks * (4 + ripple_engine::INSERTS) + 16,
        record_buffer: 16 * SAMPLE_RATE as usize,
    });
    for (t, s) in samples.drain(..).enumerate() {
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(0, 0, Arc::new(s)),
        })
        .map_err(|_| "queue full")?;
        let pan = if backing > 1 {
            t as f32 / (backing - 1) as f32 * 1.6 - 0.8
        } else {
            0.0
        };
        ctl.send(Command::SetTrackPan { track: t, pan })
            .map_err(|_| "queue full")?;
    }
    if let (Some(track), Some(input)) = (record_track, o.record) {
        ctl.send(Command::SetTrackInput {
            track,
            input: Some(input),
        })
        .map_err(|_| "queue full")?;
        ctl.send(Command::SetTrackArm { track, arm: true })
            .map_err(|_| "queue full")?;
        ctl.send(Command::SetRecording(true))
            .map_err(|_| "queue full")?;
    }
    // VST3 effects: one of each on every track. The control halves stay here while it plays.
    let mut fx_controls = Vec::new();
    for (slot, name) in o.fx.iter().enumerate().take(ripple_engine::INSERTS) {
        let (module, class) = find_fx(name)?;
        println!("{} on every track", class.name);
        for track in 0..tracks {
            let (control, processor) = module
                .instantiate(&class.cid, 4096)
                .map_err(|e| e.to_string())?;
            ctl.send(Command::SetPlugin {
                track,
                slot: ripple_engine::Slot::Insert(slot),
                plugin: Some(Box::new(processor)),
            })
            .map_err(|_| "queue full")?;
            fx_controls.push(control);
        }
    }
    ctl.send(Command::Play).map_err(|_| "queue full")?;

    let host = host();
    let device = pick_device(&host, o.device.as_deref())?;
    let shared = Arc::new(Shared::default());
    let (back_tx, back_rx) = mpsc::channel();
    let mut streams = Some(open(&device, &o, engine, &shared, &back_tx)?);

    let budget_ns = o.buffer as f64 / SAMPLE_RATE as f64 * 1e9;
    let start = Instant::now();
    let mut next_report = start + Duration::from_secs(1);
    while start.elapsed().as_secs_f64() < o.seconds {
        std::thread::sleep(Duration::from_millis(50));
        ctl.collect();
        if shared.reopen.swap(false, Ordering::Relaxed) {
            drop(streams.take()); // the engine comes back through back_rx
            let engine = back_rx
                .recv_timeout(Duration::from_secs(2))
                .map_err(|_| "the driver kept the engine after a reset")?;
            println!("driver asked for a reset: reopening");
            streams = Some(open(&device, &o, engine, &shared, &back_tx)?);
        }
        if Instant::now() >= next_report {
            next_report += Duration::from_secs(1);
            let n = shared.callbacks.swap(0, Ordering::Relaxed).max(1);
            let mean = shared.busy_ns.swap(0, Ordering::Relaxed) as f64 / n as f64;
            let worst = shared.worst_ns.swap(0, Ordering::Relaxed) as f64;
            let [l, r] = ctl.status().take_master_peak();
            let mut line = format!(
                "{:>6.1}s  load {:>5.1}%  worst {:>5.1}%  late {}  resets {}  peak L {:.2} R {:.2}",
                ctl.status().position() as f64 / SAMPLE_RATE as f64,
                mean / budget_ns * 100.0,
                worst / budget_ns * 100.0,
                shared.late.load(Ordering::Relaxed),
                shared.resets.load(Ordering::Relaxed),
                l,
                r
            );
            if let Some(track) = record_track {
                line += &format!(
                    "  input {:.2}  gaps {}",
                    ctl.status().take_track_peak(track),
                    shared.input_gaps.load(Ordering::Relaxed)
                );
            }
            println!("{line}");
        }
    }
    ctl.send(Command::Stop).map_err(|_| "queue full")?;
    std::thread::sleep(Duration::from_millis(100));
    drop(streams);
    if record_track.is_some() {
        ctl.set_record_offset(shared.record_offset());
        save_takes(&mut ctl, &o, shared.record_offset())?;
    }
    Ok(())
}

fn save_takes(ctl: &mut Controller, o: &Options, offset: u64) -> Res<()> {
    let recs = ctl.take_recordings();
    if ctl.status().record_dropped() > 0 {
        eprintln!(
            "warning: {} recorded blocks were lost",
            ctl.status().record_dropped()
        );
    }
    if recs.is_empty() {
        return Err("nothing was recorded".into());
    }
    std::fs::create_dir_all(&o.out).map_err(|e| format!("{}: {e}", o.out.display()))?;
    let stereo = o.record.is_some_and(|i| i.stereo);
    for rec in recs {
        let mut n = 1;
        let path = loop {
            let p = o.out.join(format!("take-{n}.wav"));
            if !p.exists() {
                break p;
            }
            n += 1;
        };
        write_wav(&path, &rec.sample, stereo)?;
        println!(
            "recorded {:.2} s to {} (starts at {:.3} s; moved {:.2} ms earlier for latency)",
            rec.sample.frames() as f64 / SAMPLE_RATE as f64,
            path.display(),
            rec.start as f64 / SAMPLE_RATE as f64,
            offset as f64 / SAMPLE_RATE as f64 * 1e3
        );
    }
    Ok(())
}

/// Writes the standard setup's project audio: WAV, 48 kHz, 32-bit float.
fn write_wav(path: &std::path::Path, s: &Sample, stereo: bool) -> Res<()> {
    let spec = hound::WavSpec {
        channels: if stereo { 2 } else { 1 },
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let err = |e: hound::Error| format!("{}: {e}", path.display());
    let mut w = hound::WavWriter::create(path, spec).map_err(err)?;
    for i in 0..s.left.len() {
        w.write_sample(s.left[i]).map_err(err)?;
        if stereo {
            w.write_sample(s.right[i]).map_err(err)?;
        }
    }
    w.finalize().map_err(err)
}

/// The driver named (by part of its name), else the default, else the first there is.
fn pick_device(host: &cpal::Host, name: Option<&str>) -> Res<cpal::Device> {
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
            .ok_or_else(|| {
                format!("no driver named like \"{want}\"; `ripple-host devices` lists them")
            }),
        None => Ok(host
            .default_output_device()
            .unwrap_or_else(|| devices.into_iter().next().expect("not empty"))),
    }
}

/// Opens the output (and, when recording, the input) at the standard rate and the asked buffer.
fn open(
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
    if o.record.is_some() {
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
    let input = match input_parts {
        None => None,
        Some((format, cfg)) => Some(match format {
            SampleFormat::F32 => build_input::<f32>(device, &cfg, ring_tx, shared),
            SampleFormat::I32 => build_input::<i32>(device, &cfg, ring_tx, shared),
            SampleFormat::I16 => build_input::<i16>(device, &cfg, ring_tx, shared),
            f => return Err(format!("unsupported input sample format {f}")),
        }?),
    };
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
    let s = shared.clone();
    let e = shared.clone();
    device
        .build_output_stream::<T, _, _>(
            *config,
            move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
                let start = Instant::now();
                let ts = info.timestamp();
                let lat = ts.playback.saturating_duration_since(ts.callback);
                s.out_latency_ns
                    .store(lat.as_nanos() as u64, Ordering::Relaxed);
                let Some(engine) = holder.engine.as_mut() else {
                    return;
                };
                let frames = (out.len() / channels).min(max);
                // The input for this block, planar. Silence if it hasn't arrived.
                let need = frames * in_channels;
                let have = in_channels > 0 && ring.slots() >= need;
                if in_channels > 0 {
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
                engine.process_with_input(input, &mut left[..frames], &mut right[..frames]);
                for (i, frame) in out.chunks_mut(channels).take(frames).enumerate() {
                    for (c, x) in frame.iter_mut().enumerate() {
                        *x = T::from_sample(match c {
                            0 => left[i],
                            1 => right[i],
                            _ => 0.0,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_are_numbered_from_one() {
        assert_eq!(
            parse_input("1").unwrap(),
            TrackInput {
                channel: 0,
                stereo: false
            }
        );
        assert_eq!(
            parse_input("3-4").unwrap(),
            TrackInput {
                channel: 2,
                stereo: true
            }
        );
        assert!(parse_input("0").is_err());
        assert!(parse_input("1-3").is_err());
        assert!(parse_input("x").is_err());
    }

    #[test]
    fn takes_are_written_as_48k_float_wav() {
        let dir = std::env::temp_dir().join(format!("ripple-take-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.wav");
        write_wav(&path, &Sample::new(vec![0.25; 10], vec![-0.5; 10]), true).unwrap();
        let back = load_wav(path.to_str().unwrap()).unwrap();
        assert_eq!(back.left, vec![0.25; 10]);
        assert_eq!(back.right, vec![-0.5; 10]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
