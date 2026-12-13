//! What crash isolation costs: the test plug-in (a gain) in the app and in a sandbox, and a Pd
//! gain patch in the app and in a process of its own, at 64 and 128 frames. Each block is timed
//! as the audio interface paces it (a block every period, the callback marked as the desktop's
//! does, so the child has gone back to spinning or to sleep), then back to back. The latency is
//! measured by an impulse: what isolation adds to it, in frames.
//!
//! Then a song: 32 tracks each with a clip through the test plug-in, in the app and in
//! sandboxes, played by the engine as the desktop does (workers, tracks rendered ahead), paced
//! like an interface, with 0 to 3 of the machine's cores kept busy by loops (M26: `busy=0,2`
//! picks): the callback's time and the blocks the sandboxes missed (stood in for, M26: the
//! plug-in's own last sound, mirrored).
//!
//! `cargo run --release -p ripple-native --example isolate_bench` (`-- song` for the song
//! alone, `-- song chain` for its armed chain rows alone, `busy=1,3` for those busy cores; `-- song rt` raises the audio thread and the workers as the desktop does: MMCSS on
//! Windows, where the sandboxes' children join it too; on Linux `SCHED_FIFO` for both, so the
//! busy loops compete as a browser playing video does on Windows)

use ripple_engine::{Plugin, Transport};
use ripple_pd::{Loaded, Stream};
use ripple_vst3::{find, sandbox, Mode, Module};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const BLOCKS: usize = 2000;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn build() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    for args in [
        &["-p", "ripple-testplug"][..],
        &["-p", "ripple-vst3", "--bin", "ripple-plughost"],
        &["-p", "ripple-native", "--bin", "ripple-pdhost"],
    ] {
        let ok = std::process::Command::new(&cargo)
            .current_dir(root())
            .args(["build", "-q", "--release"])
            .args(args)
            .status()
            .expect("cargo runs")
            .success();
        assert!(ok, "{args:?} builds");
    }
}

fn exe(name: &str) -> PathBuf {
    root()
        .join("target/release")
        .join(name)
        .with_extension(std::env::consts::EXE_EXTENSION)
}

fn bundle() -> PathBuf {
    let (lib, arch, ext) = if cfg!(windows) {
        ("ripple_testplug.dll", "x86_64-win", "vst3")
    } else {
        ("libripple_testplug.so", "x86_64-linux", "so")
    };
    let dir = std::env::temp_dir().join(format!("ripple-isolate-bench-{}", std::process::id()));
    let contents = dir.join("Test Gain.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Test Gain");
    dest.set_extension(ext);
    std::fs::copy(root().join("target/release").join(lib), &dest).unwrap();
    find(&[dir]).remove(0)
}

/// Mean, 99th percentile and worst of the times, in µs.
fn stats(mut v: Vec<Duration>) -> (f64, f64, f64) {
    v.sort();
    let us = |d: Duration| d.as_secs_f64() * 1e6;
    let mean = v.iter().map(|d| us(*d)).sum::<f64>() / v.len() as f64;
    (mean, us(v[v.len() * 99 / 100]), us(*v.last().unwrap()))
}

/// Times `BLOCKS` blocks of `n` frames: paced (a block every period, the callback marked at its
/// start and end) and back to back (no callback running: an export's or a worker's waits).
fn time(n: usize, mut block: impl FnMut(&mut [f32], &mut [f32])) -> [(f64, f64, f64); 2] {
    let period = Duration::from_secs_f64(n as f64 / 48_000.0);
    let (mut l, mut r) = (vec![0.25f32; n], vec![0.25f32; n]);
    for _ in 0..200 {
        block(&mut l, &mut r);
    }
    let mut paced = Vec::with_capacity(BLOCKS);
    let mut next = Instant::now();
    for _ in 0..BLOCKS {
        next += period;
        while Instant::now() < next {
            std::thread::sleep(Duration::from_micros(100).min(next - Instant::now()));
        }
        sandbox::begin_callback(n);
        let t = Instant::now();
        block(&mut l, &mut r);
        paced.push(t.elapsed());
        sandbox::end_callback();
    }
    let mut busy = Vec::with_capacity(BLOCKS);
    for _ in 0..BLOCKS {
        let t = Instant::now();
        block(&mut l, &mut r);
        busy.push(t.elapsed());
    }
    [stats(paced), stats(busy)]
}

