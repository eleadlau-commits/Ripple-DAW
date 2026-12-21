//! The page's messages drive the engine as they do in the browser.

use ripple_native::{config, Backend, Msg};
use serde_json::json;

/// A controller the MIDI callback heard: channel, kind, number, value.
type Heard = (u8, ripple_engine::EventKind, u8, f32);

fn msg(v: serde_json::Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

#[test]
fn a_clip_plays_and_the_status_reports_it() {
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 48_000], vec![0.5; 48_000]);
    for m in [
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 48000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
        json!({ "type": "gain", "track": 0, "gain": 1 }),
        json!({ "type": "pan", "track": 0, "pan": 0 }),
        json!({ "type": "mute", "track": 0, "on": false }),
        json!({ "type": "tempo", "bpm": 120, "beats": 4, "offset": 0 }),
        json!({ "type": "play" }),
    ] {
        assert!(b.handle(msg(m)).is_none());
    }
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for _ in 0..4 {
        engine.process(&mut l, &mut r);
    }
    assert!(l[200] > 0.3, "{}", l[200]);
    let s = b.status();
    assert_eq!(s["position"], 1024);
    assert_eq!(s["playing"], true);
    assert!(s["peaks"][0].as_f64().unwrap() > 0.3);
    assert!(s["master"][0].as_f64().unwrap() > 0.3);
    // 1024 frames is too little for a loudness block: unmeasured goes as null, not infinity.
    assert!(s["loudness"][0].is_null() && s["masterReductions"][1].is_number());
    assert!(s["spectrum"].is_null(), "no spectrum unless asked");
    b.handle(msg(json!({ "type": "spectrum", "on": true })));
    let bands = b.status()["spectrum"].as_array().unwrap().len();
    assert_eq!(bands, ripple_engine::master::BANDS);
    // A seek's seq is told only once the engine has moved there (gaps-found 6): a status
    // read before then has the old position, and the page skips it rather than snapping back.
    b.handle(msg(json!({ "type": "seek", "frame": 4800, "seq": 3 })));
    let s = b.status();
    assert_eq!(
        (s["seq"].as_u64(), s["position"].as_u64()),
        (Some(0), Some(1024))
    );
    engine.process(&mut l, &mut r);
    let s = b.status();
    assert_eq!(s["seq"], 3);
    assert_eq!(s["position"], 4800 + 256, "the seek, then one block played");
    // A tempo change that moves the playhead (`timing` with a seq) the same way.
    b.handle(msg(json!({ "type": "timing", "bpm": 90, "beats": 4, "offset": 0, "points": [], "meters": [], "keep": true, "seq": 4 })));
    assert_eq!(b.status()["seq"], 3);
    engine.process(&mut l, &mut r);
    assert_eq!(b.status()["seq"], 4);
}

/// The CPU meters in the status (cpumeter.js reads them): the engine's load, each track's
/// Performance Impact, and the watched lane's devices.
#[test]
fn the_status_carries_the_cpu_meters() {
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.3; 96_000], vec![0.3; 96_000]);
    for m in [
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 96000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
        json!({ "type": "play" }),
    ] {
        assert!(b.handle(msg(m)).is_none());
    }
    let s = b.status();
    assert!(
        s["cpu"]["row"].is_null() && s["cpu"]["watch"].is_null(),
        "no row unless watched"
    );
    assert!(b
        .handle(msg(json!({ "type": "cpuwatch", "lane": 0 })))
        .is_none());
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for _ in 0..3 {
        for _ in 0..16 {
            engine.process(&mut l, &mut r);
        }
        b.status();
    }
    let s = b.status();
    let cpu = &s["cpu"];
    assert!(cpu["load"].as_f64().unwrap() > 0.0, "{cpu}");
    assert_eq!(cpu["tracks"].as_array().unwrap().len(), config(256).tracks);
    assert_eq!(
        cpu["returns"].as_array().unwrap().len(),
        ripple_engine::RETURNS
    );
    assert!(cpu["master"].is_number());
    assert_eq!(cpu["watch"], 0);
    assert_eq!(
        cpu["row"].as_array().unwrap().len(),
        ripple_engine::cpu::ROW
    );
    b.handle(msg(json!({ "type": "cpuwatch", "lane": null })));
    assert!(b.status()["cpu"]["row"].is_null());
}

#[test]
fn a_track_switched_off_is_silent_and_back_on_plays() {
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 96_000], vec![0.5; 96_000]);
    for m in [
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 96000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
        json!({ "type": "active", "track": 0, "on": false }),
        json!({ "type": "play" }),
    ] {
        assert!(b.handle(msg(m)).is_none());
    }
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for _ in 0..8 {
        engine.process(&mut l, &mut r);
        assert!(l.iter().all(|&x| x == 0.0), "silent while off");
    }
    b.handle(msg(json!({ "type": "active", "track": 0, "on": true })));
    for _ in 0..4 {
        engine.process(&mut l, &mut r);
    }
    assert!(l[200] > 0.3, "plays again: {}", l[200]);
}

