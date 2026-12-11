//! How much CPU a bowed violin costs: `cargo run --release -p ripple-physmod --example bench`.

use ripple_physmod::bowed::{Gesture, OVERSAMPLE};
use ripple_physmod::{Violin, BLOCK, SAMPLE_RATE};
use std::time::Instant;

fn main() {
    let mut v = Violin::default();
    let g = Gesture {
        bow_speed: 0.2,
        bow_force: 0.5,
        vibrato_cents: 15.0,
        ..Default::default()
    };
    let seconds = 30.0;
    let blocks = (seconds * SAMPLE_RATE) as usize / BLOCK;
    let mut out = [0.0f32; BLOCK];
    // Warm up.
    for _ in 0..1000 {
        v.process(&g, &mut out);
    }
    let start = Instant::now();
    let mut sink = 0.0;
    for _ in 0..blocks {
        v.process(&g, &mut out);
        sink += out[0];
    }
    let took = start.elapsed().as_secs_f64();
    let per_block = took / blocks as f64 * 1e6;
    let budget = BLOCK as f64 / SAMPLE_RATE as f64 * 1e6;
    println!(
        "bowed violin (string ×{OVERSAMPLE} oversampled + 30-mode body), {seconds} s of audio"
    );
    println!(
        "  {:.2} µs per {BLOCK}-sample block ({:.0} µs budget)",
        per_block, budget
    );
    println!(
        "  {:.0}× real time: about that many voices per core, each with its own body",
        budget / per_block
    );
    std::hint::black_box(sink);
}
