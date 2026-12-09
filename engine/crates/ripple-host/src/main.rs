//! ripple-host: plays Ripple's engine through the audio interface.
//!
//!   ripple-host devices
//!   ripple-host play [--buffer 128] [--seconds 10] FILE.wav...   each file on its own track
//!   ripple-host play [--buffer 128] --demo 32                    32 tracks of test tones
//!
//! The standard setup is ASIO at 48 kHz (build with `--features asio`). Without the feature it
//! uses the system's default driver, which is for development only.
//!
//! While it plays it prints, once a second, how much of each audio callback the engine used and
//! how many callbacks the driver reported as late (dropouts) and how often it asked for a reset.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use ripple_engine::{new, Clip, Command, Config, Controller, Sample, SAMPLE_RATE};
use std::sync::atomic::{AtomicU64, Ordering};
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
        Some("play") => play(&args[1..]),
        _ => Err("usage: ripple-host devices | play [--buffer N] [--seconds S] (--demo TRACKS | FILE.wav...)".into()),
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
}

fn options(args: &[String]) -> Res<Options> {
    let mut o = Options {
        buffer: 128,
        seconds: 10.0,
        demo: None,
        files: vec![],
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
            f => o.files.push(f.to_string()),
        }
    }
    if o.demo.is_none() && o.files.is_empty() {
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

/// Timings shared between the audio callback and the reporting loop.
#[derive(Default)]
struct Timing {
    callbacks: AtomicU64,
    busy_ns: AtomicU64,
    worst_ns: AtomicU64,
    /// Callbacks the driver reported as overloaded (an audible dropout).
    late: AtomicU64,
    /// Times the driver asked for the stream to be reopened (ASIO reset/resync requests). Not a
    /// dropout by itself; the app layer reopens the device on these.
    resets: AtomicU64,
}

fn play(args: &[String]) -> Res<()> {
    let o = options(args)?;
    let samples: Vec<Sample> = match o.demo {
        Some(n) => (0..n)
            .map(|i| tone(110.0 * (1.0 + i as f32 * 0.25), o.seconds))
            .collect(),
        None => o.files.iter().map(|f| load_wav(f)).collect::<Res<_>>()?,
    };
    let tracks = samples.len();
    let (engine, mut ctl) = new(Config {
        max_block: 4096,
        tracks,
        clips_per_track: 16,
        queue: tracks * 4 + 16,
    });
    for (t, s) in samples.into_iter().enumerate() {
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(0, 0, Arc::new(s)),
        })
        .map_err(|_| "queue full")?;
        let pan = if tracks > 1 {
            t as f32 / (tracks - 1) as f32 * 1.6 - 0.8
        } else {
            0.0
        };
        ctl.send(Command::SetTrackPan { track: t, pan })
            .map_err(|_| "queue full")?;
    }
    ctl.send(Command::Play).map_err(|_| "queue full")?;

    let host = host();
    let device = host
        .default_output_device()
        .or_else(|| host.output_devices().ok()?.next())
        .ok_or(NO_DRIVER)?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let config = StreamConfig {
        channels: supported.channels(),
        sample_rate: SAMPLE_RATE,
        buffer_size: BufferSize::Fixed(o.buffer),
    };
    let name = device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_default();
    println!(
        "{name}: {} ch at {SAMPLE_RATE} Hz, {} frame buffer ({:.2} ms), {:?}",
        config.channels,
        o.buffer,
        o.buffer as f64 / SAMPLE_RATE as f64 * 1e3,
        supported.sample_format()
    );

    let timing = Arc::new(Timing::default());
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &config, engine, timing.clone()),
        SampleFormat::I32 => build::<i32>(&device, &config, engine, timing.clone()),
        SampleFormat::I16 => build::<i16>(&device, &config, engine, timing.clone()),
        f => return Err(format!("unsupported sample format {f}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    report(&mut ctl, &timing, o.buffer, o.seconds);
    Ok(())
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut engine: ripple_engine::Engine,
    timing: Arc<Timing>,
) -> Res<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    // Allocated here, before audio starts; the callback only reuses them.
    let max = engine.config().max_block * 4;
    let mut left = vec![0.0f32; max];
    let mut right = vec![0.0f32; max];
    let t = timing.clone();
    device
        .build_output_stream(
            *config,
            move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
                let start = Instant::now();
                let frames = (out.len() / channels).min(max);
                engine.process(&mut left[..frames], &mut right[..frames]);
                for (i, frame) in out.chunks_mut(channels).take(frames).enumerate() {
                    for (c, s) in frame.iter_mut().enumerate() {
                        *s = T::from_sample(match c {
                            0 => left[i],
                            1 => right[i],
                            _ => 0.0,
                        });
                    }
                }
                let ns = start.elapsed().as_nanos() as u64;
                t.callbacks.fetch_add(1, Ordering::Relaxed);
                t.busy_ns.fetch_add(ns, Ordering::Relaxed);
                t.worst_ns.fetch_max(ns, Ordering::Relaxed);
            },
            move |e| {
                match e.kind() {
                    ErrorKind::StreamInvalidated => timing.resets.fetch_add(1, Ordering::Relaxed),
                    _ => timing.late.fetch_add(1, Ordering::Relaxed),
                };
                eprintln!("audio: {e}");
            },
            None,
        )
        .map_err(|e| e.to_string())
}

fn report(ctl: &mut Controller, timing: &Timing, buffer: u32, seconds: f64) {
    let budget_ns = buffer as f64 / SAMPLE_RATE as f64 * 1e9;
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_secs(1));
        ctl.collect();
        let n = timing.callbacks.swap(0, Ordering::Relaxed).max(1);
        let mean = timing.busy_ns.swap(0, Ordering::Relaxed) as f64 / n as f64;
        let worst = timing.worst_ns.swap(0, Ordering::Relaxed) as f64;
        let [l, r] = ctl.status().take_master_peak();
        println!(
            "{:>6.1}s  load {:>5.1}%  worst {:>5.1}%  late {}  resets {}  peak L {:.2} R {:.2}",
            ctl.status().position() as f64 / SAMPLE_RATE as f64,
            mean / budget_ns * 100.0,
            worst / budget_ns * 100.0,
            timing.late.load(Ordering::Relaxed),
            timing.resets.load(Ordering::Relaxed),
            l,
            r
        );
    }
}
