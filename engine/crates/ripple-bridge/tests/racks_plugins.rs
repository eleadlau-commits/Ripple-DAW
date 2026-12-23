//! What the native UI's rack and plug-in cards ask of the bridge: a rack's chains and macros
//! moved live by their paths (`chains.0.volume`, `macros.0.value`), and VST3 plug-ins listed,
//! loaded, read (status, latency, parameters, settings) and refused (why one didn't load), on
//! the test plug-in (crates/ripple-testplug).

mod common;
use common::*;
use ripple_bridge::{EngineBridge, LiveTarget, SongChange};
use ripple_song::{json, Song};

fn apply(song: &mut Song, b: &mut ripple_bridge::NativeBridge, cmd: &str) {
    let answer = song
        .apply(&json::parse(cmd).unwrap())
        .expect("the command runs");
    let mut change = SongChange::ops(song.take_log());
    change.note_answer(&answer);
    b.song_changed(song, &change);
}

#[test]
fn a_racks_chains_and_macros_move_live_by_their_paths() {
    let mut song = demo();
    let mut b = manual();
    b.open_song(&song);
    // Track 1 (the kick) through an Audio Effect Rack whose chain holds a Utility.
    apply(
        &mut song,
        &mut b,
        r#"{"cmd":"insertDevice","lane":0,"kind":"rack"}"#,
    );
    apply(
        &mut song,
        &mut b,
        r#"{"cmd":"insertDevice","lane":0,"kind":"utility","into":{"rack":"rack","chain":0}}"#,
    );
    let heard = play_from_start(&mut b, 48_000);
    assert!(rms(&heard.left) > 0.01);
    let chain = LiveTarget::Device {
        lane: 0,
        device: "rack".into(),
        field: "chains.0.volume".into(),
    };
    assert!(b.live(&chain, 0.0));
    let silent = play_from_start(&mut b, 48_000);
    assert!(
        rms(&silent.left) < rms(&heard.left) * 0.1,
        "the chain turned down is silent: {} {}",
        rms(&silent.left),
        rms(&heard.left)
    );
    b.end_live(&song, &chain);
    assert!(
        rms(&play_from_start(&mut b, 48_000).left) > 0.01,
        "and back"
    );
    // A macro's value, a zone's end and a send by path; no such chain: nothing sent.
    for (field, ok) in [
        ("macros.0.value", true),
        ("chains.0.pan", true),
        ("chains.5.volume", false),
        ("macros.40.value", false),
    ] {
        let t = LiveTarget::Device {
            lane: 0,
            device: "rack".into(),
            field: field.into(),
        };
        assert_eq!(b.live(&t, 0.5), ok, "{field}");
        b.end_live(&song, &t);
    }
}

/// Builds the test plug-in as a .vst3 bundle in a folder of its own; returns the folder.
fn test_plugin_folder(tag: &str) -> std::path::PathBuf {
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
    let dir = std::env::temp_dir().join(format!(
        "ripple-bridge-plugins-{tag}-{}",
        std::process::id()
    ));
    let contents = dir.join("Test Gain.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Test Gain");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(&built, &dest).unwrap();
    dir
}

#[test]
fn plug_ins_are_listed_loaded_read_and_refused() {
    let dir = test_plugin_folder("cards");
    let mut song = demo();
    let mut b = manual();
    b.open_song(&song);
    b.backend().set_plugin_folders(vec![dir.clone()]);
    let list = b.plugin_list();
    let gain = list
        .iter()
        .find(|p| p.error.is_none() && !p.instrument)
        .expect("the test plug-in is found")
        .clone();
    assert!(gain.path.ends_with(".vst3"), "{}", gain.path);
    assert_eq!(gain.cid.len(), 32, "its class id in hex");
    // Nothing in the slot: no status.
    assert_eq!(b.plugin_status(1, 0), None);
    apply(
        &mut song,
        &mut b,
        &format!(
            r#"{{"cmd":"setPlugin","lane":1,"slot":0,"plugin":{{"path":{},"cid":"{}","name":"{}","inApp":true}}}}"#,
            ripple_song::Value::from(gain.path.as_str()).to_json(),
            gain.cid,
            gain.name
        ),
    );
    let st = b.plugin_status(1, 0).expect("it runs");
    assert_eq!(st.name, gain.name);
    assert!(!st.sandboxed, "in the app, as asked");
    assert!(!st.crashed);
    assert_eq!(st.error, None);
    assert_eq!(st.late, (0, 0));
    let params = b.plugin_params(1, 0);
    assert!(!params.is_empty(), "its parameters");
    assert!(params.iter().all(|p| (0.0..=1.0).contains(&p.value)));
    let state = b.plugin_state(1, 0).expect("its settings");
    assert!(!state.is_empty());
    // A parameter moved live is the plug-in's.
    let p = &params[0];
    assert!(b.live(
        &LiveTarget::Plugin {
            lane: 1,
            slot: 0,
            id: p.id
        },
        0.25
    ));
    let moved = b.plugin_params(1, 0);
    assert!((moved[0].value - 0.25).abs() < 1e-6, "{}", moved[0].value);
    // One that isn't there says why.
    apply(
        &mut song,
        &mut b,
        r#"{"cmd":"setPlugin","lane":2,"slot":1,"plugin":{"path":"/nowhere/None.vst3","name":"None","inApp":true}}"#,
    );
    let st = b.plugin_status(2, 1).expect("a status");
    assert!(st.error.is_some(), "{st:?}");
    // Taken out: gone.
    apply(
        &mut song,
        &mut b,
        r#"{"cmd":"setPlugin","lane":1,"slot":0,"plugin":null}"#,
    );
    assert_eq!(b.plugin_status(1, 0), None);
    // Loaded again and the bridge dropped with it in place: the engine goes first.
    apply(
        &mut song,
        &mut b,
        &format!(
            r#"{{"cmd":"setPlugin","lane":1,"slot":0,"plugin":{{"path":{},"cid":"{}","inApp":true}}}}"#,
            ripple_song::Value::from(gain.path.as_str()).to_json(),
            gain.cid
        ),
    );
    drop(b);
    let _ = std::fs::remove_dir_all(dir);
}