/// The frame an impulse at frame 0 comes out at, through `block`, in blocks of `n`.
fn latency(n: usize, mut block: impl FnMut(&mut [f32], &mut [f32])) -> usize {
    let mut at = 0;
    for b in 0..64 {
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        if b == 0 {
            l[0] = 1.0;
            r[0] = 1.0;
        }
        block(&mut l, &mut r);
        if let Some(i) = l.iter().position(|x| x.abs() > 0.1) {
            return at + i;
        }
        at += n;
    }
    usize::MAX
}

fn row(what: &str, n: usize, [p, b]: [(f64, f64, f64); 2]) {
    println!(
        "{what:34} {n:5}  {:8.1} {:8.1} {:8.1}  {:8.1} {:8.1} {:8.1}",
        p.0, p.1, p.2, b.0, b.1, b.2
    );
}

/// Marks a callback's end, where the sandbox knows of it (M24 referee).
fn end_callback() {
    sandbox::end_callback();
}

/// Mean, 99th, 99.9th percentile and worst of the times, in µs; and how many went over the
/// budget (µs) and over 70% of it.
fn dist(mut v: Vec<f64>, budget: f64) -> (f64, f64, f64, f64, usize, usize) {
    v.sort_by(f64::total_cmp);
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    let over = v.iter().filter(|&&x| x > budget).count();
    let share = v.iter().filter(|&&x| x > budget * 0.7).count();
    (
        mean,
        v[v.len() * 99 / 100],
        v[v.len() * 999 / 1000],
        *v.last().unwrap(),
        over,
        share,
    )
}

/// Linux's real-time class for this thread (`policy` 1, FIFO) or back to the normal one (0).
#[cfg(target_os = "linux")]
fn sched(policy: i32, priority: i32) {
    #[repr(C)]
    struct SchedParam {
        priority: i32,
    }
    extern "C" {
        fn pthread_self() -> usize;
        fn pthread_setschedparam(t: usize, policy: i32, p: *const SchedParam) -> i32;
    }
    let p = SchedParam { priority };
    // SAFETY: this thread's own handle and a valid parameter block.
    let r = unsafe { pthread_setschedparam(pthread_self(), policy, &p) };
    assert_eq!(
        r, 0,
        "real-time scheduling refused (run as root or with rtprio)"
    );
}

/// On Windows the desktop's own: MMCSS "Pro Audio" (the policy back to normal is left alone:
/// the thread only spawns the next song's children, whose priority is their own).
#[cfg(not(target_os = "linux"))]
fn sched(policy: i32, _priority: i32) {
    if policy != 0 {
        ripple_native::audio::worker_init(0);
    }
}

static RT: AtomicBool = AtomicBool::new(false);

