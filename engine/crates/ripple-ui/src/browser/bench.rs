//! The browser's frame gate (CI, release; `tests/browser_bench.rs`): the 500-track bench song
//! with the browser open on a place of 20,000 samples, listed and scrolled end to end, then
//! searched as someone types (a key every 100 ms, the hits narrowing and widening again), while
//! the arrangement runs the frame bench's script (scroll, zoom, play), under its limits.

use std::time::Instant;

use crate::app::Workspace;
use crate::bench::{self, Report};
use crate::browser::content::{self, Entry};

/// Samples in the place.
pub const ITEMS: usize = 20_000;

/// What is typed, a key at a time (then taken back), over the gate's second half.
const TYPED: &str = "kick 12";

/// The Workspace with the browser open on a place of [`ITEMS`] samples (named as a sample
/// folder is: "Kick 12 Hard.wav"), its folder listed.
pub fn workspace() -> Workspace {
    let mut ws = bench::workspace();
    let b = &mut ws.browser;
    b.set_open(true);
    let dir = std::path::PathBuf::from("/bench/Samples");
    let id = content::add_place(&mut b.tree, &dir);
    let words = ["Kick", "Snare", "Hat", "Bass", "Pad", "Vox", "Loop", "FX"];
    let moods = ["Hard", "Soft", "Dusty", "Bright", "Deep"];
    let entries: Vec<Entry> = (0..ITEMS)
        .map(|i| Entry {
            name: format!("{} {} {}.wav", words[i % 8], i / 8, moods[i % 5]),
            dir: false,
        })
        .collect();
    content::fill(&mut b.tree, &id, &dir, Ok(entries));
    b.pick_category(&id);
    b.dirty();
    ws
}

/// The query at `step`: empty for the first half; then typed a key every 6 steps, and taken
/// back again.
pub fn query_at(step: usize, frames: usize) -> String {
    let half = frames / 2;
    if step < half {
        return String::new();
    }
    let k = (step - half) / 6;
    let n = TYPED.chars().count();
    let at = if (k / n).is_multiple_of(2) {
        k % n + 1
    } else {
        n - k % n
    };
    TYPED.chars().take(at).collect()
}

/// The gate: `frames` steps (rendered when `render`).
pub fn run(render: bool, frames: usize) -> Result<Report, String> {
    let t0 = Instant::now();
    let mut ws = workspace();
    let rows = bench::shown_rows(&mut ws);
    let height = bench::list_height();
    bench::run_headless_with(ws, t0, render, frames, &mut |ws, step| {
        bench::set_view(ws, &bench::view_at(step, rows, height));
        let b = &mut ws.browser;
        let q = query_at(step, frames);
        if q.is_empty() {
            // Listed: scrolled from the first row to the last over the first half.
            let half = (frames / 2).max(1) as f32;
            let full = ITEMS as f32 * super::ROW_H;
            b.scroll_to = Some(full * (step as f32 / half).min(1.0));
        } else {
            b.set_query(&q);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_query_is_typed_and_taken_back() {
        assert_eq!(query_at(0, 120), "");
        assert_eq!(query_at(60, 120), "k");
        assert_eq!(query_at(66, 120), "ki");
        assert_eq!(query_at(60 + 6 * 6, 120), "kick 12");
        assert_eq!(query_at(60 + 7 * 6, 120), "kick 12");
        assert_eq!(query_at(60 + 8 * 6, 120), "kick 1");
    }
}
