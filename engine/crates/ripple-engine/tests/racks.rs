//! Instrument Racks, Drum Racks and MIDI Effect Racks through the engine's commands: key zones
//! route notes, velocity zones cross over, pads send to the rack's returns and choke each other,
//! a MIDI Effect Rack's chains are merged, and a rack holding one instrument sounds as the
//! track's own instrument does. Round three: Round Robin plays the chains in turn, the chains'
//! delays follow a device switched off, and 32 macros, with curves, move parameters and each
//! other.

use ripple_engine::chain::{self, Order, RackLayout, DRUM_RACK, INSTRUMENT_RACK, MIDI_RACK};
use ripple_engine::racks::{chain_lane, ChainLayout, Zone, PLAY_AS_IS};
use ripple_engine::sampler::{Kind, PadSettings};
use ripple_engine::synth::{Adsr, SynthSettings, Wave};
use ripple_engine::{new, Command, Config, Controller, Engine, Sample};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 4,
        clips_per_track: 4,
        max_block: 256,
        ..Config::default()
    })
}

fn sine() -> SynthSettings {
    SynthSettings {
        osc1: Wave::Sine,
        osc2_mix: 0.0,
        cutoff: 18_000.0,
        filter_env: 0.0,
        gain_db: 0.0,
        amp: Adsr {
            attack_ms: 0.1,
            decay_ms: 10.0,
            sustain: 1.0,
            release_ms: 5.0,
        },
        ..SynthSettings::default()
    }
}

fn play(e: &mut Engine, frames: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut ol, mut or) = (Vec::new(), Vec::new());
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    while ol.len() < frames {
        e.process(&mut l, &mut r);
        ol.extend_from_slice(&l);
        or.extend_from_slice(&r);
    }
    (ol, or)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// An armed instrument track 0 whose free chain holds a rack of `code` in slot 0.
fn rack_track(c: &mut Controller, code: u16, floats: &[f32]) {
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine()),
    })
    .unwrap();
    c.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    let device = c.device(code, true, floats);
    assert!(device.is_some());
    c.send(Command::SetDevice {
        track: 0,
        slot: 0,
        device,
    })
    .unwrap();
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0]),
    })
    .unwrap();
}

/// Chain `chain`'s instrument: the sine synth, or a pad of `sample`.
fn chain_synth(c: &mut Controller, chain: usize) {
    c.send(Command::SetInstrument {
        track: chain_lane(0, chain),
        synth: Some(sine()),
    })
    .unwrap();
}

fn chain_pad(c: &mut Controller, chain: usize, sample: Arc<Sample>, pad: PadSettings) {
    let track = chain_lane(0, chain);
    chain_synth(c, chain);
    c.send(Command::SetInstrumentKind {
        track,
        kind: Kind::Drums,
    })
    .unwrap();
    c.send(Command::SetDrumPad {
        track,
        pad: 0,
        settings: pad,
    })
    .unwrap();
    c.send(Command::SetDrumPadSample {
        track,
        pad: 0,
        sample: Some(sample),
    })
    .unwrap();
}

fn layout(c: &mut Controller, l: ChainLayout) {
    c.send(Command::SetChainLayout {
        track: 0,
        slot: 0,
        layout: Box::new(l),
    })
    .unwrap();
}

fn note(c: &mut Controller, pitch: u8, velocity: f32) {
    c.send(Command::NoteOn {
        track: 0,
        pitch,
        velocity,
    })
    .unwrap();
}

fn off(c: &mut Controller, pitch: u8) {
    c.send(Command::NoteOff { track: 0, pitch }).unwrap();
}

/// Two chains, the first hard left, the second hard right.
fn split(key: [Zone; 2], vel: [Zone; 2]) -> ChainLayout {
    let mut l = ChainLayout {
        count: 2,
        ..Default::default()
    };
    for (i, c) in l.chains.iter_mut().take(2).enumerate() {
        c.key = key[i];
        c.vel = vel[i];
        c.pan = if i == 0 { -1.0 } else { 1.0 };
    }
    l
}

