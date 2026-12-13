//! Crash isolation: plug-ins run in sandboxes by default, and a plug-in that crashes on its
//! 100th block is bypassed and reported while the song plays on, then restarts; a plug-in set
//! to run in the app does. Pd patches move into processes of their own ("Isolate patches") and
//! back while they play, with the same sound and latency; one whose process dies is bypassed,
//! reported, and restarted.

use ripple_native::{config, Backend, Msg};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn msg(v: Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn cargo_build(args: &[&str]) {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let ok = std::process::Command::new(cargo)
        .current_dir(root())
        .args(["build", "-q"])
        .args(args)
        .status()
        .expect("cargo runs")
        .success();
    assert!(ok, "{args:?} builds");
}

/// The test plug-in in a folder of its own, and the sandbox's program set.
fn test_plugin() -> (PathBuf, String) {
    cargo_build(&["-p", "ripple-testplug"]);
    cargo_build(&["-p", "ripple-vst3", "--bin", "ripple-plughost"]);
    let exe = root()
        .join("target/debug/ripple-plughost")
        .with_extension(std::env::consts::EXE_EXTENSION);
    ripple_native::ripple_vst3::sandbox::set_host_exe(exe, vec![]);
    let (lib, arch, ext) = if cfg!(windows) {
        ("ripple_testplug.dll", "x86_64-win", "vst3")
    } else if cfg!(target_os = "macos") {
        ("libripple_testplug.dylib", "MacOS", "")
    } else {
        ("libripple_testplug.so", "x86_64-linux", "so")
    };
    // A folder for each test (they run at once, and each removes its own).
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ripple-isolate-test-{}-{n}", std::process::id()));
    let contents = dir.join("Test Gain.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Test Gain");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(root().join("target/debug").join(lib), &dest).unwrap();
    let found = ripple_native::ripple_vst3::find(std::slice::from_ref(&dir));
    (dir, found[0].to_str().unwrap().to_string())
}

/// Plays blocks until `ok` holds for the left channel's frame 200 (and the status), within
/// `secs`; whether it did.
fn until(
    engine: &mut ripple_engine::Engine,
    b: &mut Backend,
    secs: u64,
    mut ok: impl FnMut(f32, &Value) -> bool,
) -> bool {
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        engine.process(&mut l, &mut r);
        b.collect();
        let s = b.status();
        if ok(l[200], &s) {
            return true;
        }
    }
    false
}

#[test]
fn a_plug_in_that_crashes_on_its_100th_block_is_bypassed_and_reported_and_the_song_plays_on() {
    let (dir, path) = test_plugin();
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 4_800_000], vec![0.5; 4_800_000]);
    b.handle(msg(
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 4_800_000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
    ));
    // Sandboxed by default: nothing said.
    let loaded = b
        .handle(msg(
            json!({ "type": "plugin", "track": 0, "slot": 0, "path": path }),
        ))
        .unwrap();
    assert_eq!(loaded["sandboxed"], true, "{loaded}");
    // Its window opens in its sandbox (Edit shows on Windows, where that window is real; the
    // test plug-in's headless view elsewhere).
    assert_eq!(loaded["editor"], cfg!(windows), "{loaded}");
    assert_eq!(b.open_sandboxed_editor(0, 0, 0), Some(Ok(())));
    assert!(
        b.open_sandboxed_editor(0, 9, 0).is_none(),
        "no plug-in there"
    );
    b.handle(msg(
        json!({ "type": "param", "track": 0, "slot": 0, "id": 0, "value": 0.5 }),
    ));
    // Hidden parameter 6: crash on its 100th block.
    b.handle(msg(
        json!({ "type": "param", "track": 0, "slot": 0, "id": 6, "value": 0.1 }),
    ));
    b.handle(msg(json!({ "type": "play" })));
    let centre = 0.5f32.sqrt();
    let (wet, dry) = (0.25 * centre, 0.5 * centre);
    assert!(
        until(&mut engine, &mut b, 10, |x, _| (x - wet).abs() < 1e-4),
        "through the sandbox"
    );
    // Its settings as the page keeps them in the song (read before it crashes: after, the
    // last ones read).
    let state = b
        .handle(msg(json!({ "type": "state", "track": 0, "slot": 0 })))
        .unwrap();
    // It crashes; the engine never waits on it: the status names it, the effect is bypassed.
    let mut blocks = 0;
    assert!(
        until(&mut engine, &mut b, 20, |_, s| {
            blocks += 1;
            s["crashed"] == json!([[0, 0]])
        }),
        "the crash is reported"
    );
    assert!(blocks > 1, "it ran a while first");
    let at = b.status()["position"].as_u64().unwrap();
    let mut n = 0;
    assert!(until(&mut engine, &mut b, 5, |x, s| {
        n += 1;
        n >= 8 && (x - dry).abs() < 1e-4 && s["playing"] == true
    }));
    assert!(
        b.status()["position"].as_u64().unwrap() >= at + 8 * 256,
        "the song plays on"
    );
    // Restart (the page's card): a new sandbox with its last settings.
    let after = b
        .handle(msg(json!({ "type": "state", "track": 0, "slot": 0 })))
        .unwrap();
    assert_eq!(after["state"], state["state"], "kept through the crash");
    let back = b
        .handle(msg(json!({ "type": "plugin", "track": 0, "slot": 0, "path": path, "state": state["state"] })))
        .unwrap();
    assert!(back["error"].is_null(), "{back}");
    let mut seen = (0.0, Value::Null);
    assert!(
        until(&mut engine, &mut b, 10, |x, s| {
            seen = (x, s["crashed"].clone());
            (x - wet).abs() < 1e-4 && s["crashed"] == json!([])
        }),
        "restarted: {seen:?}"
    );
    // Its own opt-out: run in the app.
    let here = b
        .handle(msg(
            json!({ "type": "plugin", "track": 0, "slot": 1, "path": path, "inApp": true }),
        ))
        .unwrap();
    assert_eq!(here["sandboxed"], false, "{here}");
    drop(engine);
    drop(b);
    let _ = std::fs::remove_dir_all(dir);
}