/// `tracks` tracks of a clip through the test gain (in sandboxes or in the app) at `n` frames,
/// played as the desktop does (workers, rendered ahead at the default depth), paced: the
/// callback's distribution and the sandboxes' late blocks.
fn song(
    path: &std::path::Path,
    module: &Arc<Module>,
    tracks: usize,
    n: usize,
    (boxed, ahead): (bool, bool),
    busy: usize,
    armed: bool,
) {
    use ripple_engine::{new, Clip, Command, Config, Sample, Slot};
    let info = module.classes().remove(0);
    let workers = ripple_engine::pool::default_workers();
    let (mut engine, mut ctl) = new(Config {
        max_block: n,
        tracks,
        clips_per_track: 1,
        queue: tracks * 8 + 16,
        record_buffer: 4096,
        max_latency: 256,
        returns: ripple_engine::RETURNS,
        voices: 16,
        workers,
    });
    let sample = Arc::new(Sample::new(vec![0.25; 480_000], vec![-0.25; 480_000]));
    let mut controls = Vec::new();
    let mut keep = Vec::new();
    // With `armed`, track 0 monitors its input through four plug-ins in a row (playing in
    // through a chain); every other track has one.
    for t in 0..tracks {
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1, 0, sample.clone()),
        })
        .unwrap();
        let slots = if armed && t == 0 { 4 } else { 1 };
        for slot in 0..slots {
            let plugin: Box<dyn ripple_engine::Plugin> = if boxed {
                let (c, p) = sandbox::spawn(path, info.clone(), n, Mode::Realtime).unwrap();
                controls.push(c);
                Box::new(p)
            } else {
                let (c, p) = module.instantiate_in(&info.cid, n, Mode::Realtime).unwrap();
                keep.push(c);
                Box::new(p)
            };
            ctl.send(Command::SetPlugin {
                track: t,
                slot: Slot::Insert(slot),
                plugin: Some(plugin),
            })
            .unwrap();
        }
    }
    if armed {
        ctl.send(Command::SetTrackInput {
            track: 0,
            input: Some(ripple_engine::TrackInput {
                channel: 0,
                stereo: true,
            }),
        })
        .unwrap();
        ctl.send(Command::SetTrackArm {
            track: 0,
            arm: true,
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    engine.set_anticipative(ahead);
    engine.set_anticipative_depth(ripple_engine::ahead::default_depth(n));
    let stop = Arc::new(AtomicBool::new(false));
    let loops: Vec<_> = (0..busy)
        .map(|_| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut x = 1u64;
                while !stop.load(Ordering::Relaxed) {
                    x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                    std::hint::black_box(x);
                }
            })
        })
        .collect();
    let period = Duration::from_secs_f64(n as f64 / 48_000.0);
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    // A second and a bit: the setup's commands hold the tracks live for a second.
    let warm = 48_000 / n + 50;
    let blocks = 4 * 48_000 / n;
    let mut times = Vec::with_capacity(blocks);
    let mut next = Instant::now();
    let late0: u64 = controls.iter().map(|c| c.late()).sum();
    let mut late_at_warm = late0;
    let mut chain_at_warm = 0;
    let mut runs_at_warm = sandbox::runs();
    let rt = RT.load(Ordering::Relaxed);
    if rt {
        sched(1, 30);
    }
    let mut cpu_at_warm = None;
    for b in 0..warm + blocks {
        next += period;
        while Instant::now() < next {
            std::thread::sleep(Duration::from_micros(100).min(next - Instant::now()));
        }
        if b == warm {
            cpu_at_warm = busy_jiffies().map(|j| (j, Instant::now()));
            runs_at_warm = sandbox::runs();
            late_at_warm = controls.iter().map(|c| c.late()).sum();
            if armed && boxed {
                chain_at_warm = controls[..4].iter().map(|c| c.late()).sum();
            }
        }
        let t = Instant::now();
        sandbox::begin_callback(n);
        engine.process(&mut l, &mut r);
        end_callback();
        if b >= warm {
            times.push(t.elapsed().as_secs_f64() * 1e6);
        }
    }
    if rt {
        sched(0, 0);
    }
    // The cores this process and its sandboxes kept busy while it played, quiet (M25 referee:
    // what a live run's lead spinning for its next block costs).
    let cores = match (cpu_at_warm, busy_jiffies()) {
        (Some((a, at)), Some(b)) if busy == 0 => format!(
            "  cores {:4.2}",
            (b - a) as f64 / jiffies_per_second() / at.elapsed().as_secs_f64()
        ),
        _ => String::new(),
    };
    let runs = sandbox::runs() - runs_at_warm;
    let late: u64 = controls.iter().map(|c| c.late()).sum::<u64>() - late_at_warm;
    let chain_late: u64 = if armed && boxed {
        controls[..4].iter().map(|c| c.late()).sum()
    } else {
        0
    };
    stop.store(true, Ordering::Relaxed);
    for h in loops {
        let _ = h.join();
    }
    let budget = n as f64 * 1000.0 / 48.0;
    let (mean, p99, p999, worst, over, share) = dist(times, budget);
    println!(
        "  {:15} {n:4} {busy:2} busy  {mean:7.1} {p99:7.1} {p999:7.1} {worst:8.1}  over budget {over:4}, over 70% {share:4}  late {late:5} of {} ({:4.1}%){}  ahead {} blocks{cores}",
        match (boxed, ahead) {
            (false, _) => "in app",
            (true, false) => "sandboxed, live",
            (true, true) => "sandboxed",
        },
        blocks as u64 * (tracks as u64 + if armed { 3 } else { 0 }),
        100.0 * late as f64 / (blocks as f64 * (tracks + if armed { 3 } else { 0 }) as f64),
        if armed && boxed {
            format!(
                " (armed chain {} of {}, {runs} blocks as one run)",
                chain_late - chain_at_warm,
                blocks * 4
            )
        } else {
            String::new()
        },
        engine.ahead_stats().tracks,
    );
    drop(engine);
    drop(controls);
}

