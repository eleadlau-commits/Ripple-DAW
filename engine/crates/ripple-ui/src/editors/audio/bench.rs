//! The clip view's frame gate (tests/clipview_bench.rs): the 500-track song with a
//! 10-minute recording on its first track, warped with 200 warp markers, open in the clip view.

use std::sync::Arc;

use ripple_song::json::parse;
use ripple_song::Value;

use crate::bridge::NullBridge;
use crate::clips::{Peaks, PeaksBuilder, SourceKey};
use crate::Workspace;

/// The recording's length (s) and its warp markers.
pub const SECONDS: f64 = 600.0;
pub const MARKERS: usize = 200;

/// A 10-minute overview made as a reader would (in slices), of a tone that swells and fades.
pub fn long_peaks() -> Arc<Peaks> {
    let rate = 48_000u32;
    let total = (SECONDS * rate as f64) as usize;
    let mut b = PeaksBuilder::new(2, rate);
    let mut buf = vec![0f32; 2 * 48_000];
    let mut at = 0usize;
    while at < total {
        let n = (total - at).min(48_000);
        for i in 0..n {
            let k = (at + i) as f32;
            let env = 0.5 + 0.5 * (k / 24_000.0).sin();
            let x = env * (k * 0.05).sin() * 0.8;
            buf[2 * i] = x;
            buf[2 * i + 1] = x * 0.7;
        }
        b.push(&buf[..2 * n]);
        at += n;
    }
    Arc::new(b.finish(SourceKey::of_bytes(b"clip-view-bench")))
}

/// The bench's Workspace: [`crate::bench::song`] with the long clip, open in the clip view.
pub fn workspace() -> Workspace {
    ripple_bridge::registry::install();
    let mut song = crate::bench::song();
    let add = format!(
        r#"{{"cmd":"addClip","lane":1,"at":0,"media":"m-long","seconds":{SECONDS},"text":"Long take","warp":{{"on":true,"bpm":120,"mode":"complex"}}}}"#
    );
    song.apply(&parse(&add).expect("json"))
        .expect("the long clip");
    let id = song
        .items()
        .iter()
        .find(|i| i.get("text").and_then(Value::as_str) == Some("Long take"))
        .and_then(|i| i.get("id"))
        .cloned()
        .expect("its id");
    // 200 markers, every 3 s, each a little off the grid (a played take).
    let markers: Vec<String> = (0..MARKERS)
        .map(|i| {
            let s = i as f64 * 3.0;
            let b = i as f64 * 6.0 + if i % 2 == 1 { 0.125 } else { 0.0 };
            format!(r#"{{"s":{s},"b":{b}}}"#)
        })
        .collect();
    let set = format!(
        r#"{{"cmd":"setWarp","id":{},"changes":{{"markers":[{}]}}}}"#,
        id.to_json(),
        markers.join(",")
    );
    song.apply(&parse(&set).expect("json"))
        .expect("the markers");
    song.clear_history();
    let mut ws = Workspace::new(song, Box::new(NullBridge::default()));
    ws.view.selected = 1;
    let id = match id {
        Value::Str(s) => s,
        v => v.to_json(),
    };
    ws.open_clip(&id);
    let peaks = long_peaks();
    ws.clip_view_peaks("m-long", peaks);
    ws
}