#[test]
fn key_zones_route_notes_to_their_chains() {
    let (mut e, mut c) = engine();
    rack_track(&mut c, INSTRUMENT_RACK, &[]);
    chain_synth(&mut c, 0);
    chain_synth(&mut c, 1);
    let all = Zone::default();
    layout(
        &mut c,
        split(
            [
                Zone::new(0.0, 59.0, 0.0, 0.0),
                Zone::new(60.0, 127.0, 0.0, 0.0),
            ],
            [all, all],
        ),
    );
    note(&mut c, 48, 1.0);
    let (l, r) = play(&mut e, 4096);
    assert!(
        rms(&l[1024..]) > 0.05,
        "the low chain plays C2: {}",
        rms(&l[1024..])
    );
    assert!(rms(&r[1024..]) < 1e-6, "the high chain doesn't");
    off(&mut c, 48);
    play(&mut e, 4096);
    note(&mut c, 72, 1.0);
    let (l, r) = play(&mut e, 4096);
    assert!(rms(&r[1024..]) > 0.05, "the high chain plays C4");
    assert!(rms(&l[1024..]) < 1e-6, "the low chain doesn't");
    // The note-off follows the note to its chain even after the zones move.
    layout(
        &mut c,
        split(
            [
                Zone::new(0.0, 127.0, 0.0, 0.0),
                Zone::new(0.0, 0.0, 0.0, 0.0),
            ],
            [all, all],
        ),
    );
    off(&mut c, 72);
    let (_, r) = play(&mut e, 4096);
    assert!(rms(&r[2048..]) < 1e-4, "let go: {}", rms(&r[2048..]));
}

#[test]
fn velocity_zones_crossfade() {
    let (mut e, mut c) = engine();
    rack_track(&mut c, INSTRUMENT_RACK, &[]);
    chain_synth(&mut c, 0);
    chain_synth(&mut c, 1);
    let all = Zone::default();
    layout(
        &mut c,
        split(
            [all, all],
            [
                Zone::new(0.0, 100.0, 0.0, 40.0),
                Zone::new(60.0, 127.0, 40.0, 0.0),
            ],
        ),
    );
    let mut level = |v: f32| {
        note(&mut c, 60, v);
        let (l, r) = play(&mut e, 4096);
        off(&mut c, 60);
        play(&mut e, 4096);
        (rms(&l[1024..]), rms(&r[1024..]))
    };
    let soft = level(40.0 / 127.0);
    let mid = level(80.0 / 127.0);
    let hard = level(1.0);
    assert!(
        soft.0 > 0.01 && soft.1 < 1e-6,
        "soft: the soft chain only {soft:?}"
    );
    assert!(
        hard.1 > 0.01 && hard.0 < 1e-6,
        "hard: the hard chain only {hard:?}"
    );
    assert!(mid.0 > 0.0 && mid.1 > 0.0, "between: both {mid:?}");
    assert!(mid.1 < hard.1, "the hard chain fades in {mid:?} {hard:?}");
}

#[test]
fn the_chain_selector_crossfades_chains() {
    let (mut e, mut c) = engine();
    let mut floats = [0.0; chain::CHAIN_RACK_FLOATS];
    floats[chain::SELECTOR] = 10.0;
    rack_track(&mut c, INSTRUMENT_RACK, &floats);
    chain_synth(&mut c, 0);
    chain_synth(&mut c, 1);
    let mut l = split([Zone::default(); 2], [Zone::default(); 2]);
    l.chains[0].sel = Zone::new(0.0, 63.0, 0.0, 0.0);
    l.chains[1].sel = Zone::new(64.0, 127.0, 0.0, 0.0);
    layout(&mut c, l);
    note(&mut c, 60, 1.0);
    let (left, right) = play(&mut e, 4096);
    assert!(rms(&left[1024..]) > 0.05 && rms(&right[1024..]) < 1e-6);
}

