//! Prints how much of the audio thread the mix uses, for several track counts and buffers.
//! cargo run --release --example bench

use ripple_engine::bench;

fn main() {
    println!(
        "{:>7} {:>6} {:>10} {:>10} {:>8} {:>8}",
        "tracks", "block", "mean us", "worst us", "load", "worst"
    );
    // `-- round2`: only the round-two effects' and round-three instruments' rows;
    // `-- multicore`: only the worker pool's rows.
    let only_round2 = std::env::args().nth(1).as_deref() == Some("round2");
    let only_multicore = std::env::args().nth(1).as_deref() == Some("multicore");
    // `-- warp`: only the warped clips' rows and the browser's delay compensation (M19).
    // `-- deactivate`: only the deactivated tracks' rows (M21).
    if std::env::args().nth(1).as_deref() == Some("deactivate") {
        deactivated();
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("warp") {
        warp();
        browser_latency();
        return;
    }
    // `-- devices`: only the rows of devices in the registry that have one (KindInfo::bench).
    if std::env::args().nth(1).as_deref() == Some("devices") {
        devices();
        return;
    }
    // `-- tension`: only Tension's and the split racks' rows.
    if std::env::args().nth(1).as_deref() == Some("tension") {
        tension();
        return;
    }
    // `-- scheduling`: only anticipative processing's and the parallel racks' rows (M21).
    if std::env::args().nth(1).as_deref() == Some("scheduling") {
        scheduling();
        return;
    }
    // `-- round4`: only round four's rows (effects, modulators, instruments).
    if std::env::args().nth(1).as_deref() == Some("round4") {
        round4();
        return;
    }
    multicore();
    scheduling();
    if only_multicore {
        return;
    }
    // `-- round3`: only the round-three effects' rows.
    let only_round3 = std::env::args().nth(1).as_deref() == Some("round3");
    if !only_round3 {
        round2();
    }
    devices();
    round3();
    round4();
    tension();
    if only_round2 || only_round3 {
        return;
    }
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
    println!("the same EQ and compressor as devices of each track's free chain:");
    for &block in &[32, 128] {
        for &tracks in &[64, 128] {
            print(bench::run_free(tracks, 4, block, 2000));
        }
    }
    println!("instrument tracks, the built-in synth with 8 voices each:");
    for &block in &[64, 128, 256] {
        for &tracks in &[8, 32, 64] {
            print(bench::run_synth(tracks, 8, block, 1000));
        }
    }
    println!("32 synth tracks each holding a chord, without and with MIDI effects (arpeggiator in 16ths up two octaves, chord, scale, velocity):");
    for &block in &[64, 128] {
        print(bench::run_arp(32, block, 1000, false));
        print(bench::run_arp(32, block, 1000, true));
    }
    println!("instrument tracks, the Wavetable synth with 8 voices each (two oscillators, ladder into band-pass, modulated):");
    for &block in &[64, 128] {
        for &tracks in &[8, 32, 64] {
            print(bench::run_wavetable(tracks, 8, 1, block, 1000));
        }
    }
    println!("the same, unison 4 on both oscillators:");
    for &block in &[128] {
        for &tracks in &[8, 32, 64] {
            print(bench::run_wavetable(tracks, 8, 4, block, 1000));
        }
    }
    println!("a whole mix: groups of 8, gate, saturator, EQ, sidechained compressor, utility, sends, master glue and limiter:");
    for &block in &[32, 64, 128] {
        for &tracks in &[16, 32, 64] {
            print(bench::run_mix(tracks, block, 1000));
        }
    }
    println!(
        "the same mix under a tempo map (64 changes, ramps, time signatures) with the metronome:"
    );
    for &block in &[32, 128] {
        for &tracks in &[32, 64] {
            print(bench::run_mix_tempo(tracks, block, 1000));
        }
    }
    {
        use ripple_engine::params::DeviceParam::*;
        let sets: [(&str, &[ripple_engine::params::DeviceParam], bool); 3] = [
            (
                "the compressor's threshold and makeup",
                &[CompThreshold, CompMakeup],
                false,
            ),
            ("EQ mid frequency and gain", &[EqMidFreq, EqMid], false),
            ("a plug-in's gain (a plug-in on every track)", &[], true),
        ];
        for (name, set, plugin) in sets {
            println!("the whole mix, every track automating {name}:");
            for &block in &[32, 128] {
                print(bench::run_mix_auto(64, block, 1000, set, plugin));
            }
        }
    }
    println!("routing a whole song in one block (groups of 8, every compressor keyed by track 0), 32 frames:");
    for tracks in [64, 128] {
        let us = bench::run_routing_burst(tracks, 20);
        println!(
            "  {tracks:5} tracks  {us:8.1} us  {:5.1}% of the block",
            us / (32.0 / 48.0 * 1000.0) * 100.0
        );
    }
    println!("16 instrument tracks with 4,800-note clips, at 0 s and at 590 s:");
    for &block in &[32, 128] {
        for at in [0.0, 590.0] {
            print(bench::run_long_midi(16, 4800, block, 1000, at));
        }
    }
    println!(
        "tracks each with an Auto Filter (LFO and envelope), Chorus (ensemble) and Multiband:"
    );
    for &block in &[32, 128] {
        for &tracks in &[16, 32, 64] {
            print(bench::run_modulation(tracks, block, 1000, false));
        }
    }
    for (which, what) in [
        "Saturator 2x (warm)",
        "Saturator 4x (warm)",
        "Glue Compressor",
        "Limiter (look-ahead)",
        "EQ Eight (8 bands)",
        "Redux",
        "Utility (DC blocker)",
    ]
    .iter()
    .enumerate()
    {
        println!("tracks each with a {what}:");
        print(bench::run_inserts(64, 128, 1000, which as u32));
    }
    println!("the same, with a Reverb and a Delay insert on every track too:");
    for &block in &[32, 128] {
        for &tracks in &[32, 64] {
            print(bench::run_modulation(tracks, block, 1000, true));
        }
    }
    println!(
        "Drum Rack tracks, 16 pads each, three hits every 1/16 s (all 16 voices busy, stealing):"
    );
    for &block in &[32, 128] {
        for &tracks in &[16, 32] {
            print(bench::run_drums(tracks, block, 1000));
        }
    }
    println!("the same, every pad at its own pitch (untuned):");
    for &block in &[32, 128] {
        for &tracks in &[16, 32] {
            print(bench::run_drums_tuned(tracks, block, 1000, false));
        }
    }
    println!("tracks sending to all 8 returns (half pre-fader), each return with Auto Filter, Chorus, Phaser, Multiband, Delay and Reverb:");
    for &block in &[32, 128] {
        for &tracks in &[16, 64] {
            print(bench::run_returns(tracks, block, 1000));
        }
    }
    println!("synth tracks, 8-note chords under four drawn controller lanes (bend, mod wheel, CC 11, CC 74; a step every 5 ms):");
    for &block in &[32, 128] {
        for &tracks in &[16, 32] {
            print(bench::run_cc_midi(tracks, block, 1000, true));
        }
    }
    println!("the same notes without the lanes:");
    for &block in &[32, 128] {
        for &tracks in &[16, 32] {
            print(bench::run_cc_midi(tracks, block, 1000, false));
        }
    }
    println!(
        "synth tracks, sustain pedal down, a note every 1/16 s (all 16 voices ringing, stealing):"
    );
    for &block in &[32, 128] {
        for &tracks in &[16, 32] {
            print(bench::run_sustain(tracks, block, 1000));
        }
    }
    println!("session follow-action chain: every track switches clips on every bar (half audio, half MIDI):");
    for &(block, blocks) in &[(32, 9000), (128, 4000)] {
        for &tracks in &[32, 64] {
            print(bench::run_follow_chain(tracks, block, blocks));
        }
    }
    println!("the same chain run by the engine's session clock (slot tables, follow actions decided in the engine) under a ramped tempo map:");
    for &(block, blocks) in &[(32, 9000), (128, 4000)] {
        for &tracks in &[32, 64] {
            print(bench::run_engine_follow_chain(tracks, block, blocks));
        }
    }
    println!("tracks of two clips each (128 clips at 64 tracks), plain, then each with a clip envelope (equal-power fades, gain and pan points every 100 ms):");
    for &block in &[32, 128] {
        print(bench::run_shaped_clips(64, block, 2000, false));
        print(bench::run_shaped_clips(64, block, 2000, true));
    }
    println!("tracks with EQ and a send, then with a stem tap on every track and return (stems in one pass):");
    for &block in &[32, 128] {
        print(bench::run_taps(64, block, 2000, false));
        print(bench::run_taps(64, block, 2000, true));
    }
    println!("tracks each with an Audio Effect Rack of 8 chains (an EQ in each, two macros moving the first):");
    for &block in &[32, 128] {
        for &tracks in &[32, 64] {
            print(bench::run_rack(tracks, block, 1000, 8));
        }
    }
    println!("tracks with EQ and a send, then with the cue bus playing a preview:");
    for &block in &[32, 128] {
        print(bench::run_cue(64, block, 2000, false));
        print(bench::run_cue(64, block, 2000, true));
    }
    println!("128 tracks with EQ and a send, then every odd track taking Audio From the one before it (armed, monitoring) and every fourth keyed by track 0:");
    for &block in &[32, 128] {
        print(bench::run_audio_from(128, block, 2000, false));
        print(bench::run_audio_from(128, block, 2000, true));
    }
    println!("warped tracks (a recording at 100 bpm in a song near 120, the tempo moving every 50 blocks): a render played plainly, then warped in the engine as it plays, Tones, then Re-Pitch:");
    for &block in &[64, 128] {
        print(bench::run_warped(64, block, 2000, None));
        print(bench::run_warped(
            64,
            block,
            2000,
            Some(ripple_engine::stretch::Mode::Tones),
        ));
        print(bench::run_warped(
            64,
            block,
            2000,
            Some(ripple_engine::stretch::Mode::Repitch),
        ));
    }
    warp_spectral();
    browser_latency();
    // Racks of chains (M18), last, so the rows before compare with earlier runs as they were.
    println!("instrument tracks, an 8-note chord on the synth: plain, then through an Instrument Rack of 8 chains split by key (a synth in each), then with an EQ in each chain:");
    for &block in &[32, 128] {
        print(bench::run_synth(32, 8, block, 1000));
        print(bench::run_instrument_rack(32, block, 1000, 8, false));
        print(bench::run_instrument_rack(32, block, 1000, 8, true));
    }
    println!("drum tracks (16 pads, 3 hits every 16th, choke groups): the built-in pads, then a Drum Rack of 16 pad chains (a Drum Sampler each), then with an EQ on every pad and a return with an EQ:");
    for &block in &[32, 128] {
        print(bench::run_drums(32, block, 1000));
        print(bench::run_drum_rack(32, block, 1000, false));
        print(bench::run_drum_rack(32, block, 1000, true));
    }
    deactivated();
}

fn print(r: bench::Report) {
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

fn report(effects: bool) {
    for &block in &[32, 64, 128, 256] {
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

/// The worker pool: each row on the audio thread alone, then with the workers the desktop
/// app uses (one fewer than the cores), best of 3.
fn multicore() {
    let workers = ripple_engine::pool::default_workers();
    println!(
        "multicore, 64 tracks x 128 frames: one thread against {workers} workers more (best of 3):"
    );
    for (what, run) in bench::MULTICORE_ROWS {
        let best = |w: usize| {
            (0..3)
                .map(|_| bench::with_workers(w, || run(600)))
                .min_by(|a, b| a.mean_us.total_cmp(&b.mean_us))
                .unwrap()
        };
        let (one, many) = (best(0), best(workers));
        println!(
            "  {what}: {:.0} us ({:.0}%) -> {:.0} us ({:.0}%), {:.2}x",
            one.mean_us,
            one.load() * 100.0,
            many.mean_us,
            many.load() * 100.0,
            one.mean_us / many.mean_us
        );
    }
    // The same, with each block followed by the rest of its length (as the interface calls):
    // the workers sleep between blocks, so waking them is in the time.
    println!("the same, paced as the interface calls (one block every 2.67 ms; best of 3):");
    for (what, run) in bench::MULTICORE_ROWS {
        let best = |w: usize| {
            (0..3)
                .map(|_| bench::paced(|| bench::with_workers(w, || run(600))))
                .min_by(|a, b| a.mean_us.total_cmp(&b.mean_us))
                .unwrap()
        };
        let (one, many) = (best(0), best(workers));
        println!(
            "  {what}: {:.0} us ({:.0}%, worst {:.0}) -> {:.0} us ({:.0}%, worst {:.0}), {:.2}x",
            one.mean_us,
            one.load() * 100.0,
            one.worst_us,
            many.mean_us,
            many.load() * 100.0,
            many.worst_us,
            one.mean_us / many.mean_us
        );
    }
}

/// Anticipative processing (M21): 64 tracks paced as the interface calls, at 64 and 128
/// frames, without and with the tracks rendered a block ahead; then one heavy rack on one
/// track, on the audio thread alone and with its chains on the workers.
fn scheduling() {
    let workers = ripple_engine::pool::default_workers();
    println!(
        "anticipative processing, 64 tracks paced, {workers} workers: callback without -> with lookahead (best of 3):"
    );
    for block in [64, 128] {
        for (what, run) in bench::AHEAD_ROWS {
            let blocks = 96_000 / block;
            let one = |ahead: bool| {
                bench::paced(|| {
                    bench::with_workers(workers, || {
                        if ahead {
                            bench::with_ahead(|| run(block, blocks))
                        } else {
                            run(block, blocks)
                        }
                    })
                })
            };
            // Interleaved, best of 3 each (the machine may be shared).
            let (mut off, mut on) = (one(false), one(true));
            for _ in 0..2 {
                let (a, b) = (one(false), one(true));
                if a.mean_us < off.mean_us {
                    off = a;
                }
                if b.mean_us < on.mean_us {
                    on = b;
                }
            }
            println!(
                "  {what}, {block} frames: {:.0} us ({:.0}%, worst {:.0}) -> {:.0} us ({:.0}%, worst {:.0}), {:.2}x",
                off.mean_us,
                off.load() * 100.0,
                off.worst_us,
                on.mean_us,
                on.load() * 100.0,
                on.worst_us,
                off.mean_us / on.mean_us
            );
        }
    }
    // M23: the tracks several blocks ahead. The worst callback is what depth buys: a gap the
    // workers fall behind in is made up in the next ones instead of on the audio thread.
    let deep = ripple_engine::ahead::default_depth(64);
    println!(
        "anticipative depth, 64 heavy tracks (Instrument Rack, 8 synth chains with an EQ each), 64 frames paced, {workers} workers: one block -> {deep} blocks ahead (best of 3):"
    );
    {
        let blocks = 96_000 / 64;
        let one = |depth: usize| {
            bench::paced(|| {
                bench::with_workers(workers, || {
                    bench::with_ahead_depth(depth, || bench::run_heavy(64, blocks))
                })
            })
        };
        let (mut a, mut b) = (one(1), one(deep));
        for _ in 0..2 {
            let (x, y) = (one(1), one(deep));
            if x.mean_us < a.mean_us {
                a = x;
            }
            if y.mean_us < b.mean_us {
                b = y;
            }
        }
        println!(
            "  callback {:.0} us ({:.0}%, worst {:.0}) -> {:.0} us ({:.0}%, worst {:.0})",
            a.mean_us,
            a.load() * 100.0,
            a.worst_us,
            b.mean_us,
            b.load() * 100.0,
            b.worst_us
        );
    }
    println!("one heavy rack on one track, 2048 frames: one thread -> {workers} workers (chains side by side):");
    for (what, run) in [
        (
            "Drum Rack, 16 pads with an EQ each",
            (|b| bench::run_drum_rack(1, 2048, b, true)) as fn(usize) -> bench::Report,
        ),
        ("Instrument Rack, 8 synth chains with an EQ each", |b| {
            bench::run_instrument_rack(1, 2048, b, 8, true)
        }),
        ("Multiband Rack, 4 bands", |b| {
            bench::run_split_rack(1, 2048, b, 4, [1.0, 4.0, 200.0, 1000.0, 5000.0])
        }),
    ] {
        let (mut one, mut many) = (f64::MAX, f64::MAX);
        for _ in 0..3 {
            one = one.min(bench::with_workers(0, || run(400)).mean_us);
            many = many.min(bench::with_workers(workers, || run(400)).mean_us);
        }
        println!("  {what}: {one:.1} us -> {many:.1} us, {:.2}x", one / many);
    }
}

/// Effects round two and instruments round three, 64 tracks.
fn round2() {
    for (which, what) in bench::FX2_ROWS.iter().enumerate() {
        println!("tracks each with a {what}:");
        print(bench::run_fx2(64, 128, 1000, which as u32));
    }
    for (fm, what) in [
        (false, "Drift (pulse, ladder, drift, LFO)"),
        (true, "FM (4 operators, feedback, filter)"),
    ] {
        println!("instrument tracks, {what}, 8 voices each:");
        for &tracks in &[32, 64] {
            print(bench::run_synth2(tracks, 8, 128, 1000, fm));
        }
    }
}

/// Round four: effects, modulators and instruments, 64 tracks.
fn round4() {
    for (which, (what, _, _)) in bench::fx4_rows().iter().enumerate() {
        println!("tracks each with a {what}:");
        print(bench::run_fx4(64, 128, 1000, which));
    }
    for (which, (what, _, _)) in bench::modulator_rows().iter().enumerate() {
        println!("tracks each with an {what}:");
        print(bench::run_modulator(64, 128, 1000, which));
    }
    for (kind, what) in [
        (
            6u8,
            "Analog (two filters in series, two LFOs), 8 voices each",
        ),
        (7, "Electric (8 keys held each)"),
        (
            ripple_engine::kinds::granulator::CODE,
            "Granulator (8 notes held each, clouds of 120 ms grains, 30 a second)",
        ),
        (
            ripple_engine::kinds::looplet::CODE,
            "Looplet (8 notes held each, four heads: two tape, two grains)",
        ),
        (
            1,
            "Sampler in Slice mode (16 warped slices, a hit every 1/8)",
        ),
    ] {
        println!("instrument tracks, {what}:");
        for &tracks in &[32, 64] {
            print(bench::run_synth3(tracks, 8, 128, 1000, kind));
        }
    }
}

/// Tension (a physical-model string) and the Multiband and Mid-Side Racks.
fn tension() {
    println!("instrument tracks, Tension (bowed, a cello body, sympathetic strings, vibrato), 8 voices each:");
    for &tracks in &[16, 32] {
        print(bench::run_synth3(tracks, 8, 128, 1000, 8));
    }
    for (split, chains, what) in [
        ([0.0; 5], 4, "an Audio Effect Rack of 4 chains (plain)"),
        (
            [1.0, 4.0, 120.0, 1000.0, 6000.0],
            4,
            "a Multiband Rack of 4 bands",
        ),
        (
            [1.0, 2.0, 300.0, 0.0, 0.0],
            2,
            "a Multiband Rack of 2 bands",
        ),
        ([2.0, 0.0, 0.0, 0.0, 0.0], 2, "a Mid-Side Rack"),
    ] {
        println!("tracks each with {what} (an EQ in each chain):");
        for &block in &[32, 128] {
            print(bench::run_split_rack(64, block, 1000, chains, split));
        }
    }
    // Linear-phase crossovers (FIR, partitioned convolution; M22).
    println!("tracks each with a Multiband Rack of 4 bands, linear phase (an EQ in each chain):");
    for &block in &[32, 128] {
        print(bench::run_split_rack_with(
            64,
            block,
            1000,
            4,
            [1.0, 4.0, 120.0, 1000.0, 6000.0],
            true,
        ));
    }
}

/// Effects round three, 64 tracks.
/// The registry's bench rows (each device's KindInfo::bench: Auto Pan, and every device in a
/// file of its own that has one; then each registered instrument whose parameters' holder has
/// one).
fn devices() {
    for (what, code, effect) in bench::device_rows() {
        println!("tracks each with a {what}:");
        print(bench::run_device(64, 128, 1000, code, &effect));
    }
    for (what, code, floats) in bench::instrument_rows() {
        println!("instrument tracks, {what}:");
        print(bench::run_instrument(64, 128, 1000, code, &floats));
    }
}

fn round3() {
    for (which, (what, _, _)) in bench::fx3_rows().iter().enumerate() {
        println!("tracks each with a {what}:");
        print(bench::run_fx3(64, 128, 1000, which));
    }
    // Moving a setting the spectral effects work out per bin: every block, as automation does.
    let rows = bench::fx3_rows();
    for (which, index, from, to, what) in [
        (5, 1, 40.0, 60.0, "Spectral Resonator, its pitch automated"),
        (6, 11, 0.0, 1.0, "Spectral Time, its spray automated"),
    ] {
        println!("tracks each with a {what}:");
        let (_, code, effect) = &rows[which];
        for block in [32, 128] {
            let auto = Some((index, from, to));
            print(bench::run_device_auto(64, block, 1000, *code, effect, auto));
        }
    }
}

/// The warped rows as the main run has them, then Complex, Complex Pro and Beats.
fn warp() {
    println!("warped tracks (a recording at 100 bpm in a song near 120, the tempo moving every 50 blocks): a render played plainly, then warped in the engine as it plays, Tones, then Re-Pitch:");
    for &block in &[64, 128] {
        print(bench::run_warped(64, block, 2000, None));
        print(bench::run_warped(
            64,
            block,
            2000,
            Some(ripple_engine::stretch::Mode::Tones),
        ));
        print(bench::run_warped(
            64,
            block,
            2000,
            Some(ripple_engine::stretch::Mode::Repitch),
        ));
    }
    warp_spectral();
}

/// 64 tracks warped in the engine as they play (M19): Complex, Complex Pro and Beats; and
/// Texture (M21).
fn warp_spectral() {
    use ripple_engine::stretch::Mode;
    println!("the same warped tracks, warped in the engine as they play: Complex, Complex Pro, Beats, then Texture:");
    for &block in &[64, 128] {
        for mode in [Mode::Complex, Mode::ComplexPro, Mode::Beats, Mode::Texture] {
            print(bench::run_warped(64, block, 2000, Some(mode)));
        }
    }
}

/// What the browser's room for delay compensation costs (M19: `ripple-wasm` keeps 4096
/// frames): 64 tracks of clips with EQ and a send, no track late, with no room and then with
/// 4096 frames of it (each track's delay lines copy every block into their history).
fn browser_latency() {
    use ripple_engine::{new, Clip, Command, Config, Sample};
    use std::sync::Arc;
    println!("64 tracks of clips, as the browser makes its engine: no room for delay compensation, then 4096 frames of it:");
    for &block in &[128usize] {
        for room in [0usize, 4096] {
            let (mut engine, mut ctl) = new(Config {
                max_block: block,
                tracks: 64,
                clips_per_track: 1,
                queue: 1024,
                record_buffer: 4096,
                max_latency: room,
                returns: ripple_engine::RETURNS,
                voices: 16,
                workers: 0,
            });
            let frames = 48_000 * 10;
            let mut x = 0x2545_f491u32;
            let mut noise = || {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32) * 0.4 - 0.2
            };
            let sample = Arc::new(Sample::new(
                (0..frames).map(|_| noise()).collect(),
                (0..frames).map(|_| noise()).collect(),
            ));
            for t in 0..64 {
                ctl.send(Command::AddClip {
                    track: t,
                    clip: Clip::whole(1, 0, sample.clone()),
                })
                .unwrap();
            }
            ctl.send(Command::Play).unwrap();
            let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
            for _ in 0..50 {
                engine.process(&mut l, &mut r);
            }
            let (mut total, mut worst) = (0.0f64, 0.0f64);
            let blocks = 2000;
            for _ in 0..blocks {
                let t0 = std::time::Instant::now();
                engine.process(&mut l, &mut r);
                let us = t0.elapsed().as_secs_f64() * 1e6;
                total += us;
                worst = worst.max(us);
            }
            std::hint::black_box(l[0]);
            print(bench::Report {
                tracks: 64,
                block,
                mean_us: total / blocks as f64,
                worst_us: worst,
                budget_us: block as f64 / 48_000.0 * 1e6,
            });
        }
    }
}

/// 64 synth tracks holding 8-note chords: all playing, half switched off, all switched off
/// (deactivated tracks cost nothing once their voices have rung out).
fn deactivated() {
    println!("64 synth tracks (8 voices each): all on, 32 switched off, all 64 switched off:");
    for &block in &[64, 128] {
        for off in [0, 32, 64] {
            print(bench::run_synth_off(64, 8, block, 1000, off));
        }
    }
}
