//! ARA through the page's messages: an ARA plug-in on a track plays the clips the page lists
//! for it (`ara`), its edits come back in the status and in its archive (`araarchive`), an
//! archive from the song is restored onto the clips (`araload`), and an export plays them too.

use ripple_native::{config, Backend, Msg};
use serde_json::json;
use std::path::PathBuf;

fn msg(v: serde_json::Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

/// Builds the ARA test plug-in (crates/ripple-testara) as a .vst3 bundle: (folder, path).
fn test_ara() -> (PathBuf, String) {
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
    let built = root.join("target/debug").join(lib);
    let dir = std::env::temp_dir().join(format!("ripple-native-ara-{}", std::process::id()));
    let contents = dir.join("Test ARA.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Test ARA");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(&built, &dest).unwrap();
    let found = ripple_native::ripple_vst3::find(std::slice::from_ref(&dir));
    (dir, found[0].to_str().unwrap().to_string())
}

/// The plug-in's stand-in for an edit in its window: a clip's gain.
fn set_gain(path: &str, id: &str, gain: f32) -> u32 {
    let bin = ripple_native::ripple_vst3::binary_of(std::path::Path::new(path));
    let id = std::ffi::CString::new(id).unwrap();
    unsafe {
        let lib = libloading::Library::new(bin).unwrap();
        let f = lib
            .get::<unsafe extern "C" fn(*const std::ffi::c_char, f32) -> u32>(
                b"ripple_testara_set_gain",
            )
            .unwrap();
        f(id.as_ptr(), gain)
    }
}

fn b64(bytes: &[u8]) -> String {
    ripple_native::ara::base64(bytes)
}

#[test]
fn an_ara_plugin_plays_a_tracks_clips_and_keeps_its_edits_with_the_song() {
    let (dir, path) = test_ara();
    let (mut b, mut engine) = Backend::new(config(256));
    let id = b.add_sample(vec![0.5; 96_000], vec![0.5; 96_000]);
    for m in [
        json!({ "type": "gain", "track": 0, "gain": 1 }),
        json!({ "type": "pan", "track": 0, "pan": 0 }),
        json!({ "type": "mute", "track": 0, "on": false }),
    ] {
        b.handle(msg(m));
    }
    // The song's archive, read from its folder: clip-a at half its gain.
    b.handle(msg(json!({ "type": "araload", "factory": "org.ripple.testara", "archive": "org.ripple.testara.archive.1", "data": b64(b"RTARA1\nclip-a\t0.5\n") })));
    let answer = b
        .handle(msg(
            json!({ "type": "plugin", "track": 0, "slot": 0, "path": path }),
        ))
        .unwrap();
    assert_eq!(answer["ara"], "org.ripple.testara", "{answer}");
    assert_eq!(answer["sandboxed"], false);
    let ara = json!({ "type": "ara", "bpm": 120, "beats": 4, "tracks": [{ "track": 0, "slot": 0, "name": "Vocal", "color": [1, 0.5, 0],
        "clips": [{ "id": "clip-a", "name": "Take 1", "media": "m1", "mediaName": "take.wav", "sample": id, "start": 0.0, "len": 1.0, "offset": 0.5, "sourceLen": 1.0 }] }] });
    b.handle(msg(ara.clone()));
    let doc = b.ara_document("org.ripple.testara").expect("its document");
    assert_eq!(doc.regions(), vec![(0, "clip-a".to_string())]);
    b.handle(msg(json!({ "type": "play" })));
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    engine.process(&mut l, &mut r);
    engine.process(&mut l, &mut r);
    let centre = 0.5f32.sqrt();
    assert!(
        (l[100] - 0.25 * centre).abs() < 1e-3,
        "the restored edit plays: {}",
        l[100]
    );
    // The plug-in read and analysed the recording; the status says so.
    b.collect();
    let s = b.status();
    assert_eq!(s["ara"]["analysed"], 1);
    assert_eq!(s["ara"]["edits"], 0);
    // An edit in its window: the status counts it, and the song's archive has it.
    assert_eq!(set_gain(&path, "clip-a", 0.25), 1);
    b.collect();
    assert_eq!(b.status()["ara"]["edits"], 1);
    engine.process(&mut l, &mut r);
    assert!((l[100] - 0.125 * centre).abs() < 1e-3, "{}", l[100]);
    let archives = b.handle(msg(json!({ "type": "araarchive" }))).unwrap();
    let list = archives["list"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["factory"], "org.ripple.testara");
    assert_eq!(list[0]["name"], "Ripple Test ARA");
    assert_eq!(list[0]["archive"], "org.ripple.testara.archive.1");
    let bytes = ripple_native::ara::unbase64(list[0]["data"].as_str().unwrap()).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("clip-a\t0.25"));

    // An export: its own plug-in, bound to the same document, plays the clip offline.
    let messages = vec![
        msg(json!({ "type": "gain", "track": 0, "gain": 1 })),
        msg(json!({ "type": "plugin", "track": 0, "slot": 0, "path": path })),
        msg(ara.clone()),
    ];
    let (_s, mut e) = b.offline(messages, 0);
    let (el, _) = ripple_native::render(&mut e, 4096, |_| {});
    assert!((el[2000] - 0.125 * centre).abs() < 1e-3, "{}", el[2000]);
    drop((_s, e));
    assert_eq!(
        doc.regions().len(),
        1,
        "an export leaves the live model as it was"
    );

    // The track's clips no longer go through ARA: the plug-in passes its input.
    b.handle(msg(json!({ "type": "ara", "tracks": [] })));
    assert!(doc.regions().is_empty());
    engine.process(&mut l, &mut r);
    assert!(l[100].abs() < 1e-6);
    // Another song: the documents go.
    b.handle(msg(json!({ "type": "plugin", "track": 0, "slot": 0 })));
    b.handle(msg(json!({ "type": "araclear" })));
    engine.process(&mut l, &mut r);
    b.collect();
    assert!(b.ara_document("org.ripple.testara").is_none());
    drop(doc);
    let _ = std::fs::remove_dir_all(dir);
}
