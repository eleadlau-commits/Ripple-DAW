//! The frame-time gate with the device panel open on a 12-device chain, every card with its
//! face and live meters (CI, release): the
//! 500-track song with [`bench::CHAIN`] on its first track, selected, through the same scripted
//! scroll, zoom and play as tests/frame_bench.rs, under the same limits.

use ripple_ui::bench;

#[test]
fn a_twelve_device_chain_open_within_budget() {
    let t0 = std::time::Instant::now();
    let ws = bench::devices_workspace();
    assert!(ws.devices.shown);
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
    if let Ok(p) = std::env::var("RIPPLE_UI_DEVICES_BENCH_OUT") {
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