#[test]
fn every_message_the_page_sends_is_understood() {
    let (mut b, mut engine) = Backend::new(config(128));
    let synth = json!({ "osc1": "saw", "osc2": "square", "semis": 0, "cents": 7, "mix": 0.5, "sub": 0, "cutoff": 2000, "resonance": 0.2, "filterEnv": 0.5, "velocityFilter": 0.3, "amp": { "attack": 5, "decay": 200, "sustain": 0.7, "release": 300 }, "filter": { "attack": 5, "decay": 300, "sustain": 0.3, "release": 300 }, "gain": -6 });
    for m in [
        json!({ "type": "free", "sample": 9 }),
        json!({ "type": "remove", "track": 0, "clip": 1 }),
        json!({ "type": "move", "track": 0, "clip": 1, "start": 10 }),
        json!({ "type": "clear" }),
        json!({ "type": "stop" }),
        json!({ "type": "master", "gain": 0.8 }),
        json!({ "type": "solo", "track": 1, "on": true }),
        json!({ "type": "active", "track": 1, "on": false }),
        json!({ "type": "active", "track": 1, "on": true }),
        json!({ "type": "input", "track": 1, "channel": 0, "stereo": true }),
        json!({ "type": "input", "track": 1, "channel": -1 }),
        json!({ "type": "arm", "track": 1, "on": true }),
        json!({ "type": "monitor", "track": 1, "mode": "in" }),
        json!({ "type": "record", "on": false }),
        json!({ "type": "offset", "frames": 240 }),
        json!({ "type": "loop", "start": 0, "end": 96000 }),
        json!({ "type": "tempomap", "offset": 0, "points": [[0, 120, 1], [8, 90, 0]], "meters": [[2, 3]] }),
        json!({ "type": "tempomap", "offset": 0, "points": [] }),
        json!({ "type": "metronome", "on": true }),
        json!({ "type": "countin", "frames": 0 }),
        json!({ "type": "fx", "track": 0, "sends": [0.5, 0], "eq": { "on": true, "cut": 80, "lowFreq": 120, "low": 2, "midFreq": 1000, "mid": -3, "midQ": 1, "highFreq": 8000, "high": 1 }, "comp": { "on": true, "threshold": -18, "ratio": 4, "attack": 10, "release": 100, "knee": 6, "makeup": 2 } }),
        json!({ "type": "returns", "list": [{ "gain": 1, "pan": 0, "mute": false }, { "gain": 1, "pan": 0, "mute": false }] }),
        json!({ "type": "fx", "track": 0x1000, "effects": { "reverb": [1, 0.5, 0.5, 1, 10, 1] } }),
        json!({ "type": "fx", "track": 0x1001, "effects": { "delay": [1, 1, 0.75, 375, 0.4, 1, 6000, 0.5] } }),
        json!({ "type": "instrument", "track": 2, "synth": synth }),
        json!({ "type": "midi", "track": 2, "clip": 4, "start": 0, "len": 48000, "notes": [[0, 4800, 60, 0.8]] }),
        json!({ "type": "midimove", "track": 2, "clip": 4, "start": 100 }),
        json!({ "type": "note", "track": 2, "pitch": 64, "velocity": 0.7 }),
        json!({ "type": "note", "track": 2, "pitch": 64, "velocity": 0 }),
        json!({ "type": "midiremove", "track": 2, "clip": 4 }),
        json!({ "type": "instrument", "track": 2, "synth": synth, "kind": "granulator" }),
        json!({ "type": "instsample", "track": 2, "code": 10, "sample": 9 }),
        json!({ "type": "instsample", "track": 2, "code": 10, "sample": -1 }),
        json!({ "type": "synth3", "track": 2, "kind": 10, "floats": [1, 0.25, 20, 80, 30] }),
        json!({ "type": "instrument", "track": 2, "synth": null }),
        json!({ "type": "automation", "track": 0, "param": 0, "points": [[0, 0], [4800, 1]] }),
        json!({ "type": "automation", "track": 0, "param": 3, "points": [[0, 0.5]] }),
        json!({ "type": "automation", "track": 0, "param": 0, "points": [] }),
        json!({ "type": "automation", "track": 0, "param": 12, "points": [[0, -24], [4800, -6]] }),
        json!({ "type": "automation", "track": 0, "param": 999, "points": [[0, 1]] }),
        json!({ "type": "pluginauto", "track": 0, "slot": 1, "id": 7, "points": [[0, 0.2], [4800, 0.9]] }),
        json!({ "type": "pluginauto", "track": 0, "slot": -1, "id": 3, "points": [] }),
        json!({ "type": "fx", "track": 1, "saturator": { "on": true, "curve": "soft", "drive": 12, "tone": -2, "mix": 0.8, "output": -3 }, "gate": { "on": true, "threshold": -40, "return": 3, "range": -80, "attack": 0.5, "hold": 20, "release": 100 }, "utility": { "on": true, "gain": -3, "width": 1.4, "mono": false, "bassMono": 120, "invertLeft": true, "invertRight": false }, "chain": ["gate", "plugins", "eq", "comp", "saturator", "utility"], "output": 3, "sidechain": { "comp": 0, "gate": null } }),
        json!({ "type": "fx", "track": 1, "effects": { "autoFilter": [1, 1, 800, 0.4, 3, 0.5, 2, 1, 1, 0.5, 90, 0.2, 5, 200, 1], "chorus": [1, 1, 0.8, 0.5, 0.2, 0.5], "phaser": [1, 6, 800, 0.5, 0, 4, 0.6, 0.3, 0.5], "reverb": [1, 0.6, 0.4, 1, 10, 0.3], "delay": [1, 1, 0.75, 375, 0.35, 0, 6000, 0.3], "multiband": [1, 200, 2500, 1, 0, -18, 3, -40, 1, 20, 150, 0, -18, 3, -40, 1, 10, 100, 0, -18, 3, -40, 2, 5, 80, 0], "eq": [1, 2] }, "chain": ["autoFilter", "chorus", "phaser", "reverb", "delay", "multiband", "plugins"] }),
        json!({ "type": "masterfx", "eq": { "on": true, "mid": 2 }, "comp": { "on": true, "threshold": -10, "ratio": 2, "attack": 10, "release": 100, "knee": 6, "makeup": 0 }, "limiter": { "on": true, "gain": 3, "ceiling": -1, "release": 100 } }),
        json!({ "type": "loudreset" }),
    ] {
        b.handle(msg(m));
    }
    let (mut l, mut r) = (vec![0.0f32; 128], vec![0.0f32; 128]);
    engine.process(&mut l, &mut r);
    b.collect();
    let t = b.handle(msg(json!({ "type": "takes", "ref": 7 }))).unwrap();
    assert_eq!(t["ref"], 7);
    // A plug-in slot that doesn't exist, or a file that isn't there, is an answer, not a crash.
    let p = b
        .handle(msg(
            json!({ "type": "plugin", "track": 0, "slot": 9, "path": "x.vst3" }),
        ))
        .unwrap();
    assert!(p["error"].is_string());
    let p = b
        .handle(msg(
            json!({ "type": "plugin", "track": 0, "slot": 0, "path": "/no/such.vst3" }),
        ))
        .unwrap();
    assert!(p["error"].is_string());
    let p = b
        .handle(msg(json!({ "type": "params", "track": 0, "slot": 0 })))
        .unwrap();
    assert_eq!(p["list"], json!([]));
}