/// M26: a sandboxed plug-in that answers one block too late is stood in for with its own last
/// sound, not bypassed: through a gain, the level holds (no jump to the dry level and back);
/// the status names it with its late blocks, and it plays on.
#[test]
fn a_late_block_is_stood_in_for_with_the_plug_ins_own_sound_and_counted() {
    let (dir, path) = test_plugin();
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 4_800_000], vec![0.5; 4_800_000]);
    b.handle(msg(
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 4_800_000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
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
    let centre = 0.5f32.sqrt();
    let (wet, dry) = (0.25 * centre, 0.5 * centre);
    assert!(
        until(&mut engine, &mut b, 10, |x, _| (x - wet).abs() < 1e-4),
        "through the sandbox"
    );
    // A few blocks more, so what it last played is the steady level (the gain ramps to 0.5).
    let mut n = 0;
    assert!(until(&mut engine, &mut b, 10, |_, _| {
        n += 1;
        n > 8
    }));
    // (Its first blocks may come late while its sandbox starts.)
    let count = |v: &Value| v[0][2].as_i64().unwrap_or(0);
    let before = count(&b.status()["late"]);
    // Hidden parameter 7: the next block takes 8 ms (its limit is 6.3 ms; the stand-in holds
    // for 10 ms before it fades to the dry input).
    b.handle(msg(
        json!({ "type": "param", "track": 0, "slot": 0, "id": 7, "value": 0.8 }),
    ));
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut late = Value::Null;
    // The largest step from frame to frame, and the stood-in block's farthest from the level.
    let mut prev = wet;
    let mut step = 0.0f32;
    let mut steps = |l: &[f32], prev: &mut f32| {
        for &x in l {
            step = step.max((x - *prev).abs());
            *prev = x;
        }
    };
    let mut first = None;
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        engine.process(&mut l, &mut r);
        b.collect();
        steps(&l, &mut prev);
        late = b.status()["late"].clone();
        if count(&late) > before {
            first = Some(l.iter().map(|x| (x - wet).abs()).fold(0.0f32, f32::max));
            break;
        }
    }
    assert_eq!(late[0][0], 0, "{late}");
    assert_eq!(late[0][1], 0, "{late}");
    assert!(
        late[0][3].as_i64().unwrap() > count(&late),
        "of its blocks: {late}"
    );
    // The late block plays the plug-in's own level (dry would be 0.354).
    let first = first.expect("a late block");
    assert!(first < 1e-4, "the stand-in held {wet}: off by {first}");
    // A few more blocks: the plug-in again (crossfaded back; on a busy machine the block after
    // may be late too, and the stand-in starts to fade to dry past 10 ms), with no step.
    for _ in 0..20 {
        engine.process(&mut l, &mut r);
        b.collect();
        steps(&l, &mut prev);
    }
    assert!(
        step < 0.01,
        "a step of {step} (dry is {dry}, {wet} the level)"
    );
    assert!((l[200] - wet).abs() < 1e-4, "it plays on");
    drop(engine);
    drop(b);
    let _ = std::fs::remove_dir_all(dir);
}