#[test]
fn a_pad_chain_sends_to_its_return_and_chokes_its_group() {
    let (mut e, mut c) = engine();
    rack_track(&mut c, DRUM_RACK, &[]);
    let hit = Arc::new(Sample::new(vec![0.5; 48_000], vec![0.5; 48_000]));
    chain_pad(&mut c, 0, hit.clone(), PadSettings::default());
    chain_pad(&mut c, 1, hit, PadSettings::default());
    let mut l = ChainLayout {
        count: 2,
        return_count: 1,
        ..Default::default()
    };
    for (i, n) in [36u8, 38].into_iter().enumerate() {
        l.chains[i].key = Zone::new(n as f32, n as f32, 0.0, 0.0);
        l.chains[i].play = 36;
        l.chains[i].pan = -1.0;
        l.chains[i].choke = 1;
    }
    l.chains[0].sends[0] = 1.0;
    l.returns[0].pan = 1.0;
    layout(&mut c, l);
    note(&mut c, 36, 1.0);
    let (left, right) = play(&mut e, 4096);
    assert!(rms(&left[1024..]) > 0.05, "the pad plays");
    assert!(rms(&right[1024..]) > 0.05, "its send reaches the return");
    // The second pad (same choke group, no send) cuts the first off.
    note(&mut c, 38, 1.0);
    let (left, right) = play(&mut e, 8192);
    assert!(rms(&left[4096..]) > 0.05, "the second pad plays");
    assert!(
        rms(&right[4096..]) < 1e-4,
        "the first was choked: {}",
        rms(&right[4096..])
    );
    assert_eq!(e_hits(&c) & 0b11, 0b11, "both pads lit");
}

fn e_hits(c: &Controller) -> u32 {
    c.status().take_track_pads(0)
}

#[test]
fn a_rack_of_one_chain_sounds_as_the_track_instrument() {
    // The track's own synth.
    let (mut e1, mut c1) = engine();
    c1.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine()),
    })
    .unwrap();
    c1.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    // The same synth in an Instrument Rack's only chain.
    let (mut e2, mut c2) = engine();
    rack_track(&mut c2, INSTRUMENT_RACK, &[]);
    chain_synth(&mut c2, 0);
    layout(
        &mut c2,
        ChainLayout {
            count: 1,
            ..Default::default()
        },
    );
    for c in [&mut c1, &mut c2] {
        note(c, 60, 0.8);
        note(c, 67, 0.5);
    }
    let (a, _) = play(&mut e1, 8192);
    let (b, _) = play(&mut e2, 8192);
    let diff = a
        .iter()
        .zip(&b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max);
    assert!(rms(&a) > 0.05);
    assert!(diff < 1e-5, "the same sound: {diff}");
}

#[test]
fn old_drum_pads_and_pad_chains_sound_the_same() {
    let hit = |f: f32| {
        let v: Vec<f32> = (0..24_000).map(|i| (i as f32 * f).sin() * 0.5).collect();
        Arc::new(Sample::new(v.clone(), v))
    };
    let (kick, snare) = (hit(0.01), hit(0.07));
    let pad = |choke| PadSettings {
        choke,
        tune: 0.0,
        ..PadSettings::default()
    };
    // The track's 16-pad Drum Rack.
    let (mut e1, mut c1) = engine();
    c1.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine()),
    })
    .unwrap();
    c1.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    c1.send(Command::SetInstrumentKind {
        track: 0,
        kind: Kind::Drums,
    })
    .unwrap();
    for (i, s) in [kick.clone(), snare.clone()].into_iter().enumerate() {
        c1.send(Command::SetDrumPad {
            track: 0,
            pad: i,
            settings: pad(1),
        })
        .unwrap();
        c1.send(Command::SetDrumPadSample {
            track: 0,
            pad: i,
            sample: Some(s),
        })
        .unwrap();
    }
    // The same pads as a Drum Rack's chains.
    let (mut e2, mut c2) = engine();
    rack_track(&mut c2, DRUM_RACK, &[]);
    chain_pad(&mut c2, 0, kick, pad(0));
    chain_pad(&mut c2, 1, snare, pad(0));
    let mut l = ChainLayout {
        count: 2,
        ..Default::default()
    };
    for (i, c) in l.chains.iter_mut().take(2).enumerate() {
        let n = 36.0 + i as f32;
        c.key = Zone::new(n, n, 0.0, 0.0);
        c.play = 36;
        c.choke = 1;
    }
    layout(&mut c2, l);
    let mut outs = Vec::new();
    for (e, c) in [(&mut e1, &mut c1), (&mut e2, &mut c2)] {
        note(c, 36, 0.9);
        let (mut a, _) = play(e, 2048);
        note(c, 37, 0.6);
        a.extend(play(e, 8192).0);
        outs.push(a);
    }
    let diff = outs[0]
        .iter()
        .zip(&outs[1])
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max);
    assert!(rms(&outs[0]) > 0.05);
    assert!(diff < 1e-5, "the same sound: {diff}");
}