#[test]
fn an_offline_engine_renders_the_song_it_was_given() {
    let (mut b, _live) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 48_000], vec![0.5; 48_000]);
    let messages = vec![
        msg(
            json!({ "type": "clip", "track": 3, "clip": 1, "sample": id, "start": 1000, "offset": 0, "len": 4000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
        ),
        msg(json!({ "type": "pan", "track": 3, "pan": -1 })),
        msg(
            json!({ "type": "automation", "track": 3, "param": 0, "points": [[0, 1], [2000, 1], [2001, 0.5]] }),
        ),
    ];
    let (_song, mut engine) = b.offline(messages, 500);
    let mut seen = Vec::new();
    let (l, r) = ripple_native::render(&mut engine, 6000, |p| seen.push(p));
    assert_eq!(l.len(), 6000);
    assert_eq!(l[400], 0.0, "before the clip (frame 900)");
    assert!((l[1000] - 0.5).abs() < 1e-6, "{}", l[1000]); // frame 1500, hard left
    assert_eq!(r[1000], 0.0);
    assert!((l[3000] - 0.25).abs() < 1e-3, "{}", l[3000]); // frame 3500, the fader at half
    assert_eq!(l[5000], 0.0, "after it (frame 5500)");
    assert_eq!(seen.last(), Some(&1.0));
    // The live engine heard none of it.
    assert_eq!(b.status()["position"], 0);
}

/// An insert that delays its sound by 300 frames, and says so.
struct Late([Vec<f32>; 2], usize);

impl ripple_engine::Plugin for Late {
    fn process(
        &mut self,
        _: &ripple_engine::Transport,
        _: &[ripple_engine::NoteEvent],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        for i in 0..left.len() {
            let p = self.1;
            (left[i], self.0[0][p]) = (self.0[0][p], left[i]);
            (right[i], self.0[1][p]) = (self.0[1][p], right[i]);
            self.1 = (p + 1) % 300;
        }
    }
    fn latency(&self) -> u32 {
        300
    }
}

#[test]
fn an_offline_render_starts_on_time_whatever_the_plugins_delay() {
    use ripple_engine::{Clip, Command, Sample, Slot};
    use std::sync::Arc;
    let (mut engine, mut ctl) = ripple_engine::new(config(256));
    let mut click = vec![0.0; 100];
    click[0] = 1.0;
    let click = Arc::new(Sample::new(click.clone(), click));
    for t in 0..2 {
        let clip = Clip::whole(1 + t as u32, 1000, click.clone());
        ctl.send(Command::AddClip { track: t, clip }).unwrap();
    }
    let plugin: Box<dyn ripple_engine::Plugin> =
        Box::new(Late([vec![0.0; 300], vec![0.0; 300]], 0));
    ctl.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(plugin),
    })
    .unwrap();
    ctl.send(Command::Seek(500)).unwrap();
    ctl.send(Command::Play).unwrap();
    engine.process(&mut [], &mut []);
    let (l, _) = ripple_native::render(&mut engine, 2000, |_| {});
    // Both clicks (one through the plug-in, one held back to meet it) at frame 1000.
    let hits: Vec<usize> = (0..l.len()).filter(|&i| l[i].abs() > 1e-6).collect();
    assert_eq!(hits, [500]);
}

/// Builds the test plug-in (crates/ripple-testplug) as a .vst3 bundle; returns its path.
fn test_plugin() -> (std::path::PathBuf, String) {
    use std::path::PathBuf;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let ok = std::process::Command::new(cargo)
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
    // A folder of its own per call: tests run side by side, and each removes its folder.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ripple-native-test-{}-{n}", std::process::id()));
    let contents = dir.join("Test Gain.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Test Gain");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(&built, &dest).unwrap();
    let found = ripple_native::ripple_vst3::find(std::slice::from_ref(&dir));
    let path = found[0].to_str().unwrap().to_string();
    (dir, path)
}

