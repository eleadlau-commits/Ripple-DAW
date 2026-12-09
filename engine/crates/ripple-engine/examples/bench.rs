//! Prints how much of the audio thread the mix uses, for several track counts and buffers.
//! cargo run --release --example bench

use ripple_engine::bench;

fn main() {
    println!(
        "{:>7} {:>6} {:>10} {:>10} {:>8} {:>8}",
        "tracks", "block", "mean us", "worst us", "load", "worst"
    );
    for effects in [false, true] {
        println!(
            "{}",
            if effects {
                "every track with EQ, compressor and both sends (reverb, delay):"
            } else {
                "clips only:"
            }
        );
        report(effects);
    }
}

fn report(effects: bool) {
    for &block in &[64, 128, 256] {
        for &tracks in &[8, 32, 64, 128] {
            let r = bench::run_with(tracks, 4, block, 2000, effects);
            println!(
                "{:>7} {:>6} {:>10.1} {:>10.1} {:>7.1}% {:>7.1}%",
                r.tracks,
                r.block,
                r.mean_us,
                r.worst_us,
                r.load() * 100.0,
                r.worst_load() * 100.0
            );
        }
    }
}
