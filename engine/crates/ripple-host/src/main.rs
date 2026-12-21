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
//! The standard setup is ASIO at 48 kHz (build with `--features asio`); WASAPI (Windows' own
//! audio) is the fallback that needs no driver (`--device "WASAPI: Speakers"`). Off Windows it
//! uses the system's default driver, which is for development only.
//!
//! While it plays it prints, once a second, how much of each audio callback the engine used and
//! how many callbacks the driver reported as late (dropouts) and how often it asked for a reset.

use cpal::traits::DeviceTrait;
use ripple_engine::{new, Clip, Command, Config, Controller, Sample, TrackInput, SAMPLE_RATE};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ripple_native::audio::{Audio, NO_DRIVER};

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
    // Every device, in the order the app tries them (ASIO listed without loading a driver);
    // `--device` takes the key shown first (or part of an ASIO driver's name).
    let listed = ripple_native::audio::list();
    if listed.is_empty() {
        return Err(NO_DRIVER.into());
    }
    for l in listed {
        let detail = ripple_native::audio::find(&l.choice)
            .and_then(|(d, _)| d.default_output_config().map_err(|e| e.to_string()))
            .map(|c| {
                format!(
                    "{} ch, {} Hz, {:?}, buffer {:?}",
                    c.channels(),
                    c.sample_rate(),
                    c.sample_format(),
                    c.buffer_size()
                )
            })
            .unwrap_or_else(|e| e);
        println!(
            "  {}{}: {detail}",
            l.choice.label(),
            if l.default { " (Windows default)" } else { "" }
        );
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
        max_latency: 0,
        returns: ripple_engine::RETURNS,
        voices: 16,
        workers: ripple_engine::pool::default_workers(),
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

    let mut audio = Audio::start(
        o.device.as_deref(),
        ripple_native::audio::Options {
            buffer: o.buffer,
            record: o.record.is_some(),
        },
        engine,
    )?;
    let shared = audio.shared.clone();

    let budget_ns = o.buffer as f64 / SAMPLE_RATE as f64 * 1e9;
    let start = Instant::now();
    let mut next_report = start + Duration::from_secs(1);
    while start.elapsed().as_secs_f64() < o.seconds {
        std::thread::sleep(Duration::from_millis(50));
        ctl.collect();
        if audio.poll()? {
            println!("driver asked for a reset: reopened");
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
    drop(audio.stop());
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