#[test]
fn an_export_runs_its_plug_ins_offline() {
    let (dir, path) = test_plugin();
    let (mut b, mut live) = Backend::new(config(256));
    assert_eq!(b.mode(), ripple_native::ripple_vst3::Mode::Realtime);
    let id = b.add_sample(vec![0.5; 48_000], vec![0.5; 48_000]);
    let song = || {
        vec![
            msg(
                json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 48_000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
            ),
            msg(json!({ "type": "plugin", "track": 0, "slot": 0, "path": path, "inApp": true })),
        ]
    };
    for m in song() {
        b.handle(m);
    }
    b.handle(msg(json!({ "type": "play" })));
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for _ in 0..4 {
        live.process(&mut l, &mut r);
    }
    let centre = 0.5f32.sqrt();
    assert!((l[100] - 0.5 * centre).abs() < 1e-4, "live: {}", l[100]);
    // The export's engine: the test plug-in adds 1 when it runs offline.
    let (export, mut engine) = b.offline(song(), 0);
    assert_eq!(export.mode(), ripple_native::ripple_vst3::Mode::Offline);
    let (l, _) = ripple_native::render(&mut engine, 2048, |_| {});
    assert!(
        (l[1000] - (0.5 + 1.0) * centre).abs() < 1e-4,
        "offline: {}",
        l[1000]
    );
    drop(engine);
    drop(export);
    drop(live);
    drop(b);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_sandboxed_plug_in_that_crashes_is_bypassed_says_so_and_reloads_with_its_state() {
    let (dir, path) = test_plugin();
    // The sandbox's program (the desktop app runs itself with --plughost instead).
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let ok = std::process::Command::new(cargo)
        .current_dir(&root)
        .args([
            "build",
            "-q",
            "-p",
            "ripple-vst3",
            "--bin",
            "ripple-plughost",
        ])
        .status()
        .expect("cargo runs")
        .success();
    assert!(ok, "the sandbox builds");
    let exe = root
        .join("target/debug/ripple-plughost")
        .with_extension(std::env::consts::EXE_EXTENSION);
    ripple_native::ripple_vst3::sandbox::set_host_exe(exe, vec![]);

    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 480_000], vec![0.5; 480_000]);
    b.handle(msg(json!({ "type": "sandbox", "on": true })));
    b.handle(msg(
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 480_000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
    ));
    let loaded = b
        .handle(msg(
            json!({ "type": "plugin", "track": 0, "slot": 0, "path": path }),
        ))
        .unwrap();
    assert_eq!(loaded["sandboxed"], true, "{loaded}");
    b.handle(msg(
        json!({ "type": "param", "track": 0, "slot": 0, "id": 0, "value": 0.5 }),
    ));
    b.handle(msg(json!({ "type": "play" })));
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let centre = 0.5f32.sqrt();
    // A block the sandbox misses its deadline for is silent (the engine never waits for it):
    // on a busy runner the first blocks after a load can be, so the sound (exactly the gain
    // set) must come through within 2 s of blocks.
    let heard = |engine: &mut ripple_engine::Engine,
                 b: &mut Backend,
                 l: &mut Vec<f32>,
                 r: &mut Vec<f32>| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        for k in 0.. {
            engine.process(l, r);
            b.collect();
            if k >= 7 && (l[200] - 0.25 * centre).abs() < 1e-4 {
                return true;
            }
            if std::time::Instant::now() >= until {
                return false;
            }
        }
        false
    };
    assert!(
        heard(&mut engine, &mut b, &mut l, &mut r),
        "through the sandbox: {}",
        l[200]
    );
    let state = b
        .handle(msg(json!({ "type": "state", "track": 0, "slot": 0 })))
        .unwrap();
    assert!(state["state"].as_array().is_some_and(|s| !s.is_empty()));
    assert_eq!(b.status()["crashed"], json!([]));

    // It crashes (the test plug-in's hidden parameter 5): the engine keeps going, the effect is
    // bypassed (the track plays dry), and the status says which plug-in crashed.
    b.handle(msg(
        json!({ "type": "param", "track": 0, "slot": 0, "id": 5, "value": 1.0 }),
    ));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        engine.process(&mut l, &mut r);
        b.collect();
        if b.status()["crashed"] == json!([[0, 0]]) {
            break;
        }
        assert!(std::time::Instant::now() < until, "the crash is heard");
    }
    for _ in 0..4 {
        engine.process(&mut l, &mut r);
    }
    assert!((l[200] - 0.5 * centre).abs() < 1e-4, "dry: {}", l[200]);
    assert!(b.status()["playing"] == true, "the song plays on");
    // Its state is still there (the last one read), and loading it again brings it back.
    let after = b
        .handle(msg(json!({ "type": "state", "track": 0, "slot": 0 })))
        .unwrap();
    assert_eq!(after["state"], state["state"]);
    let reloaded = b
        .handle(msg(json!({ "type": "plugin", "track": 0, "slot": 0, "path": path, "state": state["state"] })))
        .unwrap();
    assert!(reloaded["error"].is_null(), "{reloaded}");
    let back = heard(&mut engine, &mut b, &mut l, &mut r);
    assert_eq!(b.status()["crashed"], json!([]));
    assert!(back, "back, gain kept: {}", l[200]);
    drop(engine);
    drop(b);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_plug_ins_window_follows_its_automation_and_its_edits_reach_the_page() {
    let (dir, path) = test_plugin();
    let (mut b, mut live) = Backend::new(config(256));
    // Run in the app: the page is told it has a window (Edit), which opens in the app's own.
    let loaded = b
        .handle(msg(
            json!({ "type": "plugin", "track": 0, "slot": 0, "path": path, "inApp": true }),
        ))
        .unwrap();
    assert_eq!(loaded["editor"], true, "{loaded}");
    assert!(b.open_sandboxed_editor(0, 0, 0).is_none(), "not sandboxed");
    // A curved ramp of the Gain from 0 to 1 over 48000 frames.
    b.handle(msg(json!({ "type": "pluginauto", "track": 0, "slot": 0, "id": 0, "points": [[0, 0.0, 0.5], [48_000, 1.0]] })));
    let gain = |b: &mut Backend| {
        let v = b
            .handle(msg(json!({ "type": "params", "track": 0, "slot": 0 })))
            .unwrap();
        v["list"][0]["value"].as_f64().unwrap()
    };
    b.follow(24_000);
    let want = ripple_engine::curve_shape(0.5, 0.5);
    assert!(
        (gain(&mut b) - want).abs() < 1e-6,
        "{} vs {want}",
        gain(&mut b)
    );
    b.follow(48_000);
    assert!((gain(&mut b) - 1.0).abs() < 1e-6);
    // Its own window turning the Gain (hidden parameter 4 plays that) reaches the page with
    // the status, as a gesture.
    b.handle(msg(
        json!({ "type": "param", "track": 0, "slot": 0, "id": 4, "value": 0.25 }),
    ));
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    live.process(&mut l, &mut r);
    b.collect();
    let st = b.status();
    let edits = st["edits"].as_array().unwrap();
    let gestures: Vec<&str> = edits
        .iter()
        .map(|e| e["gesture"].as_str().unwrap())
        .collect();
    assert_eq!(gestures, ["begin", "move", "end"], "{edits:?}");
    assert_eq!(edits[1]["value"], 0.25);
    assert_eq!(
        (
            edits[1]["track"].as_u64(),
            edits[1]["slot"].as_i64(),
            edits[1]["id"].as_u64()
        ),
        (Some(0), Some(0), Some(0))
    );
    assert!(
        b.status()["edits"].as_array().unwrap().is_empty(),
        "told once"
    );
    // Taking the automation off stops the following.
    b.handle(msg(
        json!({ "type": "pluginauto", "track": 0, "slot": 0, "id": 0, "points": [] }),
    ));
    b.follow(0);
    assert!((gain(&mut b) - 0.25).abs() < 1e-6);
    drop(live);
    drop(b);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn native_midi_plays_the_armed_tracks_on_its_frames() {
    use ripple_native::audio::{ClockPoint, Shared};
    use ripple_native::midi::{MidiInputs, StampMap};
    use std::sync::{Arc, Mutex};
    let (mut b, mut engine) = Backend::new(config(256));
    let synth = json!({ "osc1": "saw", "osc2": "square", "semis": 0, "cents": 7, "mix": 0.5, "sub": 0, "cutoff": 2000, "resonance": 0.2, "filterEnv": 0.5, "velocityFilter": 0.3, "amp": { "attack": 1, "decay": 200, "sustain": 0.7, "release": 300 }, "filter": { "attack": 5, "decay": 300, "sustain": 0.3, "release": 300 }, "gain": -6 });
    b.handle(msg(
        json!({ "type": "instrument", "track": 2, "synth": synth }),
    ));
    b.handle(msg(json!({ "type": "arm", "track": 2, "on": true })));
    // The page says which tracks hear the keyboard; this message is in the list it may send.
    b.handle(msg(json!({ "type": "miditargets", "tracks": [2] })));
    let clock = Arc::new(Shared::default());
    let heard: Arc<Mutex<Vec<(u8, u8, f64)>>> = Default::default();
    let h = heard.clone();
    let controls: Arc<Mutex<Vec<Heard>>> = Default::default();
    let c2 = controls.clone();
    let inputs = MidiInputs::new(
        b.live_input().expect("the live input"),
        b.midi_targets(),
        b.midi_mapped(),
        clock.clone(),
        Box::new(move |_, _, p, v, t| h.lock().unwrap().push((p, v, t))),
        Box::new(move |_, ch, k, n, v| c2.lock().unwrap().push((ch, k, n, v))),
    );
    assert!(b.live_input().is_none(), "handed out once");
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    engine.process(&mut l, &mut r);
    // The callback for the block at engine frame 256 began at 1 s.
    clock.clock.publish(ClockPoint {
        frame: engine.clock(),
        ns: 1_000_000_000,
        block: 256,
        position: 0,
        rolling: false,
    });
    // A note played 2 ms into that block (96 frames): heard a block later, 96 frames into it.
    let mut map = StampMap::default();
    inputs.feed("Keys", &mut map, 2_000, 1_002_000_000, &[0x90, 69, 127]);
    engine.process(&mut l, &mut r);
    assert!(l.iter().all(|x| *x == 0.0), "not yet");
    engine.process(&mut l, &mut r);
    assert!(l[..96].iter().all(|x| *x == 0.0), "silent before its frame");
    assert!(l[100..].iter().any(|x| x.abs() > 1e-4), "sounding after it");
    assert_eq!(heard.lock().unwrap()[0].0, 69);
    // A controller is not a note, but the page hears it (for mapping); an off ends the note.
    inputs.feed("Keys", &mut map, 3_000, 1_003_000_000, &[0xb2, 1, 127]);
    inputs.feed("Keys", &mut map, 4_000, 1_004_000_000, &[0x80, 69, 0]);
    assert_eq!(heard.lock().unwrap().len(), 2);
    assert_eq!(heard.lock().unwrap()[1].1, 0);
    assert_eq!(
        controls.lock().unwrap()[0],
        (2, ripple_engine::EventKind::Cc, 1, 1.0)
    );
    // A note the page mapped to a control is not played (but the page is told of it).
    b.handle(msg(
        json!({ "type": "midimapped", "ccs": [7], "notes": [72] }),
    ));
    inputs.feed("Keys", &mut map, 5_000, 1_005_000_000, &[0x90, 72, 100]);
    assert_eq!(heard.lock().unwrap().len(), 3);
    for _ in 0..200 {
        engine.process(&mut l, &mut r);
    }
    assert!(
        l.iter().all(|x| x.abs() < 1e-6),
        "the mapped note stays silent"
    );
    // Mapped on a pad controller's channel 10 only: the keyboard's same note on channel 1
    // still plays.
    b.handle(msg(
        json!({ "type": "midimapped", "ccs": [], "notes": [72], "maps": [
        { "type": "note", "channel": 9, "number": 72, "device": "Pads" },
    ] }),
    ));
    inputs.feed("Keys", &mut map, 6_000, 1_006_000_000, &[0x90, 72, 100]);
    let mut sounded = false;
    for _ in 0..4 {
        engine.process(&mut l, &mut r);
        sounded |= l.iter().any(|x| x.abs() > 1e-4);
    }
    assert!(sounded, "another device's channel 1 is not swallowed");
    inputs.feed("Keys", &mut map, 7_000, 1_007_000_000, &[0x80, 72, 0]);
    // Live controllers from the page and clip lanes are understood.
    for m in [
        json!({ "type": "control", "track": 2, "kind": 1, "value": 0.5 }),
        json!({ "type": "control", "track": 2, "kind": 0, "number": 64, "value": 1 }),
        json!({ "type": "midi", "track": 2, "clip": 9, "start": 0, "len": 4800, "notes": [[0, 100, 60, 0.8]], "controls": [[0, 1, 0, -0.5], [10, 0, 1, 0.5]] }),
        json!({ "type": "launch", "track": 2, "at": 0, "clip": { "len": 4800, "midi": { "len": 4800, "notes": [], "controls": [[0, 0, 74, 1]] } } }),
    ] {
        assert!(b.handle(msg(m)).is_none());
    }
}

#[test]
fn a_launched_clip_loops_until_back_to_arrangement() {
    let (mut b, mut engine) = Backend::new(config(128));
    let id = b.add_sample(vec![0.5; 4800], vec![0.5; 4800]);
    for m in [
        json!({ "type": "pan", "track": 1, "pan": -1 }),
        json!({ "type": "play" }),
        // 50 frames of the sample every 100 frames, from frame 128.
        json!({ "type": "launch", "track": 1, "at": 128, "clip": { "len": 100, "audio": { "sample": id, "offset": 0, "len": 50, "gain": 1, "fadeIn": 0, "fadeOut": 0 } } }),
        // Notes on a track with no instrument are understood (and silent).
        json!({ "type": "launch", "track": 2, "at": 0, "clip": { "len": 4800, "origin": 0, "midi": { "len": 4800, "notes": [[0, 100, 60, 0.8]] } } }),
    ] {
        assert!(b.handle(msg(m)).is_none());
    }
    let (mut l, mut r) = (vec![0.0f32; 128], vec![0.0f32; 128]);
    engine.process(&mut l, &mut r);
    assert!(l.iter().all(|&x| x == 0.0), "not yet");
    let mut out = Vec::new();
    for _ in 0..4 {
        engine.process(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    // out[0] is frame 128: sound for 50 frames of every 100.
    for (i, &x) in out.iter().enumerate().skip(1) {
        assert_eq!(x > 0.1, i % 100 < 50, "frame {}: {x}", 128 + i);
    }
    // A stop, then back to the arrangement.
    b.handle(msg(json!({ "type": "launch", "track": 1, "at": 0 })));
    engine.process(&mut l, &mut r);
    assert!(l.iter().all(|&x| x == 0.0), "stopped");
    b.handle(msg(json!({ "type": "arrangement" })));
    engine.process(&mut l, &mut r);
    b.collect();
}

#[test]
fn a_drum_rack_and_a_sampler_play_from_the_pages_messages() {
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 4800], vec![0.5; 4800]);
    let synth = json!({ "osc1": "saw", "osc2": "saw", "cutoff": 2000, "amp": { "attack": 5, "decay": 200, "sustain": 0.7, "release": 300 }, "filter": { "attack": 5, "decay": 300, "sustain": 0.3, "release": 300 }, "gain": -6 });
    let pad = json!({ "media": "m1", "name": "Kick", "gain": 0, "pan": 0, "tune": 0, "amp": { "attack": 0.1, "decay": 1000, "sustain": 1, "release": 60 }, "oneShot": true, "choke": 0, "velocity": 0.5, "start": 0, "end": 1 });
    for m in [
        json!({ "type": "instrument", "track": 1, "synth": synth, "kind": "drums" }),
        json!({ "type": "pad", "track": 1, "pad": 0, "sample": id, "settings": pad }),
        json!({ "type": "pad", "track": 1, "pad": 3, "settings": pad }),
        json!({ "type": "pad", "track": 1, "pad": 99, "sample": id }),
        json!({ "type": "audition", "track": 1, "pitch": 36, "velocity": 1 }),
    ] {
        assert!(b.handle(msg(m)).is_none());
    }
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    // The track's fader ramps up over the first block.
    engine.process(&mut l, &mut r);
    engine.process(&mut l, &mut r);
    assert!(l[100] > 0.1, "the pad played: {}", l[100]);
    let s = b.status();
    assert_eq!(s["pads"][1], 1, "pad 1 lit");
    assert!(s["peaks"][1].as_f64().unwrap() > 0.1);
    // The Sampler: settings, a sample, a key an octave up; then emptied.
    let sampler = json!({ "media": "m1", "root": 60, "transpose": 0, "fine": 0, "start": 0, "end": 1, "loop": false, "loopStart": 0, "loopEnd": 1, "oneShot": false, "amp": { "attack": 1, "decay": 500, "sustain": 1, "release": 200 }, "velocity": 0.5, "filter": "lowpass", "cutoff": 8000, "resonance": 0.2, "filterEnv": 1, "filterAmp": { "attack": 1, "decay": 400, "sustain": 0, "release": 300 }, "gain": 0, "pan": 0 });
    for m in [
        json!({ "type": "instrument", "track": 1, "synth": synth, "kind": "sampler" }),
        json!({ "type": "sampler", "track": 1, "sample": id, "settings": sampler }),
        json!({ "type": "audition", "track": 1, "pitch": 72, "velocity": 1 }),
    ] {
        b.handle(msg(m));
    }
    engine.process(&mut l, &mut r);
    assert!(
        b.status()["peaks"][1].as_f64().unwrap() > 0.1,
        "the sampler played"
    );
    b.handle(msg(
        json!({ "type": "audition", "track": 1, "pitch": 72, "velocity": 0 }),
    ));
    b.handle(msg(json!({ "type": "sampler", "track": 1, "sample": -1 })));
    b.handle(msg(
        json!({ "type": "pad", "track": 1, "pad": 0, "sample": -1 }),
    ));
    engine.process(&mut l, &mut r);
    b.collect();
}

#[test]
fn return_tracks_play_from_the_pages_messages() {
    // Track 0 is silent itself and sends before its fader to return C (track 0x1000 + 2), which
    // plays it straight through, panned left; the status meters C. C's sends back to A and B
    // are skipped (a return feeds only later ones).
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 48_000], vec![0.5; 48_000]);
    let c = ripple_engine::RETURN_LANE + 2;
    for m in [
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 48000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
        json!({ "type": "gain", "track": 0, "gain": 0 }),
        json!({ "type": "fx", "track": 0, "sends": [0, 0, 1, 0, 0, 0, 0, 0], "sendsPre": [false, false, true, false, false, false, false, false] }),
        json!({ "type": "fx", "track": c, "sends": [1, 1, 0, 0, 0, 0, 0, 0], "sendsPre": [true, true, false, false, false, false, false, false], "chain": ["plugins"], "effects": { "reverb": [1, 0.5, 0.5, 1, 0, 1], "delay": [1, 1, 1, 375, 0, 0, 8000, 1] } }),
        json!({ "type": "pan", "track": c, "pan": -1 }),
        json!({ "type": "play" }),
    ] {
        assert!(b.handle(msg(m)).is_none());
    }
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for _ in 0..4 {
        engine.process(&mut l, &mut r);
    }
    assert!((l[200] - 0.5).abs() < 1e-6, "{}", l[200]);
    assert_eq!(r[200], 0.0);
    let s = b.status();
    assert_eq!(
        s["returns"].as_array().unwrap().len(),
        ripple_engine::RETURNS
    );
    assert!(s["returns"][2].as_f64().unwrap() > 0.4);
    assert_eq!(b.status()["pdc"], 0);
}