#[test]
fn a_midi_effect_rack_merges_its_chains() {
    let (mut e, mut c) = engine();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine()),
    })
    .unwrap();
    c.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    // Slot 0 the rack; slot 1 a Chord in its second chain adding a fifth.
    let rack = c.device(MIDI_RACK, true, &[]);
    c.send(Command::SetDevice {
        track: 0,
        slot: 0,
        device: rack,
    })
    .unwrap();
    let chord = c.device(33, true, &[1.0, 7.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    c.send(Command::SetDevice {
        track: 0,
        slot: 1,
        device: chord,
    })
    .unwrap();
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0]),
    })
    .unwrap();
    let mut l = ChainLayout {
        count: 2,
        ..Default::default()
    };
    l.chains[1].order = Order::new(&[1]);
    // The second chain only hears notes from C4 up.
    l.chains[1].key = Zone::new(72.0, 127.0, 0.0, 0.0);
    l.chains[1].play = PLAY_AS_IS;
    c.send(Command::SetChainLayout {
        track: 0,
        slot: 0,
        layout: Box::new(l),
    })
    .unwrap();
    let _ = RackLayout::default();
    let level = |e: &mut Engine, c: &mut Controller, p: u8| {
        note(c, p, 1.0);
        let (l, _) = play(e, 8192);
        off(c, p);
        play(e, 8192);
        rms(&l[2048..])
    };
    let low = level(&mut e, &mut c, 60);
    let high = level(&mut e, &mut c, 84);
    // Below the zone: one note; above it: the note, and the note again plus its fifth.
    assert!(high > low * 1.3, "{low} {high}");
}

#[test]
fn a_rack_plays_an_auditioned_note_on_a_stopped_unarmed_track() {
    let (mut e, mut c) = engine();
    rack_track(&mut c, INSTRUMENT_RACK, &[]);
    c.send(Command::SetTrackArm {
        track: 0,
        arm: false,
    })
    .unwrap();
    chain_synth(&mut c, 0);
    let all = Zone::default();
    layout(
        &mut c,
        split([all, Zone::new(0.0, 0.0, 0.0, 0.0)], [all, all]),
    );
    play(&mut e, 1024);
    c.send(Command::Audition {
        track: 0,
        pitch: 60,
        velocity: 1.0,
    })
    .unwrap();
    let (l, _) = play(&mut e, 4096);
    assert!(
        rms(&l[1024..]) > 0.05,
        "a click on a key sounds: {}",
        rms(&l[1024..])
    );
}

/// Which of three chains (left, right, centred) a block of sound came from.
fn which(l: &[f32], r: &[f32]) -> usize {
    match (rms(l) > 0.01, rms(r) > 0.01) {
        (true, false) => 0,
        (false, true) => 1,
        (true, true) => 2,
        _ => 9,
    }
}

