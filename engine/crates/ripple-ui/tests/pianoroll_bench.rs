//! The frame-time gate with the piano roll open on a 5,000-note clip (CI, release): the
//! 500-track song with the clip on its first track, open in the roll, through the same scripted
//! scroll, zoom and play as tests/frame_bench.rs, under the same limits.

use ripple_song::json::{Obj, Value};
use ripple_ui::bench;
use ripple_ui::bridge::NullBridge;
use ripple_ui::Workspace;

pub const NOTES: usize = 5000;

/// The bench song with a 64-bar clip of 5,000 notes on track 1, open in the roll.
fn roll_workspace() -> Workspace {
    ripple_bridge::registry::install();
    let song = bench::song();
    let mut ws = Workspace::new(song, Box::new(NullBridge::default()));
    let bpm = ws.mirror().bpm();
    let beats = 256.0;
    let notes: Vec<Value> = (0..NOTES)
        .map(|i| {
            let mut n = Obj::new();
            n.insert("p", (36 + (i * 7) % 48) as f64);
            n.insert("t", i as f64 * beats / NOTES as f64);
            n.insert("d", 0.25);
            n.insert("v", (40 + (i * 13) % 87) as f64);
            Value::Obj(n)
        })
        .collect();
    let mut c = Obj::new();
    c.insert("cmd", "addMidiClip");
    c.insert("lane", 0.0);
    c.insert("at", 0.0);
    c.insert("len", beats * 60.0 / bpm);
    c.insert("name", "Dense");
    c.insert("notes", Value::Arr(notes));
    let made = ws.apply(Value::Obj(c)).expect("the clip");
    let id = made
        .get("id")
        .and_then(Value::as_str)
        .expect("its id")
        .to_string();
    ws.open_clip(&id);
    assert_eq!(ws.roll.notes.len(), NOTES);
    ws
}

#[test]
fn a_five_thousand_note_clip_open_within_budget() {
    let t0 = std::time::Instant::now();
    let ws = roll_workspace();
    assert!(ws.roll.showing());
    if cfg!(debug_assertions) {
        let r = bench::run_headless_on(ws, t0, false, 60).expect("runs");
        assert_eq!(r.frames, 60);
        return;
    }
    let render = std::env::var("RIPPLE_UI_BENCH_RENDER").map_or(true, |v| v != "0");
    let r = bench::run_headless_on(ws, t0, render, bench::FRAMES)
        .expect("the bench runs (a GPU or llvmpipe for --render)");
    let json = r.to_json();
    println!("{json}");
    if let Ok(p) = std::env::var("RIPPLE_UI_ROLL_BENCH_OUT") {
        std::fs::write(&p, &json).expect("writes the report");
    }
    assert_eq!(r.frames, bench::FRAMES);
    assert!(r.work.p95 <= 2.0, "work p95 {:.3} ms > 2 ms", r.work.p95);
    if render {
        assert!(
            r.frame.p95 <= 100.0,
            "frame p95 {:.3} ms > 100 ms",
            r.frame.p95
        );
    }
    assert!(
        r.build_ms <= 20_000.0,
        "opening the song took {:.0} ms",
        r.build_ms
    );
}