#[test]
fn the_session_clock_and_a_beat_locked_tempo_run_from_the_pages_messages() {
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 48_000], vec![0.5; 48_000]);
    let info = json!({ "on": true, "linked": true, "times": 1, "time": 0, "a": 4, "b": 0, "chanceA": 1, "chanceB": 0, "jumpA": null, "jumpB": null, "legato": false, "beats": 1 });
    for m in [
        json!({ "type": "timing", "bpm": 120, "beats": 4, "offset": 0, "points": [], "meters": [], "keep": false }),
        json!({ "type": "sessionseed", "seed": 9 }),
        json!({ "type": "slot", "track": 1, "scene": 0, "clip": { "len": 24000, "audio": { "sample": id, "len": 24000 } }, "info": info }),
        json!({ "type": "slot", "track": 1, "scene": 1, "clip": { "len": 24000, "audio": { "sample": id, "len": 24000 } }, "info": info }),
        json!({ "type": "slot", "track": 1, "scene": 2 }),
        json!({ "type": "play" }),
        json!({ "type": "launchslot", "track": 1, "scene": 0, "at": 0 }),
        json!({ "type": "repeat", "track": 1, "scene": null, "quant": [2, 1] }),
    ] {
        assert!(b.handle(msg(m)).is_none());
    }
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for _ in 0..100 {
        engine.process(&mut l, &mut r); // 25600 frames: the follow action took over
    }
    let s = b.status();
    let t = s["session"][0]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        (t[0], t[2], t[3], t[5], t[8], t[9]),
        (1.0, 1.0, 1.0, 24_000.0, 0.0, 48_000.0)
    );
    // 60 bpm keeping the beat, with a seq like a seek's.
    b.handle(msg(
        json!({ "type": "timing", "bpm": 60, "beats": 4, "offset": 0, "keep": true, "seq": 7 }),
    ));
    engine.process(&mut l, &mut r);
    let s = b.status();
    assert_eq!(
        (s["position"].as_u64(), s["seq"].as_u64()),
        (Some(2 * 25_600 + 256), Some(7))
    );
}

