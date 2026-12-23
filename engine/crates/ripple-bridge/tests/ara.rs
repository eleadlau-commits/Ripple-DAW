//! ARA through the bridge (desktop): an ARA plug-in in a track's first effect slot takes the
//! track's clips (they leave the engine and go to the plug-in in the `ara` message), the song's
//! archive is restored onto them before the plug-in loads, the plug-ins' edits come back as
//! archives to save with the song, and the plug-in taken away gives the clips back to the
//! engine (song.js syncAra, loadAra, keepAraArchives).

mod common;
use common::*;
use ripple_bridge::{EngineBridge, SongChange};
use ripple_song::json::parse;
use ripple_song::Value;
use std::path::PathBuf;

/// Builds the ARA test plug-in (crates/ripple-testara) as a .vst3 bundle: its path.
fn test_ara() -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let ok = std::process::Command::new(cargo)
        .current_dir(&root)
        .args(["build", "-q", "-p", "ripple-testara"])
        .status()
        .expect("cargo runs")
        .success();
    assert!(ok, "the ARA test plug-in builds");
    let (lib, arch, ext) = if cfg!(windows) {
        ("ripple_testara.dll", "x86_64-win", "vst3")
    } else if cfg!(target_os = "macos") {
        ("libripple_testara.dylib", "MacOS", "")
    } else {
        ("libripple_testara.so", "x86_64-linux", "so")
    };
    let target = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("target"));
    let built = target.join("debug").join(lib);
    let dir = std::env::temp_dir().join(format!("ripple-bridge-ara-{}", std::process::id()));
    let contents = dir.join("Test ARA.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Test ARA");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(&built, &dest).unwrap();
    let found = ripple_native::ripple_vst3::find(std::slice::from_ref(&dir));
    found[0].to_str().unwrap().to_string()
}

fn apply(song: &mut ripple_song::Song, b: &mut ripple_bridge::NativeBridge, cmd: &str) {
    song.apply(&parse(cmd).unwrap()).unwrap();
    let ops = song.take_log();
    b.song_changed(song, &SongChange::ops(ops));
}

/// The ids of the demo's clips on lane `lane`.
fn clips_on(song: &ripple_song::Song, lane: f64) -> Vec<String> {
    let rid = song.room_id();
    let mut v: Vec<String> = song
        .items()
        .iter()
        .filter(|i| {
            i.get("room") == Some(&rid) && i.get("kind").and_then(Value::as_str) == Some("memo")
        })
        .filter(|i| {
            i.get("lane").and_then(Value::as_f64) == Some(lane)
                && i.get("at").and_then(Value::as_f64).is_some()
        })
        .filter_map(|i| i.get("id").and_then(Value::as_str).map(String::from))
        .collect();
    v.sort();
    v
}

#[test]
fn an_ara_plugin_takes_its_tracks_clips_and_gives_them_back() {
    let path = test_ara();
    let mut song = demo();
    let ids = clips_on(&song, 0.0);
    assert!(!ids.is_empty(), "the demo has clips on its first track");
    song.apply(
        &parse(&format!(
            r#"{{"cmd":"setPlugin","lane":0,"slot":0,"plugin":{{"path":{},"name":"Test ARA"}}}}"#,
            Value::from(path.as_str()).to_json()
        ))
        .unwrap(),
    )
    .unwrap();
    let _ = song.take_log();
    let mut b = manual();
    // The song's archive (its project's ARA folder): the first clip at half its gain.
    let archive = format!("RTARA1\n{}\t0.5\n", ids[0]);
    b.load_ara(
        "org.ripple.testara",
        "org.ripple.testara.archive.1",
        archive.as_bytes(),
    );
    b.open_song(&song);
    assert_eq!(b.plugin_status(0, 0).and_then(|s| s.error), None);
    assert_eq!(
        b.ara_lanes(&song),
        vec![(0, 0)],
        "the track's clips are the plug-in's"
    );
    let doc = b
        .backend()
        .ara_document("org.ripple.testara")
        .expect("its document");
    let regions: Vec<String> = doc
        .regions()
        .into_iter()
        .map(|(t, id)| {
            assert_eq!(t, 0);
            id
        })
        .collect();
    let mut regions = regions;
    regions.sort();
    assert_eq!(regions, ids, "every clip of the track is the plug-in's");
    // The engine doesn't play them itself.
    let memory = b.sync_state().memory();
    let placed = memory.lines().next().unwrap_or("").to_string();
    for id in &ids {
        assert!(
            !placed.contains(&format!("\"{id}:")),
            "{id} left the engine: {placed}"
        );
    }
    // Its edits, to keep with the song: the restored archive.
    let kept = b.ara_archives();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].factory, "org.ripple.testara");
    assert!(String::from_utf8_lossy(&kept[0].bytes).contains(&format!("{}\t0.5", ids[0])));
    let file = ripple_bridge::ara::ara_file_name(&kept[0].factory, &kept[0].bytes);
    assert!(file.starts_with("org.ripple.testara-") && file.ends_with(".araarchive"));
    // A clip moved on the track goes to the plug-in, not the engine.
    apply(
        &mut song,
        &mut b,
        &format!(r#"{{"cmd":"moveClip","id":"{}","at":2.5}}"#, ids[0]),
    );
    let placed = b.sync_state().memory();
    assert!(!placed
        .lines()
        .next()
        .unwrap_or("")
        .contains(&format!("\"{}:", ids[0])));
    // The plug-in taken away: the clips are the engine's again.
    apply(
        &mut song,
        &mut b,
        r#"{"cmd":"setPlugin","lane":0,"slot":0,"plugin":null}"#,
    );
    assert!(b.ara_lanes(&song).is_empty());
    let placed = b.sync_state().memory();
    for id in &ids {
        assert!(
            placed
                .lines()
                .next()
                .unwrap_or("")
                .contains(&format!("\"{id}:")),
            "{id} is the engine's again"
        );
    }
}