/// The test plug-in's bundle path and class id (listed by the bridge).
fn test_gain(b: &mut ripple_bridge::NativeBridge, dir: &std::path::Path) -> (String, String) {
    b.backend().set_plugin_folders(vec![dir.to_path_buf()]);
    let p = b
        .plugin_list()
        .into_iter()
        .find(|p| p.error.is_none() && !p.instrument)
        .expect("the test plug-in is found");
    (p.path, p.cid)
}

#[test]
fn a_racks_chain_plays_a_plug_in_and_its_envelopes_play() {
    let dir = test_plugin_folder("chain");
    let mut song = demo();
    let mut b = manual();
    b.open_song(&song);
    let (path, cid) = test_gain(&mut b, &dir);
    let path = ripple_song::Value::from(path.as_str()).to_json();
    // Track 3 as an Instrument Rack whose second chain is the plug-in, with notes to play.
    for cmd in [
        r#"{"cmd":"setInstrument","lane":2,"kind":"instrumentRack"}"#.to_string(),
        r#"{"cmd":"addRackChain","lane":2,"rack":"instrumentRack"}"#.to_string(),
        format!(
            r#"{{"cmd":"setChainPlugin","lane":2,"rack":"instrumentRack","index":1,"plugin":{{"path":{path},"cid":"{cid}","name":"Test","inApp":true}}}}"#
        ),
        r#"{"cmd":"addMidiClip","lane":2,"at":0,"len":2,"notes":[{"p":60,"t":0,"d":1,"v":100},{"p":64,"t":1,"d":1,"v":100}]}"#.to_string(),
    ] {
        apply(&mut song, &mut b, &cmd);
    }
    assert!(
        b.skipped().iter().all(|s| !s.contains("plug-in")),
        "{:?}",
        b.skipped()
    );
    // On the chain's lane, slot -1 (lite.js chainPlugins).
    let lane = ripple_bridge::devices::chain_lane(2, 1);
    let st = b.plugin_status(lane, -1).expect("the chain's plug-in runs");
    assert_eq!(st.error, None, "{st:?}");
    // Taken off the chain: let go of.
    apply(
        &mut song,
        &mut b,
        r#"{"cmd":"setChainPlugin","lane":2,"rack":"instrumentRack","index":1,"plugin":null}"#,
    );
    assert_eq!(b.plugin_status(lane, -1), None);

    // A plug-in parameter's envelope, from the track and from a MIDI clip over it: the
    // engine plays them (its parameter moves as the song plays).
    apply(
        &mut song,
        &mut b,
        &format!(
            r#"{{"cmd":"setPlugin","lane":1,"slot":0,"plugin":{{"path":{path},"cid":"{cid}","name":"Test","inApp":true}}}}"#
        ),
    );
    let first = b.plugin_params(1, 0)[0].clone();
    assert!((first.value - 0.1).abs() > 0.1, "{first:?}");
    let id = first.id;
    apply(
        &mut song,
        &mut b,
        &format!(
            r#"{{"cmd":"setAutomation","lane":1,"key":"plug:0:{id}","points":[[0,0.1],[0.5,0.1]]}}"#
        ),
    );
    b.play();
    let _ = b.process(4800);
    let v = b.plugin_params(1, 0)[0].value;
    assert!((v - 0.1).abs() < 0.02, "the envelope moved it: {v}");
    drop(b);
    let _ = std::fs::remove_dir_all(dir);
}