#[test]
fn round_robin_plays_the_chains_in_turn() {
    let (mut e, mut c) = engine();
    // A selector of 100, which would pick no chain by their chain-select zones.
    let mut floats = [0.0; chain::CHAIN_RACK_FLOATS];
    floats[chain::SELECTOR] = 100.0;
    rack_track(&mut c, INSTRUMENT_RACK, &floats);
    for k in 0..3 {
        chain_synth(&mut c, k);
    }
    let mut l = ChainLayout {
        count: 3,
        round_robin: true,
        ..Default::default()
    };
    for (k, pan) in [-1.0, 1.0, 0.0].into_iter().enumerate() {
        l.chains[k].pan = pan;
        l.chains[k].sel = Zone::new(0.0, 10.0, 0.0, 0.0);
    }
    layout(&mut c, l);
    let mut got = vec![];
    for _ in 0..5 {
        note(&mut c, 60, 1.0);
        let (a, b) = play(&mut e, 4096);
        got.push(which(&a[1024..], &b[1024..]));
        off(&mut c, 60);
        play(&mut e, 8192);
    }
    assert_eq!(got, [0, 1, 2, 0, 1], "chains 1, 2, 3, 1, 2");
    // Two notes at once go to two chains; a chain outside the note's key zone is passed over.
    let mut l = ChainLayout {
        count: 3,
        round_robin: true,
        ..Default::default()
    };
    for (k, pan) in [-1.0, 1.0, 0.0].into_iter().enumerate() {
        l.chains[k].pan = pan;
    }
    l.chains[2].key = Zone::new(0.0, 40.0, 0.0, 0.0);
    layout(&mut c, l);
    note(&mut c, 60, 1.0);
    note(&mut c, 64, 1.0);
    let (a, b) = play(&mut e, 4096);
    assert_eq!(which(&a[1024..], &b[1024..]), 2, "one note each side");
    off(&mut c, 60);
    off(&mut c, 64);
    let (a, b) = play(&mut e, 8192);
    assert!(
        rms(&a[4096..]) < 1e-4 && rms(&b[4096..]) < 1e-4,
        "both let go"
    );
}

#[test]
fn a_midi_effect_rack_plays_round_robin() {
    let (mut e, mut c) = engine();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine()),
    })
    .unwrap();
    c.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    // Chain 1 passes the note; chain 2 has a Chord adding a fifth.
    let rack = c.device(MIDI_RACK, true, &[]);
    c.send(Command::SetDevice {
        track: 0,
        slot: 0,
        device: rack,
    })
    .unwrap();
    let chord = c.device(33, true, &[1.0, 7.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    c.send(Command::SetDevice {
        track: 0,
        slot: 1,
        device: chord,
    })
    .unwrap();
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0]),
    })
    .unwrap();
    let mut l = ChainLayout {
        count: 2,
        round_robin: true,
        ..Default::default()
    };
    l.chains[1].order = Order::new(&[1]);
    c.send(Command::SetChainLayout {
        track: 0,
        slot: 0,
        layout: Box::new(l),
    })
    .unwrap();
    let mut levels = vec![];
    for _ in 0..4 {
        note(&mut c, 60, 1.0);
        let (l, _) = play(&mut e, 8192);
        off(&mut c, 60);
        play(&mut e, 8192);
        levels.push(rms(&l[2048..]));
    }
    // One note, then the note and its fifth, then one again: never both chains at once.
    assert!(
        levels[1] > levels[0] * 1.3 && levels[3] > levels[2] * 1.3,
        "{levels:?}"
    );
    assert!(
        (levels[0] - levels[2]).abs() < levels[0] * 0.05,
        "{levels:?}"
    );
}

/// The first frame from `from` on that sounds.
fn onset(x: &[f32]) -> usize {
    x.iter().position(|v| v.abs() > 1e-4).unwrap_or(x.len())
}

#[test]
fn chain_delays_follow_a_device_switched_off() {
    // Room for delay compensation, so a Limiter looks ahead (64 frames).
    let (mut e, mut c) = new(Config {
        tracks: 4,
        clips_per_track: 4,
        max_block: 256,
        max_latency: 4096,
        ..Config::default()
    });
    rack_track(&mut c, INSTRUMENT_RACK, &[]);
    chain_synth(&mut c, 0);
    chain_synth(&mut c, 1);
    let limiter = [1.0, 0.0, 0.0, 50.0];
    let device = c.device(chain::LIMITER, true, &limiter);
    c.send(Command::SetDevice {
        track: 0,
        slot: 1,
        device,
    })
    .unwrap();
    let mut l = split([Zone::default(); 2], [Zone::default(); 2]);
    l.chains[0].order = Order::new(&[1]);
    layout(&mut c, l);
    let at = |e: &mut Engine, c: &mut Controller| {
        play(e, 1024);
        note(c, 60, 1.0);
        let (a, b) = play(e, 1024);
        off(c, 60);
        play(e, 16384);
        (onset(&a), onset(&b))
    };
    let (left, right) = at(&mut e, &mut c);
    assert!(
        right >= 60,
        "the dry chain waits for the limiter's: {right}"
    );
    assert!(
        (left as i64 - right as i64).abs() <= 2,
        "aligned: {left} {right}"
    );
    // The limiter switched off: nothing waits any more.
    c.send(Command::SetDeviceParams {
        track: 0,
        slot: 1,
        params: Box::new(chain::DeviceParams::new(false, &limiter)),
    })
    .unwrap();
    let (left, right) = at(&mut e, &mut c);
    assert!(right < 8 && left < 8, "no delay now: {left} {right}");
}

