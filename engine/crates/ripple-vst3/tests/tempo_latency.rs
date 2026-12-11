//! Delay compensation for a plug-in whose latency follows the tempo (a tempo-synced
//! look-ahead) and that doesn't say when it changes: the host reads its latency again after it
//! has played at a new tempo, and the engine lines the tracks up again, mid-play.

use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Sample, Slot};
use ripple_vst3::{find, Module, Vst3};
use std::path::PathBuf;
use std::process::Command as Run;
use std::sync::Arc;

/// Builds the test plug-in and lays it out as a .vst3 bundle of its own (so this test's copy
/// keeps its own settings); returns the folder holding it.
fn bundle() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let ok = Run::new(cargo)
        .current_dir(&root)
        .args(["build", "-q", "-p", "ripple-testplug"])
        .status()
        .expect("cargo runs")
        .success();
    assert!(ok, "the test plug-in builds");
    let (lib, arch, ext) = if cfg!(windows) {
        ("ripple_testplug.dll", "x86_64-win", "vst3")
    } else if cfg!(target_os = "macos") {
        ("libripple_testplug.dylib", "MacOS", "")
    } else {
        ("libripple_testplug.so", "x86_64-linux", "so")
    };
    let built = root.join("target/debug").join(lib);
    let dir = std::env::temp_dir().join(format!("ripple-vst3-tempo-{}", std::process::id()));
    let contents = dir.join("Test Gain.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Test Gain");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(&built, &dest).unwrap();
    dir
}

fn click_on(c: &mut Controller, track: usize, id: u32, at: u64) {
    let mut click = vec![0.0; 64];
    // Each track's its own height, so a stray copy shows whose it is.
    click[0] = if track == 1 { 0.5 } else { 1.0 };
    c.send(Command::AddClip {
        track,
        clip: Clip::whole(id, at, Arc::new(Sample::new(click.clone(), click))),
    })
    .unwrap();
}

fn tempo(c: &mut Controller, bpm: f32) {
    c.send(Command::SetTempo {
        bpm,
        beats: 4,
        unit: 4,
        offset: 0,
    })
    .unwrap();
}

/// Plays `frames` from where the engine is, block by block, reading the plug-in's latency
/// after each block as the desktop app does every frame; returns the left channel.
fn play(e: &mut Engine, c: &mut Controller, ctl: &Vst3, frames: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    while out.len() < frames {
        e.process(&mut l, &mut r);
        out.extend_from_slice(&l);
        if ctl.refresh_latency().is_some() {
            c.send(Command::LatencyChanged).unwrap();
        }
        c.collect();
    }
    out
}

fn hits(l: &[f32]) -> Vec<usize> {
    (0..l.len()).filter(|&i| l[i].abs() > 1e-6).collect()
}

#[test]
fn a_tempo_synced_plugin_stays_sample_aligned_across_a_tempo_change() {
    let dir = bundle();
    let module = Module::load(&find(std::slice::from_ref(&dir))[0]).unwrap();
    let cid = module.classes()[0].cid;
    let (mut e, mut c) = new(Config {
        tracks: 2,
        clips_per_track: 4,
        max_block: 256,
        max_latency: 8192,
        ..Config::default()
    });
    let (ctl, proc) = module.instantiate(&cid, 256).unwrap();
    // Tempo-synced: a sixty-fourth note of delay, 1500 frames at 120 bpm, 3000 at 60.
    ctl.set_param(6, 1.0);
    tempo(&mut c, 120.0);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Box::new(proc)),
    })
    .unwrap();
    // The same click on both tracks, twice: once at 120 bpm, once after the tempo halves.
    click_on(&mut c, 0, 1, 20_000);
    click_on(&mut c, 1, 2, 20_000);
    click_on(&mut c, 0, 3, 80_000);
    click_on(&mut c, 1, 4, 80_000);
    c.send(Command::Play).unwrap();
    let first = play(&mut e, &mut c, &ctl, 40_960);
    assert_eq!(c.status().latency(), 1500, "read once it played at 120");
    assert_eq!(hits(&first), [21_500], "the two clicks meet, a 64th late");
    // Mid-play, the tempo halves: the plug-in's delay doubles without a word; the host reads it
    // after the plug-in's first block at 60 and the tracks line up again before the next click.
    tempo(&mut c, 60.0);
    let second = play(&mut e, &mut c, &ctl, 60_000);
    assert_eq!(c.status().latency(), 3000);
    let at: Vec<usize> = hits(&second).iter().map(|i| i + first.len()).collect();
    assert_eq!(at, [83_000], "still one click, sample-aligned");
    let peak = second.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let one = first.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(
        (peak - one).abs() < 1e-6,
        "the whole click, both tracks: {peak} {one}"
    );
    // A tempo it played at before reads nothing new; a steady tempo reads nothing at all.
    assert_eq!(ctl.refresh_latency(), None);
    tempo(&mut c, 60.0);
    let _ = play(&mut e, &mut c, &ctl, 1024);
    assert_eq!(ctl.refresh_latency(), None);
    drop(ctl);
    let _ = std::fs::remove_dir_all(dir);
}
