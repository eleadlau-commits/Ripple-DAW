//! The frame-time gate (CI, release, Linux's software Vulkan): the 500-track song's scripted
//! scroll and zoom, each frame's work and render timed (src/bench.rs). The report goes to
//! `$RIPPLE_UI_BENCH_OUT` when set (CI puts it in the job's summary).
//!
//! The limits are for a shared 4-core CI machine drawing on the CPU (llvmpipe), so they catch
//! a UI that does per-track work every frame, not a slow GPU: a frame's work (egui's pass and
//! tessellation) at most 2 ms at p95 (0.25 ms on the machine it was written on), and work and
//! render together under 100 ms at p95 (llvmpipe draws 1600 x 900 in 7-27 ms here, by load).
//! `RIPPLE_UI_BENCH_RENDER=0` measures the work only (no GPU or software rasteriser there).

use ripple_ui::bench;

#[test]
fn five_hundred_tracks_scroll_and_zoom_within_budget() {
    if cfg!(debug_assertions) {
        // A debug build's numbers mean nothing: the script runs briefly, nothing is gated.
        let r = bench::run_headless_frames(false, 60).expect("runs");
        assert_eq!(r.frames, 60);
        return;
    }
    let render = std::env::var("RIPPLE_UI_BENCH_RENDER").map_or(true, |v| v != "0");
    let r = bench::run_headless(render).expect("the bench runs (a GPU or llvmpipe for --render)");
    let json = r.to_json();
    println!("{json}");
    if let Ok(p) = std::env::var("RIPPLE_UI_BENCH_OUT") {
        std::fs::write(&p, &json).expect("writes the report");
    }
    assert_eq!(r.frames, bench::FRAMES);
    assert!(
        r.vertices > 1000,
        "the frames draw the tracks ({} vertices)",
        r.vertices
    );
    assert!(r.work.p95 <= 2.0, "work p95 {:.3} ms > 2 ms", r.work.p95);
    if render {
        assert!(
            r.frame.p95 <= 100.0,
            "frame p95 {:.3} ms > 100 ms",
            r.frame.p95
        );
    }
    assert!(
        r.build_ms <= 10_000.0,
        "opening the song took {:.0} ms",
        r.build_ms
    );
}