#[test]
fn thirty_two_macros_with_curves_move_parameters_and_each_other() {
    use chain::{make, DeviceParams, FreeChain, MacroMap, MakeCtx, RACK, RACK_FLOATS};
    use ripple_engine::Plugin;
    let m = MakeCtx {
        max_block: 64,
        lookahead: false,
        sample_rate: ripple_engine::SAMPLE_RATE as f32,
    };
    let utility = [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let mut ch = FreeChain::new(8);
    let mut rv = [0.0; RACK_FLOATS];
    chain::rack_defaults(&mut rv);
    assert!(ch.set(0, make(RACK, true, &rv, &m), drop));
    assert!(ch.set(1, make(5, true, &utility, &m), drop));
    assert!(ch.set(2, make(5, true, &utility, &m), drop));
    let mut layout = RackLayout {
        count: 1,
        map_count: 3,
        ..Default::default()
    };
    layout.chains[0] = Order::new(&[1, 2]);
    // Macro 32 moves the first utility's gain from 0 to -12 dB on a power curve.
    layout.maps[0] = MacroMap {
        macro_index: 31,
        target: 1,
        param: 1,
        min: 0.0,
        max: -12.0,
        curve: 1.0 / 3.0, // an exponent of 2
        ..Default::default()
    };
    // Macro 1 modulates macro 32, adding up to a half to it.
    layout.maps[1] = MacroMap {
        macro_index: 0,
        target: 0,
        param: 31,
        min: 0.0,
        max: 0.5,
        ..Default::default()
    };
    // Macro 2 moves the second utility's gain on an S-curve.
    layout.maps[2] = MacroMap {
        macro_index: 1,
        target: 2,
        param: 1,
        min: 0.0,
        max: -12.0,
        curve: 0.5,
        s_curve: true,
        ..Default::default()
    };
    ch.set_layout(0, Box::new(layout)).unwrap();
    ch.set_order(Order::new(&[0]));
    let mut inserts: [Option<Box<dyn Plugin>>; 0] = [];
    let gain = |ch: &FreeChain, s: usize| ch.get(s).unwrap().values()[1];
    rv[31] = 0.5;
    rv[1] = 0.5;
    ch.set_params(0, &DeviceParams::new(true, &rv));
    ch.drive(0, &mut inserts);
    assert!(
        (gain(&ch, 1) + 3.0).abs() < 1e-4,
        "0.5 squared: {}",
        gain(&ch, 1)
    );
    assert!(
        (gain(&ch, 2) + 6.0).abs() < 1e-4,
        "an S-curve's middle stays"
    );
    // Macro 1 at full adds a half to macro 32: 1.0, all the way.
    rv[0] = 1.0;
    ch.set_params(0, &DeviceParams::new(true, &rv));
    ch.drive(0, &mut inserts);
    assert!((gain(&ch, 1) + 12.0).abs() < 1e-4, "{}", gain(&ch, 1));
    // The rack's own macro keeps its set value (a modulation moves only what it reaches).
    assert_eq!(ch.get(0).unwrap().values()[31], 0.5);
    rv[0] = 0.0;
    rv[31] = 0.0;
    rv[1] = 0.25;
    ch.set_params(0, &DeviceParams::new(true, &rv));
    ch.drive(0, &mut inserts);
    assert_eq!(gain(&ch, 1), 0.0);
    assert!(gain(&ch, 2) > -3.0, "slow near the start: {}", gain(&ch, 2));
}
