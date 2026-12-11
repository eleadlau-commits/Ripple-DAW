//! The engine's speed gate, run in CI in release mode: the M0 target is 32 tracks at a
//! 128-frame buffer with plenty of headroom. Ignored in debug builds, where timings mean nothing.

use ripple_engine::bench;
use std::sync::{Mutex, MutexGuard};

/// The timing tests take turns: run side by side they would measure each other.
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn thirty_two_tracks_at_128_frames_leave_headroom() {
    let _turn = turn();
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
    let _turn = turn();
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
    let _turn = turn();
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
    let _turn = turn();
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
    let _turn = turn();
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
    let _turn = turn();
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
    let _turn = turn();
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
    let _turn = turn();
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
    let _turn = turn();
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

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn sixteen_tracks_of_each_round_two_effect_leave_headroom() {
    let _turn = turn();
    // Echo, Drum Buss, Roar, Shifter, Vocoder and Hybrid Reverb, each on 16 tracks at once
    // (bench::FX2_ROWS). The heaviest, the convolution reverb, takes about a quarter of a fast
    // desktop core here.
    for (which, name) in bench::FX2_ROWS.iter().enumerate() {
        let r = best_of(3, || bench::run_fx2(16, 128, 600, which as u32));
        println!("{name}: load {:.1}%", r.load() * 100.0);
        assert!(
            r.load() < 0.6,
            "16 tracks of {name} use {:.1}% of the audio thread",
            r.load() * 100.0
        );
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn sixteen_drift_and_fm_tracks_leave_headroom() {
    let _turn = turn();
    // 16 tracks of 8 voices each: Drift about 12% of a fast desktop core, FM about 10% (30%
    // before M17's batched voices). The gates run side by side on shared CI machines: the
    // quietest of three runs is the measure.
    for fm in [false, true] {
        let r = best_of(3, || bench::run_synth2(16, 8, 128, 600, fm));
        let name = if fm { "FM" } else { "Drift" };
        println!("{name}: load {:.1}%", r.load() * 100.0);
        assert!(
            r.load() < 0.75,
            "16 {name} tracks use {:.1}% of the audio thread",
            r.load() * 100.0
        );
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn an_fm_voice_costs_at_most_four_built_in_synth_voices() {
    let _turn = turn();
    // Against the built-in synth on the same machine, so it holds on slow runners too. Voice by
    // voice FM took about 7 times the synth's time; with its voices side by side (M17) about 2.
    let synth = best_of(3, || bench::run_synth(16, 8, 128, 600));
    let fm = best_of(3, || bench::run_synth2(16, 8, 128, 600, true));
    println!("synth {synth:?}\nfm {fm:?}");
    assert!(
        fm.mean_us < 4.0 * synth.mean_us,
        "FM {:.1} us against the built-in synth's {:.1} us ({:.1} times)",
        fm.mean_us,
        synth.mean_us,
        fm.mean_us / synth.mean_us
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn moving_a_spectral_setting_every_block_costs_little_more_than_holding_it() {
    let _turn = turn();
    // Spectral Resonator's comb and Spectral Time's per-bin delays are read only at a hop
    // (every 512 frames). Worked out on every block a setting moved (automation, a macro), at
    // 32 frames they cost about 6 times the effect itself; worked out at the hop, about 1.6.
    let rows = bench::fx3_rows();
    for (which, index, from, to) in [(5, 1, 40.0, 60.0), (6, 11, 0.0, 1.0)] {
        let (what, code, effect) = &rows[which];
        let still = best_of(3, || {
            bench::run_device_auto(16, 32, 1500, *code, effect, None)
        });
        let auto = Some((index, from, to));
        let moving = best_of(3, || {
            bench::run_device_auto(16, 32, 1500, *code, effect, auto)
        });
        println!("{what}: still {still:?}\nmoving {moving:?}");
        assert!(
            moving.mean_us < 3.0 * still.mean_us,
            "{what}: {:.1} us moving against {:.1} us still ({:.1} times)",
            moving.mean_us,
            still.mean_us,
            moving.mean_us / still.mean_us
        );
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn routing_a_song_in_one_block_grows_about_linearly_with_the_tracks() {
    let _turn = turn();
    // Each route the commands set checks for a loop. That check scanned every track for each
    // track it passed (quadratic: 128 tracks took 3.3 times 64's); it now skips tracks nothing
    // listens to, so twice the tracks takes about twice the time (1.7 times measured).
    let small = (0..3)
        .map(|_| bench::run_routing_burst(64, 20))
        .fold(f64::MAX, f64::min);
    let big = (0..3)
        .map(|_| bench::run_routing_burst(128, 20))
        .fold(f64::MAX, f64::min);
    println!("64 tracks {small:.1} us, 128 tracks {big:.1} us");
    assert!(
        big < 2.6 * small,
        "routing 128 tracks took {big:.1} us against 64 tracks' {small:.1} us ({:.1} times)",
        big / small
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn workers_speed_up_64_heavy_tracks() {
    let _turn = turn();
    // Only where there are cores to spare: CI's shared runners have 4. Independent tracks run
    // side by side on one fewer workers than cores (M18): about 2.3 to 3 times as fast with 3
    // workers. The gate only asks for a fifth off, so a busy runner still passes.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    if cores < 4 {
        println!("{cores} cores: skipped");
        return;
    }
    let workers = cores - 1;
    for (what, run) in bench::MULTICORE_ROWS {
        if what.starts_with("Hybrid") {
            continue; // memory-bound and slow to set up; in the bench example
        }
        // Measured in turns, alone then with workers, up to three rounds: a neighbour that
        // takes a core away for a while (CI runners are shared) costs a round, not the gate.
        let (mut one, mut many) = (f64::MAX, f64::MAX);
        for _ in 0..3 {
            one = one.min(best_of(3, || bench::with_workers(0, || run(300))).mean_us);
            many = many.min(best_of(3, || bench::with_workers(workers, || run(300))).mean_us);
            if many < 0.8 * one {
                break;
            }
        }
        println!("{what}: {one:.0} us alone, {many:.0} us with {workers} workers");
        assert!(
            many < 0.8 * one,
            "{what}: {many:.0} us with {workers} workers against {one:.0} us alone ({:.2} times)",
            many / one
        );
    }
}

/// The run with the lowest load of `n` (other tests and machines only ever add time).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn instrument_and_drum_racks_leave_headroom() {
    let _turn = turn();
    // 32 tracks of an 8-chain Instrument Rack (an 8-note chord split over the chains, an EQ in
    // each) about 26% of a fast desktop core; 32 Drum Racks of 16 pad chains, each with an EQ,
    // and a return, about 38%. The quietest of three runs is the measure.
    let r = best_of(3, || bench::run_instrument_rack(32, 128, 600, 8, true));
    println!("Instrument Rack: load {:.1}%", r.load() * 100.0);
    assert!(
        r.load() < 0.75,
        "32 Instrument Racks of 8 chains use {:.1}% of the audio thread",
        r.load() * 100.0
    );
    let r = best_of(3, || bench::run_drum_rack(32, 128, 600, true));
    println!("Drum Rack: load {:.1}%", r.load() * 100.0);
    assert!(
        r.load() < 0.9,
        "32 Drum Racks of 16 pad chains use {:.1}% of the audio thread",
        r.load() * 100.0
    );
}

fn best_of(n: usize, mut run: impl FnMut() -> bench::Report) -> bench::Report {
    (0..n)
        .map(|_| run())
        .min_by(|a, b| a.load().total_cmp(&b.load()))
        .expect("at least one run")
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn sixteen_tracks_of_each_round_three_effect_leave_headroom() {
    let _turn = turn();
    // 16 tracks of each effects-round-three device (bench::fx3_rows). The heaviest, Spectral
    // Time with its delay sprayed, takes about a tenth of a fast desktop core here.
    for (which, (name, _, _)) in bench::fx3_rows().iter().enumerate() {
        let r = best_of(3, || bench::run_fx3(16, 128, 600, which));
        println!("{name}: load {:.1}%", r.load() * 100.0);
        assert!(
            r.load() < 0.6,
            "16 tracks of {name} use {:.1}% of the audio thread",
            r.load() * 100.0
        );
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn sixteen_tracks_of_each_registered_device_leave_headroom() {
    let _turn = turn();
    // 16 tracks of each device with a bench row in the registry (bench::device_rows, from
    // KindInfo::bench): a device in a file of its own is gated here by giving it one.
    let rows = bench::device_rows();
    assert!(
        rows.iter().any(|(_, code, _)| *code == 22),
        "Auto Pan has a row"
    );
    for (name, code, effect) in rows {
        let r = best_of(3, || bench::run_device(16, 128, 600, code, &effect));
        println!("{name}: load {:.1}%", r.load() * 100.0);
        assert!(
            r.load() < 0.6,
            "16 tracks of {name} use {:.1}% of the audio thread",
            r.load() * 100.0
        );
    }
    // And each registered instrument with a row on its parameters' holder
    // (bench::instrument_rows): 16 tracks playing a hit every 1/16.
    for (name, code, floats) in bench::instrument_rows() {
        let r = best_of(3, || bench::run_instrument(16, 128, 600, code, &floats));
        println!("{name}: load {:.1}%", r.load() * 100.0);
        assert!(
            r.load() < 0.6,
            "16 tracks of {name} use {:.1}% of the audio thread",
            r.load() * 100.0
        );
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn sixty_four_clips_warped_in_the_engine_leave_headroom() {
    use ripple_engine::stretch::Mode;
    let _turn = turn();
    // 64 tracks each warped as it plays, the tempo moving every 50 blocks, on one thread (the
    // browser's): Complex (a phase vocoder frame per clip every 1024 frames) takes about 40%
    // here; Beats and Texture (two grains a frame) a few percent.
    for (mode, limit) in [
        (Mode::Complex, 0.9),
        (Mode::Beats, 0.2),
        (Mode::Texture, 0.3),
    ] {
        let r = best_of(2, || bench::run_warped(64, 128, 1000, Some(mode)));
        println!(
            "{mode:?}: load {:.1}% worst {:.1}%",
            r.load() * 100.0,
            r.worst_load() * 100.0
        );
        assert!(
            r.load() < limit,
            "64 {mode:?} clips use {:.1}% of the audio thread",
            r.load() * 100.0
        );
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn sixteen_tracks_of_each_round_four_device_leave_headroom() {
    let _turn = turn();
    // 16 tracks of each round-four effect and modulator (bench::fx4_rows, modulator_rows),
    // and of each round-four instrument with 8 voices: a few percent each on a desktop core.
    for (which, (name, _, _)) in bench::fx4_rows().iter().enumerate() {
        let r = best_of(3, || bench::run_fx4(16, 128, 600, which));
        println!("{name}: load {:.1}%", r.load() * 100.0);
        assert!(
            r.load() < 0.4,
            "16 tracks of {name}: {:.1}%",
            r.load() * 100.0
        );
    }
    for (which, (name, _, _)) in bench::modulator_rows().iter().enumerate() {
        let r = best_of(3, || bench::run_modulator(16, 128, 600, which));
        println!("{name}: load {:.1}%", r.load() * 100.0);
        assert!(
            r.load() < 0.4,
            "16 tracks of {name}: {:.1}%",
            r.load() * 100.0
        );
    }
    for kind in [
        6u8,
        7,
        ripple_engine::kinds::granulator::CODE,
        ripple_engine::kinds::looplet::CODE,
        1,
    ] {
        let r = best_of(3, || bench::run_synth3(16, 8, 128, 600, kind));
        println!("instrument {kind}: load {:.1}%", r.load() * 100.0);
        assert!(
            r.load() < 0.75,
            "16 tracks of instrument {kind}: {:.1}%",
            r.load() * 100.0
        );
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn tension_and_split_racks_leave_headroom() {
    let _turn = turn();
    // 16 tracks of Tension, 8 bowed voices each with a body and sympathetic strings.
    let r = best_of(3, || bench::run_synth3(16, 8, 128, 600, 8));
    println!("Tension: load {:.1}%", r.load() * 100.0);
    assert!(
        r.load() < 0.75,
        "16 tracks of Tension: {:.1}%",
        r.load() * 100.0
    );
    // 64 tracks of a four-band Multiband Rack and of a Mid-Side Rack.
    for (split, chains) in [
        ([1.0, 4.0, 120.0, 1000.0, 6000.0], 4),
        ([2.0, 0.0, 0.0, 0.0, 0.0], 2),
    ] {
        let r = best_of(3, || bench::run_split_rack(64, 128, 600, chains, split));
        println!("split {split:?}: load {:.1}%", r.load() * 100.0);
        assert!(r.load() < 0.6, "64 split racks: {:.1}%", r.load() * 100.0);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "timings need a release build: cargo test --release"
)]
fn switched_off_tracks_cost_almost_nothing() {
    let _turn = turn();
    // 32 synth tracks holding chords, against the same 32 switched off: what is left is the
    // engine's own walk over the tracks (M21: deactivation skips them whole).
    let on = best_of(3, || bench::run_synth_off(32, 8, 128, 400, 0));
    let off = best_of(3, || bench::run_synth_off(32, 8, 128, 400, 32));
    println!("on {on:?}\noff {off:?}");
    assert!(
        off.mean_us < 0.1 * on.mean_us,
        "switched off {:.1} us against {:.1} us playing",
        off.mean_us,
        on.mean_us
    );
}
