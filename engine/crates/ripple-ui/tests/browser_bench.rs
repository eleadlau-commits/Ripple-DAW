//! The browser's frame gate (CI, release): the 500-track song with the browser open on a place
//! of 20,000 samples, scrolled end to end, then searched as someone types, while the
//! arrangement runs the frame bench's script, under the frame bench's limits.

use ripple_ui::browser::bench;

#[test]
fn twenty_thousand_items_listed_and_searched_within_budget() {
    {
        let mut ws = bench::workspace();
        assert!(ws.browser.open);
        ws.browser.refresh();
        assert_eq!(ws.browser.rows.len(), bench::ITEMS);
    }
    if cfg!(debug_assertions) {
        let r = bench::run(false, 120).expect("runs");
        assert_eq!(r.frames, 120);
        return;
    }
    let render = std::env::var("RIPPLE_UI_BENCH_RENDER").map_or(true, |v| v != "0");
    let frames = ripple_ui::bench::FRAMES;
    let r = bench::run(render, frames).expect("the bench runs (a GPU or llvmpipe for --render)");
    let json = r.to_json();
    println!("{json}");
    if let Ok(p) = std::env::var("RIPPLE_UI_BROWSER_BENCH_OUT") {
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
