//! What crash isolation costs: the test plug-in (a gain) in the app and in a sandbox, and a Pd
//! gain patch in the app and in a process of its own, at 64 and 128 frames. Each block is timed
//! as the audio interface paces it (a block every period, the callback marked as the desktop's
//! does, so the child has gone back to spinning or to sleep), then back to back. The latency is
//! measured by an impulse: what isolation adds to it, in frames.
//!
//! `cargo run --release -p ripple-native --example isolate_bench`

use ripple_engine::{Plugin, Transport};
use ripple_pd::{Loaded, Stream};
use ripple_vst3::{find, sandbox, Mode, Module};
use std::path::PathBuf;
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

/// Times `BLOCKS` blocks of `n` frames: paced (a block every period, the callback marked) and
/// back to back.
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

fn main() {
    build();
    sandbox::set_host_exe(exe("ripple-plughost"), vec![]);
    ripple_native::pd_host::set_program(exe("ripple-pdhost"), vec![]);
    let path = bundle();
    let module = Module::load(&path).expect("loads");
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
}
