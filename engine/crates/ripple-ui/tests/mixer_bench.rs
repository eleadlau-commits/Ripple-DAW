//! The mixer's frame gate (CI, release): 200 strips with every meter moving each frame,
//! scrolled from the first strip to the last and back while the song plays, under the frame
//! bench's limits (tests/frame_bench.rs).

use ripple_ui::mixer::bench;

#[test]
fn two_hundred_strips_with_live_meters_within_budget() {
    {
        let mut ws = bench::workspace();
        assert!(ws.mixer.open);
        assert!(ws.tracks().len() >= bench::STRIPS);
    }
    if cfg!(debug_assertions) {
        let r = bench::run(false, 60).expect("runs");
        assert_eq!(r.frames, 60);
        return;
    }
    let render = std::env::var("RIPPLE_UI_BENCH_RENDER").map_or(true, |v| v != "0");
    let frames = ripple_ui::bench::FRAMES;
    let r = bench::run(render, frames).expect("the bench runs (a GPU or llvmpipe for --render)");
    let json = r.to_json();
    println!("{json}");
    if let Ok(p) = std::env::var("RIPPLE_UI_MIXER_BENCH_OUT") {
        std::fs::write(&p, &json).expect("writes the report");
    }
    assert_eq!(r.frames, frames);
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