/// The jiffies this process and its children (the sandboxes) have run so far
/// (`/proc/<pid>/stat`: user and system time), on Linux.
fn busy_jiffies() -> Option<u64> {
    let me = std::process::id();
    // Past the command's name (in parentheses, perhaps with spaces): state, ppid, ... utime is
    // the 12th field after it, stime the 13th.
    let read = |pid: &str| -> Option<(u32, u64)> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let rest: Vec<&str> = stat[stat.rfind(')')? + 2..].split(' ').collect();
        let ppid = rest.get(1)?.parse().ok()?;
        Some((
            ppid,
            rest.get(11)?.parse::<u64>().ok()? + rest.get(12)?.parse::<u64>().ok()?,
        ))
    };
    let mut sum = read("self")?.1;
    for e in std::fs::read_dir("/proc").ok()?.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.bytes().all(|b| b.is_ascii_digit()) {
            if let Some((ppid, t)) = read(&name) {
                if ppid == me {
                    sum += t;
                }
            }
        }
    }
    Some(sum)
}

/// Jiffies a second (`USER_HZ`, 100 on every Linux the bench runs on).
fn jiffies_per_second() -> f64 {
    100.0
}

/// The busy cores to play the song with (M26): `busy=0,1,2,3` (the default), or as given.
fn busy_counts() -> Vec<usize> {
    std::env::args()
        .find_map(|a| {
            a.strip_prefix("busy=")
                .map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect())
        })
        .unwrap_or_else(|| vec![0, 1, 2, 3])
}

fn songs(path: &std::path::Path, module: &Arc<Module>) {
    let tracks = 32;
    let rt = std::env::args().any(|a| a == "rt");
    if rt {
        RT.store(true, Ordering::Relaxed);
        // The children at the same priority (read by the sandbox's child where it knows it).
        std::env::set_var("RIPPLE_CHILD_FIFO", "30");
        ripple_engine::pool::set_thread_init(|_| sched(1, 30));
    }
    println!(
        "a song, {tracks} tracks of a clip through the test gain, {} workers{}, rendered ahead (default depth) unless live, paced; callback µs: mean p99 p99.9 worst",
        ripple_engine::pool::default_workers(),
        if rt { ", real time" } else { "" }
    );
    let only_chain = std::env::args().any(|a| a == "chain");
    let busies = busy_counts();
    for &busy in &busies {
        for n in [64usize, 128] {
            if only_chain {
                break;
            }
            song(path, module, tracks, n, (false, true), busy, false);
            song(path, module, tracks, n, (true, false), busy, false);
            song(path, module, tracks, n, (true, true), busy, false);
        }
    }
    if !only_chain {
        // W7 (M25): what the callback costs with 8, 16 and 32 sandboxed plug-ins (32 above).
        println!("by count, quiet: in app, then sandboxed (ahead)");
        for count in [8usize, 16] {
            for n in [64usize, 128] {
                println!(" {count} tracks:");
                song(path, module, count, n, (false, true), 0, false);
                song(path, module, count, n, (true, true), 0, false);
            }
        }
    }
    println!("the same with track 0 armed, monitoring its input through four plug-ins in a row (every track then one block ahead):");
    for &busy in &busies {
        for n in [64usize, 128] {
            song(path, module, tracks, n, (false, true), busy, true);
            song(path, module, tracks, n, (true, true), busy, true);
        }
    }
}

