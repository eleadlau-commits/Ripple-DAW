//! The engine's speed gate, run in CI in release mode: the M0 target is 32 tracks at a
//! 128-frame buffer with plenty of headroom. Ignored in debug builds, where timings mean nothing.

use ripple_engine::bench;

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn thirty_two_tracks_at_128_frames_leave_headroom() {
    let r = bench::run(32, 4, 128, 4000);
    println!(
        "{r:?} load {:.1}% worst {:.1}%",
        r.load() * 100.0,
        r.worst_load() * 100.0
    );
    // The mix may use at most a quarter of the audio thread on average, leaving the rest for
    // effects and instruments later. Shared CI machines are noisy, so the worst block is only
    // reported, not gated.
    assert!(
        r.load() < 0.25,
        "32 tracks use {:.1}% of the audio thread",
        r.load() * 100.0
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn thirty_two_tracks_with_effects_leave_headroom() {
    // Every track with its EQ and compressor on and sending to the reverb and the delay.
    let r = bench::run_with(32, 4, 128, 4000, true);
    println!(
        "{r:?} load {:.1}% worst {:.1}%",
        r.load() * 100.0,
        r.worst_load() * 100.0
    );
    assert!(
        r.load() < 0.25,
        "32 tracks with effects use {:.1}% of the audio thread",
        r.load() * 100.0
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn thirty_two_synth_tracks_leave_headroom() {
    // 32 instrument tracks, each holding an 8-note chord on the built-in synth: 256 voices.
    let r = bench::run_synth(32, 8, 128, 2000);
    println!(
        "{r:?} load {:.1}% worst {:.1}%",
        r.load() * 100.0,
        r.worst_load() * 100.0
    );
    assert!(
        r.load() < 0.25,
        "256 synth voices use {:.1}% of the audio thread",
        r.load() * 100.0
    );
}