#[test]
fn a_warped_clip_plays_warped_by_the_engine_and_a_render_swaps_in() {
    let (mut b, mut engine) = Backend::new(config(256));
    let rec = b.add_sample(vec![0.4; 96_000], vec![0.4; 96_000]);
    let render = b.add_sample(vec![0.2; 96_000], vec![0.2; 96_000]);
    for m in [
        json!({ "type": "tempo", "bpm": 120, "beats": 4, "offset": 0 }),
        // Tones, warped as it plays from the recording (100 bpm in a song at 120).
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": rec, "start": 0, "len": 96000,
                "warp": { "mode": 1, "beat0": 0, "from": 0, "to": 4, "points": [[0, 0], [4, 115200]] } }),
        // A render (Beats), then its new render swapping in.
        json!({ "type": "clip", "track": 1, "clip": 2, "sample": rec, "start": 0, "len": 96000, "warp": { "mode": 4 } }),
        json!({ "type": "play" }),
    ] {
        assert!(b.handle(msg(m)).is_none());
    }
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for _ in 0..8 {
        engine.process(&mut l, &mut r);
    }
    assert!(l[100] > 0.4, "both sound: {}", l[100]);
    b.handle(msg(json!({ "type": "clip", "track": 1, "clip": 2, "sample": render, "start": 0, "len": 96000, "warp": { "mode": 5 } })));
    for _ in 0..8 {
        engine.process(&mut l, &mut r);
    }
    assert!(
        l[100] > 0.4,
        "both still sound through the swap: {}",
        l[100]
    );
}