fn main() {
    build();
    sandbox::set_host_exe(exe("ripple-plughost"), vec![]);
    ripple_native::pd_host::set_program(exe("ripple-pdhost"), vec![]);
    let path = bundle();
    let module = Module::load(&path).expect("loads");
    if std::env::args().any(|a| a == "song") {
        return songs(&path, &module);
    }
    let info = module.classes().remove(0);
    let t = Transport::steady(true, 0, 120.0, 4, 0);
    println!(
        "µs per block: {:>23}  paced (mean, p99, worst)    back to back (mean, p99, worst)",
        "frames"
    );
    for n in [64usize, 128] {
        let (_c, mut here) = module.instantiate_in(&info.cid, n, Mode::Realtime).unwrap();
        let (ctl, mut boxed) = sandbox::spawn(&path, info.clone(), n, Mode::Realtime).unwrap();
        row(
            "VST3 gain, in the app",
            n,
            time(n, |l, r| here.process(&t, &[], l, r)),
        );
        row(
            "VST3 gain, in a sandbox",
            n,
            time(n, |l, r| boxed.process(&t, &[], l, r)),
        );
        let (a, b) = (
            latency(n, |l, r| here.process(&t, &[], l, r)),
            latency(n, |l, r| boxed.process(&t, &[], l, r)),
        );
        println!(
            "  latency: {a} frames in the app, {b} in a sandbox; {} blocks late",
            ctl.late()
        );

        // Four in a row (a live chain): one after another, and as one run (M25: each child
        // hands the block to the next; one round trip).
        let mut four: Vec<_> = (0..4)
            .map(|_| sandbox::spawn(&path, info.clone(), n, Mode::Realtime).unwrap())
            .collect();
        let lost = |four: &[(sandbox::SandboxControl, sandbox::Sandboxed)]| {
            four.iter().map(|(c, _)| c.late()).sum::<u64>()
        };
        row(
            "4 VST3 gains in a row, one by one",
            n,
            time(n, |l, r| {
                for (_, p) in four.iter_mut() {
                    p.process(&t, &[], l, r);
                }
            }),
        );
        let apart = lost(&four);
        println!("  {apart} late");
        let runs = sandbox::runs();
        row(
            "4 VST3 gains in a row, as a run",
            n,
            time(n, |l, r| {
                let [(_, a), (_, b), (_, c), (_, d)] = &mut four[..] else {
                    unreachable!()
                };
                let mut rest: [Option<&mut dyn Plugin>; 3] = [Some(b), Some(c), Some(d)];
                if !a.process_run(&mut rest, &t, l, r) {
                    a.process(&t, &[], l, r);
                    for p in rest.iter_mut().flatten() {
                        p.process(&t, &[], l, r);
                    }
                }
            }),
        );
        println!(
            "  {} of {} blocks as a run; {} late",
            sandbox::runs() - runs,
            2 * BLOCKS + 200,
            lost(&four) - apart
        );
        drop(four);

        let text = ripple_engine::kinds::pd_effect::GAIN_PATCH;
        let mut local = Loaded::load_here(text).unwrap();
        ripple_native::pd_host::set_isolated(true);
        let mut remote = Loaded::load_text(text).unwrap();
        assert!(remote.isolated());
        let (mut s1, mut s2) = (Stream::default(), Stream::default());
        row(
            "Pd gain patch, in the app",
            n,
            time(n, |l, r| s1.process(Some(&mut local), l, r)),
        );
        row(
            "Pd gain patch, isolated",
            n,
            time(n, |l, r| s2.process(Some(&mut remote), l, r)),
        );
        let (mut s1, mut s2) = (Stream::default(), Stream::default());
        let (a, b) = (
            latency(n, |l, r| s1.process(Some(&mut local), l, r)),
            latency(n, |l, r| s2.process(Some(&mut remote), l, r)),
        );
        println!("  latency: {a} frames in the app, {b} isolated");
        ripple_native::pd_host::set_isolated(false);
        drop(remote);
        drop(ctl);
    }
    songs(&path, &module);
}