/// Input times the `gain` parameter (0..2, default 1).
const GAIN: &str = ripple_engine::kinds::pd_effect::GAIN_PATCH;

#[test]
fn an_isolated_patch_sounds_the_same_and_a_crashed_one_is_bypassed_then_restarted() {
    ripple_native::pd_host::set_program(env!("CARGO_BIN_EXE_ripple-pdhost").into(), vec![]);
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 4_800_000], vec![0.5; 4_800_000]);
    let hash = ripple_pd::patch::hash(GAIN);
    let mut floats = vec![0.0f32; ripple_engine::kinds::pd_effect::FLOATS];
    floats[0] = 1.0;
    floats[1..5].copy_from_slice(&ripple_pd::patch::hash_floats(hash));
    floats[5] = 0.25; // gain 0.5
    for m in [
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 4_800_000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
        json!({ "type": "pdpatch", "text": GAIN }),
        json!({ "type": "devices", "track": 0, "units": [{ "slot": 0, "code": ripple_engine::kinds::pd_effect::CODE, "on": true, "floats": floats }], "order": [0] }),
        json!({ "type": "play" }),
    ] {
        b.handle(msg(m));
    }
    let centre = 0.5f32.sqrt();
    let (wet, dry) = (0.25 * centre, 0.5 * centre);
    assert!(until(&mut engine, &mut b, 10, |x, _| (x - wet).abs() < 1e-4));
    assert_eq!(ripple_pd::remote::counts(), (1, 0));
    let pdc = b.status()["pdc"].clone();

    // Isolated while it plays: the same sound, the same delay compensation.
    let on = b
        .handle(msg(json!({ "type": "pdisolate", "on": true })))
        .unwrap();
    assert_eq!(on["failed"], json!([]), "{on}");
    assert_eq!(ripple_pd::remote::counts(), (0, 1));
    let mut n = 0;
    assert!(until(&mut engine, &mut b, 10, |x, _| {
        n += 1;
        n > 4 && (x - wet).abs() < 1e-4
    }));
    assert_eq!(b.status()["pdc"], pdc);
    assert_eq!(b.status()["pdCrashed"], json!([]));

    // Its process dies: bypassed (dry, still 64 frames late), reported, the song plays on.
    assert_eq!(ripple_native::pd_host::kill(hash), 1);
    let hex = format!("{hash:016x}");
    assert!(until(&mut engine, &mut b, 10, |x, s| {
        s["pdCrashed"] == json!([hex]) && (x - dry).abs() < 1e-4 && s["playing"] == true
    }));
    // Restart: a new process, its parameter sent again.
    let r = b
        .handle(msg(json!({ "type": "pdrestart", "hash": hex })))
        .unwrap();
    assert_eq!(r["restarted"], 1, "{r}");
    let mut seen = (0.0, Value::Null);
    assert!(
        until(&mut engine, &mut b, 10, |x, s| {
            seen = (x, s["pdCrashed"].clone());
            (x - wet).abs() < 1e-4 && s["pdCrashed"] == json!([])
        }),
        "restarted: {seen:?}"
    );

    // Back in the app.
    let off = b
        .handle(msg(json!({ "type": "pdisolate", "on": false })))
        .unwrap();
    assert_eq!(off["failed"], json!([]));
    let mut n = 0;
    let mut seen = 0.0;
    assert!(
        until(&mut engine, &mut b, 10, |x, _| {
            n += 1;
            seen = x;
            n > 4 && (x - wet).abs() < 1e-4
        }),
        "back in the app: {seen} {:?}",
        ripple_pd::remote::counts()
    );
    assert_eq!(ripple_pd::remote::counts(), (1, 0));
}
