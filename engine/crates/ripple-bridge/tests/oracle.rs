//! The bridge against today's page: for the demo, the templates and the oracle songs
//! (scripts/bridge-songs.mjs; among them the demo's recordings warped in every mode, with warp
//! markers, clip envelopes, a groove and a tempo change; frozen tracks and groups at their
//! tempo and another; a comped take group), what the page's sync sends a fresh desktop engine (scripts/bridge-oracle.mjs:
//! app/web/lite/song.js on native.js's message list, with the audio it hands over) is played
//! on one engine, the bridge's own sync of the same song on another, and both must come out
//! bit for bit the same.
//!
//! The page's messages come from `BRIDGE_ORACLE` (a folder the script wrote: CI's browser job),
//! or the script is run here when node and the built wasm are at hand
//! (scripts/build-web.sh); without either the test says so and passes.

mod common;
use common::*;
use ripple_bridge::{EngineBridge, NativeBridge};
use ripple_native::{Backend, Msg};
use serde_json::Value as J;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// The folder of the page's messages, made now if it can be.
fn oracle_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("BRIDGE_ORACLE") {
        return Some(PathBuf::from(d));
    }
    let r = root();
    if !r.join("app/web/ripple_wasm.wasm").exists() || !r.join("app/web/ripple_song.wasm").exists()
    {
        eprintln!("oracle: the wasm isn't built (scripts/build-web.sh): not compared");
        return None;
    }
    let out = std::env::temp_dir().join(format!("ripple-bridge-oracle-{}", std::process::id()));
    let ok = std::process::Command::new("node")
        .arg(r.join("scripts/bridge-oracle.mjs"))
        .arg(&out)
        .current_dir(&r)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        eprintln!("oracle: node couldn't run scripts/bridge-oracle.mjs: not compared");
        return None;
    }
    Some(out)
}

fn read_samples(path: &Path) -> Vec<(u32, Vec<f32>, Vec<f32>)> {
    let b = std::fs::read(path).expect("samples.bin");
    let u = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let mut out = Vec::new();
    let mut at = 4;
    for _ in 0..u(0) {
        let id = u(at);
        let n = u(at + 4) as usize;
        at += 8;
        let left = (0..n).map(|i| f(at + 4 * i)).collect();
        at += 4 * n;
        let right = (0..n).map(|i| f(at + 4 * i)).collect();
        at += 4 * n;
        out.push((id, left, right));
    }
    out
}

/// Every `sample` key holding one of the page's ids, as the engine's.
fn map_samples(v: &mut J, ids: &HashMap<u64, u32>) {
    match v {
        J::Object(o) => {
            for (k, x) in o.iter_mut() {
                if k == "sample" {
                    if let Some(s) = x.as_u64().and_then(|s| ids.get(&s)) {
                        *x = J::from(*s);
                        continue;
                    }
                }
                map_samples(x, ids);
            }
        }
        J::Array(a) => a.iter_mut().for_each(|x| map_samples(x, ids)),
        _ => {}
    }
}

