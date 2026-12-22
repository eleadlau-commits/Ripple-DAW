//! The frame-time gate with the Session View open on its own (CI, release): 64 tracks by 64
//! scenes, a clip in three slots of four and 20 of them playing
//! ([`ripple_ui::session::bench`]), through the arrangement bench's script (the grid scrolled
//! down and across, then the transport playing), under the same limits as tests/frame_bench.rs.

use ripple_ui::bench;
use ripple_ui::session::bench as session;

#[test]
fn a_64_by_64_session_with_20_clips_playing_within_budget() {
    let t0 = std::time::Instant::now();
    let ws = session::workspace();
    assert!(ws.session.open && ws.session.full);
    assert_eq!(ws.session.playing_count(), session::PLAYING);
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
    if let Ok(p) = std::env::var("RIPPLE_UI_SESSION_BENCH_OUT") {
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