#[test]
fn one_track_records_anothers_output_inside_the_punch_and_the_preview_plays_on_the_cue_bus() {
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 48_000], vec![0.5; 48_000]);
    for m in [
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 48000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
        json!({ "type": "gain", "track": 0, "gain": 1 }),
        json!({ "type": "gain", "track": 1, "gain": 1 }),
        // Track 1 hears track 0 after its devices, and its side of the crossfader is A.
        json!({ "type": "route", "track": 1, "from": 0, "tap": 1, "side": 1 }),
        json!({ "type": "crossfader", "pos": 0 }),
        json!({ "type": "punch", "start": 512, "end": 1024 }),
        json!({ "type": "arm", "track": 1, "on": true }),
        json!({ "type": "record", "on": true }),
        json!({ "type": "play" }),
    ] {
        assert!(b.handle(msg(m)).is_none());
    }
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for _ in 0..8 {
        engine.process(&mut l, &mut r);
    }
    b.handle(msg(json!({ "type": "record", "on": false })));
    b.handle(msg(json!({ "type": "stop" })));
    engine.process(&mut l, &mut r);
    let takes = b.take_takes();
    let take = takes
        .iter()
        .find(|t| t.track == 1)
        .expect("track 1 recorded");
    assert_eq!(take.start, 512, "from the punch-in");
    assert_eq!(take.sample.left.len(), 512, "to the punch-out");
    assert!(
        (take.sample.left[100] - 0.5).abs() < 1e-4,
        "{}",
        take.sample.left[100]
    );

    // The browser's preview: a sample on the cue bus, heard while stopped.
    let cue = b.add_sample(vec![0.25; 4800], vec![0.25; 4800]);
    b.handle(msg(json!({ "type": "cue", "sample": cue, "gain": 1 })));
    engine.process(&mut l, &mut r);
    assert!((l[100] - 0.25).abs() < 1e-3, "{}", l[100]);
    assert_eq!(b.status()["cue"], true);
    b.handle(msg(json!({ "type": "cue", "sample": -1, "gain": 1 })));
    engine.process(&mut l, &mut r);
    assert_eq!(b.status()["cue"], false);
}