/// The lanes whose first scene holds a slot, for the songs whose slots are launched (`slots*`:
/// each at frame 0, on both engines).
fn launched(dir: &Path) -> Vec<usize> {
    let name = dir.file_name().unwrap().to_string_lossy().to_string();
    if !name.starts_with("slots") {
        return Vec::new();
    }
    let text = std::fs::read_to_string(dir.join("song.ripple")).unwrap();
    let song = ripple_song::Song::open(&text, 1_765_000_000_000.0, 7).expect("it opens");
    let room = song.room().as_obj().cloned().unwrap_or_default();
    let ses = ripple_song::session::session_of(&room);
    let first = ses
        .get("scenes")
        .and_then(|s| s.as_arr())
        .and_then(|s| s.first())
        .and_then(|s| s.get("id"))
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    let mut lanes: Vec<usize> = ses
        .get("slots")
        .and_then(|s| s.as_obj())
        .map(|o| {
            o.iter()
                .filter(|(_, v)| v.get(&first).is_some())
                .filter_map(|(k, _)| k.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    lanes.sort_unstable();
    lanes
}

/// The page's messages played from bar one on a fresh engine.
fn page_render(dir: &Path, frames: usize) -> (Vec<f32>, Vec<f32>, Vec<String>) {
    let (mut backend, mut engine) = Backend::new(config());
    let mut ids = HashMap::new();
    for (id, l, r) in read_samples(&dir.join("samples.bin")) {
        ids.insert(id as u64, backend.add_sample(l, r));
    }
    let list: Vec<J> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("messages.json")).unwrap()).unwrap();
    let mut refused = Vec::new();
    for mut m in list {
        map_samples(&mut m, &ids);
        let ty = m["type"].as_str().unwrap_or("").to_string();
        match serde_json::from_value::<Msg>(m) {
            Ok(msg) => {
                let _ = backend.handle(msg);
            }
            Err(e) => refused.push(format!("{ty}: {e}")),
        }
    }
    let _ = backend.handle(Msg::Play);
    let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
    let mut at = 0;
    while at < frames {
        let n = 128.min(frames - at);
        engine.process(&mut l[at..at + n], &mut r[at..at + n]);
        at += n;
        backend.collect();
    }
    (l, r, refused)
}

/// A port that answers nothing (the bridge's messages are only read).
struct Quiet;
impl ripple_bridge::Port for Quiet {
    fn post(&mut self, _: ripple_bridge::web::Outgoing) {}
    fn receive(&mut self) -> Vec<ripple_bridge::web::Incoming> {
        Vec::new()
    }
    fn now(&self) -> f64 {
        0.0
    }
}

fn bridge_render(dir: &Path, frames: usize) -> (Vec<f32>, Vec<f32>, Vec<String>) {
    let text = std::fs::read_to_string(dir.join("song.ripple")).unwrap();
    let song = ripple_song::Song::open(&text, 1_765_000_000_000.0, 7).expect("it opens");
    if std::env::var("BRIDGE_ORACLE_DUMP").is_ok() {
        // What the bridge says, beside the page's (to compare by eye).
        let mut w = ripple_bridge::WebBridge::new(Quiet, 64);
        let list = w.song_messages(&song);
        std::fs::write(
            dir.join("bridge.json"),
            serde_json::to_string(&list).unwrap(),
        )
        .unwrap();
    }
    let mut b = NativeBridge::manual_with(config());
    b.open_song(&song);
    for lane in launched(dir) {
        b.launch_slot(lane, 0, 0);
    }
    b.play();
    let out = b.process(frames);
    (out.left, out.right, b.skipped())
}

#[test]
fn the_bridge_plays_songs_as_the_page_does() {
    let Some(dir) = oracle_dir() else { return };
    let seconds: f64 = std::env::var("BRIDGE_ORACLE_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4.0);
    let frames = (seconds * 48_000.0) as usize;
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("messages.json").exists())
        .collect();
    names.sort();
    assert!(!names.is_empty(), "no songs in {}", dir.display());
    let mut failed = Vec::new();
    for d in &names {
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with("warp") {
            // The warped songs (scripts/bridge-songs.mjs) are compared warped.
            let text = std::fs::read_to_string(d.join("messages.json")).unwrap();
            assert!(
                text.contains("\"warp\":{"),
                "{name}: the page sent no warped clip"
            );
        }
        if name.starts_with("slots") {
            // Slots with envelopes (a return's envelope clip among them), warped ones stretched.
            let text = std::fs::read_to_string(d.join("messages.json")).unwrap();
            assert!(
                text.contains("\"env\":{"),
                "{name}: the page sent no slot envelopes"
            );
            assert!(!launched(d).is_empty(), "{name}: no slot to launch");
        }
        if name == "hybrid-ir" {
            let text = std::fs::read_to_string(d.join("messages.json")).unwrap();
            assert!(
                text.contains("\"deviceir\""),
                "{name}: the page gave no reverb its impulse response"
            );
        }
        if name == "frozen-tempo" {
            // A frozen recording under another tempo plays warped (Complex) on its hits.
            let text = std::fs::read_to_string(d.join("messages.json")).unwrap();
            assert!(
                text.contains("\"mode\":2"),
                "{name}: the page sent no warped frozen clip"
            );
        }
        let (pl, pr, refused) = page_render(d, frames);
        let (bl, br, skipped) = bridge_render(d, frames);
        let same = pl.iter().zip(&bl).all(|(a, b)| a.to_bits() == b.to_bits())
            && pr.iter().zip(&br).all(|(a, b)| a.to_bits() == b.to_bits());
        let first = pl
            .iter()
            .zip(&bl)
            .position(|(a, b)| a.to_bits() != b.to_bits());
        eprintln!(
            "{name}: page rms {:.5}, bridge rms {:.5}, {} (skipped {skipped:?}; the engine refused {refused:?})",
            rms(&pl),
            rms(&bl),
            if same { "the same".to_string() } else { format!("differ from frame {first:?}") },
        );
        // The songs of what the bridge once listed as skipped play it all now.
        let whole = ["frozen", "slots", "cv-external", "hybrid-ir"]
            .iter()
            .any(|p| name.starts_with(p));
        if !same || (whole && !skipped.is_empty()) {
            failed.push(name);
        }
    }
    assert!(
        failed.is_empty(),
        "played otherwise than the page: {failed:?}"
    );
}
