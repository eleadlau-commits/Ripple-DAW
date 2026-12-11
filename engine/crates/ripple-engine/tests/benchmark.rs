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

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn a_whole_mix_of_32_tracks_at_64_frames_leaves_headroom() {
    // Groups, gates (some closed for long enough to go denormal if they could), saturators,
    // sidechained compressors, utilities, sends, the master glue and limiter.
    let r = bench::run_mix(32, 64, 2000);
    println!(
        "{r:?} load {:.1}% worst {:.1}%",
        r.load() * 100.0,
        r.worst_load() * 100.0
    );
    assert!(
        r.load() < 0.35,
        "a 32-track mix uses {:.1}% of the audio thread",
        r.load() * 100.0
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn long_midi_clips_cost_the_same_late_in_a_song() {
    let early = bench::run_long_midi(16, 4800, 32, 2000, 0.0);
    let late = bench::run_long_midi(16, 4800, 32, 2000, 590.0);
    println!("early {early:?}\nlate {late:?}");
    // The voices differ a little from moment to moment; the lookup must not add up.
    assert!(
        late.mean_us < early.mean_us * 2.0 + 5.0,
        "late {:.1} us vs early {:.1} us",
        late.mean_us,
        early.mean_us
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn sixteen_drum_rack_tracks_with_busy_midi_leave_headroom() {
    // 16 Drum Racks, three hits every 1/16 s each: 256 sample voices, stealing all the time.
    let r = bench::run_drums(16, 128, 2000);
    println!(
        "{r:?} load {:.1}% worst {:.1}%",
        r.load() * 100.0,
        r.worst_load() * 100.0
    );
    assert!(
        r.load() < 0.25,
        "16 drum racks use {:.1}% of the audio thread",
        r.load() * 100.0
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn sixteen_tracks_of_auto_filter_chorus_and_multiband_leave_headroom() {
    // Three of the heavier devices on every track (about 0.5% of the thread each track).
    let r = bench::run_modulation(16, 128, 2000, false);
    println!(
        "{r:?} load {:.1}% worst {:.1}%",
        r.load() * 100.0,
        r.worst_load() * 100.0
    );
    assert!(
        r.load() < 0.25,
        "16 tracks of modulation and multiband use {:.1}% of the audio thread",
        r.load() * 100.0
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn thirty_two_wavetable_tracks_leave_headroom() {
    // 32 Wavetable tracks of 8 voices (two morphing oscillators, sub, ladder into band-pass,
    // modulated): 256 voices. Before the batched voice loop (M16) they took about a third of a
    // fast desktop core; after it under 20% there, and about 31% on CI's slower shared runners.
    let r = bench::run_wavetable(32, 8, 1, 128, 1000);
    println!(
        "{r:?} load {:.1}% worst {:.1}%",
        r.load() * 100.0,
        r.worst_load() * 100.0
    );
    assert!(
        r.load() < 0.45,
        "256 Wavetable voices use {:.1}% of the audio thread",
        r.load() * 100.0
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn clip_envelopes_cost_little_more_than_plain_clips() {
    // 128 clips with equal-power fades and gain and pan envelopes, against the same clips plain
    // (before M16 the envelopes made them about eight times dearer).
    let plain = bench::run_shaped_clips(64, 128, 2000, false);
    let shaped = bench::run_shaped_clips(64, 128, 2000, true);
    println!("plain {plain:?}\nshaped {shaped:?}");
    assert!(
        shaped.mean_us < 4.0 * plain.mean_us + 10.0,
        "shaped {:.1} us vs plain {:.1} us",
        shaped.mean_us,
        plain.mean_us
    );
}