/// W1: the test plug-in's multi-output instrument on track 0 says its outputs when it loads,
/// and track 1, its Audio From set to track 0's outs 3-4 (the page's route message), plays
/// them; the ducker on track 2 says its sidechain input and is keyed by track 0 through the
/// devices message's plug-in keys.
#[test]
fn a_multi_output_instrument_feeds_another_track_and_a_plug_in_hears_its_key() {
    let (dir, path) = test_plugin();
    let (mut b, mut engine) = Backend::new(config(256));
    let synth = json!({ "osc1": "saw", "osc2": "square", "semis": 0, "cents": 0, "mix": 0.5, "sub": 0, "cutoff": 2000, "resonance": 0.2, "filterEnv": 0.5, "velocityFilter": 0.3, "amp": { "attack": 5, "decay": 200, "sustain": 0.7, "release": 300 }, "filter": { "attack": 5, "decay": 300, "sustain": 0.3, "release": 300 }, "gain": -6 });
    b.handle(msg(
        json!({ "type": "instrument", "track": 0, "synth": synth }),
    ));
    let module = ripple_native::ripple_vst3::Module::load(std::path::Path::new(&path)).unwrap();
    let cid = |name: &str| {
        let c = module
            .classes()
            .into_iter()
            .find(|c| c.name == name)
            .expect(name);
        c.cid.iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    let (multi, ducker) = (cid("Ripple Test Multi"), cid("Ripple Test Ducker"));
    let loaded = b
        .handle(msg(json!({ "type": "plugin", "track": 0, "slot": -1, "path": path, "cid": multi, "inApp": true })))
        .unwrap();
    assert_eq!(loaded["key"], serde_json::Value::Null);
    assert_eq!(
        loaded["outs"],
        json!([{ "name": "Drums", "label": "3-4", "first": 3, "channels": 2 }, { "name": "Click", "label": "5", "first": 5, "channels": 1 }])
    );
    let loaded = b
        .handle(msg(json!({ "type": "plugin", "track": 2, "slot": 0, "path": path, "cid": ducker, "inApp": true })))
        .unwrap();
    assert_eq!(loaded["key"], "Sidechain");
    assert_eq!(loaded["outs"], json!([]));
    let id = b.add_sample(vec![0.5; 96_000], vec![0.5; 96_000]);
    for m in [
        json!({ "type": "mute", "track": 0, "on": true }),
        json!({ "type": "route", "track": 1, "from": 0, "tap": 2, "out": 0 }),
        json!({ "type": "monitor", "track": 1, "mode": "in" }),
        json!({ "type": "clip", "track": 2, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 96_000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
        json!({ "type": "route", "track": 2, "keys": [[0, -1, -1], [-1, -1, -1]], "keyTaps": [0] }),
        json!({ "type": "devices", "track": 2, "units": [], "order": [ripple_engine::chain::INSERT_BASE], "plugKeys": [0, -1, -1, -1] }),
        json!({ "type": "play" }),
    ] {
        b.handle(msg(m));
    }
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for _ in 0..4 {
        engine.process(&mut l, &mut r);
    }
    // Track 1 plays outs 3-4 (0.5, -0.5); track 2 plays 0.5 ducked by track 0's main
    // (0.25, before its mute): 0.375. Both through the centre pan.
    let centre = 0.5f32.sqrt();
    assert!(
        (l[100] - (0.5 + 0.375) * centre).abs() < 1e-4,
        "left: {}",
        l[100]
    );
    assert!(
        (r[100] - (-0.5 + 0.375) * centre).abs() < 1e-4,
        "right: {}",
        r[100]
    );
    drop(engine);
    drop(b);
    let _ = std::fs::remove_dir_all(dir);
}

/// Stop all sound (the page's `panic`): the transport stops and a return's delay, whose
/// feedback would ring on for seconds after a plain stop, is silent at once.
#[test]
fn stop_all_sound_clears_a_ringing_delay() {
    let ring_after = |panic: bool| {
        let (mut b, mut engine) = Backend::new(config(256));
        let ret = ripple_engine::RETURN_LANE;
        // A short burst sent to return A: a 100 ms delay, its most feedback, all wet.
        let id = b.add_sample(vec![0.5; 2_400], vec![0.5; 2_400]);
        for m in [
            json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 2400, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
            json!({ "type": "fx", "track": 0, "sends": [1.0] }),
            json!({ "type": "devices", "track": ret, "units": [{ "slot": 0, "code": 7, "on": true, "floats": [1.0, 0.0, 1.0, 100.0, 0.95, 0.0, 20000.0, 1.0] }], "order": [0] }),
            json!({ "type": "play" }),
        ] {
            b.handle(msg(m));
        }
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        for _ in 0..60 {
            engine.process(&mut l, &mut r);
        }
        let answer = b.handle(msg(json!({ "type": if panic { "panic" } else { "stop" } })));
        if panic {
            assert_eq!(answer.unwrap()["renewed"], 1);
        }
        let mut peak = 0.0f32;
        for i in 0..40 {
            engine.process(&mut l, &mut r);
            // (The block the commands arrive in, then a few frames of the old device's
            // last output.)
            if i >= 2 {
                peak = l.iter().chain(&r).fold(peak, |p, x| p.max(x.abs()));
            }
        }
        b.collect();
        assert!(!b.status()["playing"].as_bool().unwrap());
        peak
    };
    let stopped = ring_after(false);
    assert!(
        stopped > 0.05,
        "a plain stop leaves the delay ringing: {stopped}"
    );
    let panicked = ring_after(true);
    assert!(panicked < 1e-6, "stop all sound leaves no tail: {panicked}");
}
