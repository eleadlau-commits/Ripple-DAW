//! Track routing: Audio From at every tap, resampling, MIDI From and To, several sidechain
//! sources, the crossfader, the punch locators and the cue bus.

use super::*;

fn audio_from(c: &mut Controller, track: usize, from: Option<(usize, Tap)>) {
    c.send(Command::SetAudioFrom { track, from }).unwrap();
}

fn arm_and_record(c: &mut Controller, track: usize) {
    c.send(Command::SetTrackArm { track, arm: true }).unwrap();
    c.send(Command::SetRecording(true)).unwrap();
}

/// What track 1 records from track 0 (a constant 0.5, its fader at half) at `tap`, with track
/// 0 muted or not.
fn recorded_from(tap: Tap, mute: bool) -> Recording {
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.5);
    c.send(Command::SetTrackGain {
        track: 0,
        gain: 0.5,
    })
    .unwrap();
    c.send(Command::SetTrackMute { track: 0, mute }).unwrap();
    audio_from(&mut c, 1, Some((0, tap)));
    arm_and_record(&mut c, 1);
    // The interface's latency is not taken off what is recorded inside the engine.
    c.set_record_offset(100);
    c.send(Command::Play).unwrap();
    run(&mut e, 1024);
    c.send(Command::SetRecording(false)).unwrap();
    run(&mut e, 64);
    let mut recs = c.take_recordings();
    assert_eq!(recs.len(), 1);
    assert_eq!(c.status().refused(), 0);
    recs.remove(0)
}

#[test]
fn a_track_records_another_tracks_sound_at_each_tap() {
    let pre = recorded_from(Tap::PreFx, false);
    assert_eq!(
        (pre.track, pre.start),
        (1, 0),
        "in place, from the first frame"
    );
    assert_eq!(pre.sample.frames(), 1024);
    assert!(approx(pre.sample.left[500], 0.5));
    let post = recorded_from(Tap::PostFx, true);
    assert!(
        approx(post.sample.left[500], 0.5),
        "before the fader and mute"
    );
    let mixer = recorded_from(Tap::PostMixer, false);
    let g = pan_gains(0.5, 0.0)[0];
    assert!(
        approx(mixer.sample.left[500], 0.5 * g),
        "after the fader and pan"
    );
    let muted = recorded_from(Tap::PostMixer, true);
    assert!(
        muted.sample.left[64..].iter().all(|&x| x == 0.0),
        "after the mute"
    );
}

#[test]
fn a_track_listening_to_another_plays_it_through_while_armed() {
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.5);
    c.send(Command::SetTrackMute {
        track: 0,
        mute: true,
    })
    .unwrap();
    audio_from(&mut c, 1, Some((0, Tap::PostFx)));
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 256);
    assert!(l.iter().all(|&x| x == 0.0), "not armed: not monitored");
    c.send(Command::SetTrackArm {
        track: 1,
        arm: true,
    })
    .unwrap();
    run(&mut e, 64);
    let (l, _) = run(&mut e, 64);
    assert!(approx(l[10], 0.5 * pan_gains(1.0, 0.0)[0]), "{}", l[10]);
}

#[test]
fn resampling_records_the_master_in_place_without_feeding_back() {
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.25);
    audio_from(&mut c, 1, Some((MASTER_TRACK, Tap::PostMixer)));
    c.send(Command::SetTrackMonitor {
        track: 1,
        monitor: Monitor::In,
    })
    .unwrap();
    arm_and_record(&mut c, 1);
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 2048);
    let g = pan_gains(1.0, 0.0)[0];
    assert!(
        approx(l[1000], 0.25 * g),
        "the resampling track adds nothing"
    );
    c.send(Command::SetRecording(false)).unwrap();
    run(&mut e, 64);
    let rec = c.take_recordings().remove(0);
    // The master is heard a block late, and put back where it was played.
    assert_eq!(rec.start, 0);
    // The first block is heard in the second; the last one heard while recording is the
    // one before recording stopped.
    assert_eq!(rec.sample.frames(), 2048 - 64);
    assert_eq!(&rec.sample.left[..1984], &l[..1984]);
}

#[test]
fn a_track_can_record_a_return_a_block_late_and_in_place() {
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.5);
    c.send(Command::SetTrackSend {
        track: 0,
        send: 0,
        amount: 1.0,
    })
    .unwrap();
    // Return A without its reverb: just the send.
    c.send(Command::SetTrackChain {
        track: RETURN_LANE,
        chain: devices::Chain::new(&[]).unwrap(),
    })
    .unwrap();
    audio_from(&mut c, 2, Some((RETURN_LANE, Tap::PostFx)));
    // Its own send to that return stays off, so nothing feeds back.
    c.send(Command::SetTrackSend {
        track: 2,
        send: 0,
        amount: 1.0,
    })
    .unwrap();
    arm_and_record(&mut c, 2);
    c.send(Command::Play).unwrap();
    run(&mut e, 1024);
    c.send(Command::SetRecording(false)).unwrap();
    run(&mut e, 64);
    let rec = c.take_recordings().remove(0);
    assert_eq!(rec.start, 0);
    let g = pan_gains(1.0, 0.0)[0];
    assert!(
        approx(rec.sample.left[600], 0.5 * g),
        "{}",
        rec.sample.left[600]
    );
}

#[test]
fn a_track_heard_only_through_its_sends_feeds_its_return_and_nothing_else() {
    // Track 0 sends fully to return A (no devices on it): with its output, the master hears
    // it twice; sends only (a frozen group's track, M21 referee bug 1), once, through the
    // return; with no send, not at all.
    let master = |sends_only: bool, amount: f32| {
        let (mut e, mut c) = small();
        clip_on(&mut c, 0, 0.5);
        c.send(Command::SetTrackSend {
            track: 0,
            send: 0,
            amount,
        })
        .unwrap();
        c.send(Command::SetTrackChain {
            track: RETURN_LANE,
            chain: devices::Chain::new(&[]).unwrap(),
        })
        .unwrap();
        c.send(Command::SetTrackSendsOnly {
            track: 0,
            on: sends_only,
        })
        .unwrap();
        c.send(Command::Play).unwrap();
        let (l, _) = run(&mut e, 1024);
        assert_eq!(c.status().refused(), 0);
        l[600]
    };
    let g = pan_gains(1.0, 0.0)[0];
    let both = master(false, 1.0);
    let only = master(true, 1.0);
    assert!(approx(only, 0.5 * g * g), "through the return only: {only}");
    assert!(
        approx(both, only + 0.5 * g),
        "its output and the return: {both}"
    );
    assert_eq!(master(true, 0.0), 0.0, "no send: silent");
}

#[test]
fn audio_and_midi_routes_that_loop_are_refused() {
    let (mut e, mut c) = small();
    audio_from(&mut c, 1, Some((0, Tap::PostMixer)));
    audio_from(&mut c, 0, Some((1, Tap::PreFx))); // a loop
    audio_from(&mut c, 2, Some((2, Tap::PreFx))); // itself
    c.send(Command::SetTrackOutput {
        track: 1,
        output: Some(0),
    })
    .unwrap(); // 0 feeds 1 already, so 1 can't feed 0
    c.send(Command::SetMidiFrom {
        track: 3,
        from: Some(2),
    })
    .unwrap();
    c.send(Command::SetMidiTo {
        track: 3,
        to: Some(2),
    })
    .unwrap(); // a loop
    c.send(Command::SetSidechainSource {
        track: 2,
        key: 1,
        index: 2,
        source: Some(3),
        tap: Tap::PreFx,
    })
    .unwrap(); // 2 feeds 3 its MIDI, so it can't hear 3
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 5);
    // A return heard a block late makes no loop with its senders.
    audio_from(&mut c, 0, Some((RETURN_LANE + 1, Tap::PostMixer)));
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 5);
}

/// Whether a block of `l` from `from` on sounds.
fn sounds(l: &[f32], from: usize) -> bool {
    l[from..].iter().any(|x| x.abs() > 0.05)
}

#[test]
fn one_keyboard_track_drives_other_instruments() {
    let (mut e, mut c) = small();
    for t in 0..3 {
        c.send(Command::SetInstrument {
            track: t,
            synth: Some(sine_synth()),
        })
        .unwrap();
    }
    let note = Note {
        start: 0,
        len: 1_000_000,
        pitch: 69,
        velocity: 1.0,
    };
    c.send(Command::AddMidiClip {
        track: 0,
        clip: midi_clip(1, 0, 1_000_000, vec![note]),
    })
    .unwrap();
    c.send(Command::SetTrackMute {
        track: 0,
        mute: true,
    })
    .unwrap();
    c.send(Command::SetMidiFrom {
        track: 1,
        from: Some(0),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 2048);
    assert!(!sounds(&l, 0), "track 1 isn't listening yet");
    c.send(Command::SetTrackArm {
        track: 1,
        arm: true,
    })
    .unwrap();
    // Track 1 joins on the next note: play from the start again.
    c.send(Command::Seek(0)).unwrap();
    let (l, _) = run(&mut e, 2048);
    assert!(sounds(&l, 512), "track 1 plays track 0's notes");
    // MIDI To: track 0's notes go to track 2 in place of its own synth.
    c.send(Command::SetTrackArm {
        track: 1,
        arm: false,
    })
    .unwrap();
    c.send(Command::SetTrackMute {
        track: 0,
        mute: false,
    })
    .unwrap();
    c.send(Command::SetMidiTo {
        track: 0,
        to: Some(2),
    })
    .unwrap();
    c.send(Command::SetTrackMonitor {
        track: 2,
        monitor: Monitor::In,
    })
    .unwrap();
    c.send(Command::Seek(0)).unwrap();
    c.send(Command::SetTrackMute {
        track: 2,
        mute: true,
    })
    .unwrap();
    let (l, _) = run(&mut e, 4096);
    assert!(
        !sounds(&l, 2048),
        "track 0's own synth is silent, track 2 muted"
    );
    c.send(Command::SetTrackMute {
        track: 2,
        mute: false,
    })
    .unwrap();
    let (l, _) = run(&mut e, 2048);
    assert!(sounds(&l, 512), "track 2 plays them");
    assert_eq!(c.status().refused(), 0);
}

#[test]
fn the_crossfader_fades_each_side_out_over_the_far_half() {
    assert_eq!(crate::routing::crossfade_gain(None, 1.0), 1.0);
    assert_eq!(crate::routing::crossfade_gain(Some(Side::A), 0.0), 1.0);
    assert_eq!(crate::routing::crossfade_gain(Some(Side::A), -1.0), 1.0);
    assert!(crate::routing::crossfade_gain(Some(Side::A), 1.0) < 1e-6);
    assert!((crate::routing::crossfade_gain(Some(Side::B), -0.5) - 0.5f32.sqrt()).abs() < 1e-6);
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.5);
    clip_on(&mut c, 1, 0.25);
    c.send(Command::SetCrossfade {
        track: 0,
        side: Some(Side::A),
    })
    .unwrap();
    c.send(Command::SetCrossfade {
        track: 1,
        side: Some(Side::B),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let g = pan_gains(1.0, 0.0)[0];
    let (l, _) = run(&mut e, 128);
    assert!(approx(l[127], 0.75 * g), "both full in the middle");
    c.send(Command::SetCrossfader(1.0)).unwrap();
    run(&mut e, 64);
    let (l, _) = run(&mut e, 64);
    assert!(approx(l[10], 0.25 * g), "all B");
    c.send(Command::SetCrossfader(-1.0)).unwrap();
    run(&mut e, 64);
    let (l, _) = run(&mut e, 64);
    assert!(approx(l[10], 0.5 * g), "all A");
}

#[test]
fn a_sidechain_hears_several_sources_summed() {
    let comp = fx::CompSettings {
        on: true,
        threshold_db: -20.0,
        ratio: 100.0,
        knee_db: 0.0,
        attack_ms: 0.1,
        release_ms: 50.0,
        makeup_db: 0.0,
    };
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.05); // a quiet pad
    clip_on(&mut c, 1, 0.06); // two quiet keys, each under the threshold alone...
    clip_on(&mut c, 2, 0.06);
    for t in [1, 2] {
        c.send(Command::SetTrackMute {
            track: t,
            mute: true,
        })
        .unwrap();
    }
    c.send(Command::SetTrackComp { track: 0, comp }).unwrap();
    c.send(Command::SetSidechainSource {
        track: 0,
        key: 0,
        index: 0,
        source: Some(1),
        tap: Tap::PreFx,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 4096);
    let centre = pan_gains(1.0, 0.0)[0];
    assert!(
        approx(l[4095], 0.05 * centre),
        "one key under the threshold"
    );
    // ...but over it together (0.12 is -18.4 dB).
    c.send(Command::SetSidechainSource {
        track: 0,
        key: 0,
        index: 2,
        source: Some(2),
        tap: Tap::PreFx,
    })
    .unwrap();
    let (l, _) = run(&mut e, 4096);
    assert!(l[4095] < 0.05 * centre * 0.9, "{}", l[4095]);
    assert_eq!(c.status().refused(), 0);
}

#[test]
fn each_free_chain_compressor_and_gate_hears_its_own_sidechain() {
    // Compressor numbers: on, threshold, ratio, attack, release, knee, makeup, sidechain.
    let comp = |key: f32| [1.0, -20.0, 100.0, 0.1, 50.0, 0.0, 0.0, key];
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.05); // a quiet pad
    clip_on(&mut c, 1, 0.5); // a loud key
    clip_on(&mut c, 2, 0.5); // another
    for t in [1, 2] {
        c.send(Command::SetTrackMute {
            track: t,
            mute: true,
        })
        .unwrap();
    }
    // Two compressors on the pad, the first keyed by sidechain 0 (track 1), the second by
    // sidechain 2 (track 2); with no sources yet each hears the pad, under its threshold.
    for (slot, key) in [(0, 1.0), (1, 3.0)] {
        let device = c.device(2, true, &comp(key));
        c.send(Command::SetDevice {
            track: 0,
            slot,
            device,
        })
        .unwrap();
    }
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: crate::chain::Order::new(&[0, 1]),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let centre = pan_gains(1.0, 0.0)[0];
    let (l, _) = run(&mut e, 4096);
    assert!(approx(l[4095], 0.05 * centre), "untouched: {}", l[4095]);
    let key = |c: &mut Controller, key: usize, source: Option<usize>| {
        c.send(Command::SetSidechainSource {
            track: 0,
            key,
            index: 0,
            source,
            tap: Tap::PreFx,
        })
        .unwrap();
    };
    // Sidechain 2 alone ducks the pad: only the second compressor hears it.
    key(&mut c, 2, Some(2));
    let (l, _) = run(&mut e, 4096);
    let one = l[4095];
    assert!(one < 0.05 * centre * 0.5, "the second ducks: {one}");
    // Sidechain 0 too: the first compressor ducks it again.
    key(&mut c, 0, Some(1));
    let (l, _) = run(&mut e, 4096);
    assert!(l[4095] < one * 0.5, "both duck: {} vs {one}", l[4095]);
    // A compressor that names no sidechain hears the pad, whatever the track's keys are.
    let device = c.device(2, true, &comp(0.0));
    c.send(Command::SetDevice {
        track: 0,
        slot: 1,
        device,
    })
    .unwrap();
    key(&mut c, 0, None);
    run(&mut e, 12_000); // the first lets go
    let (l, _) = run(&mut e, 4096);
    assert!(
        l[4095] > 0.05 * centre * 0.99,
        "back to its own: {}",
        l[4095]
    );
    // A sidechain past the last is refused.
    key(&mut c, crate::routing::SIDECHAINS, Some(1));
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 1);
}

#[test]
fn punch_locators_limit_the_recording() {
    assert_eq!(crate::routing::punch_span(0, 64, None, None), Some((0, 64)));
    assert_eq!(
        crate::routing::punch_span(0, 64, Some(10), Some(20)),
        Some((10, 10))
    );
    assert_eq!(
        crate::routing::punch_span(100, 64, Some(10), None),
        Some((0, 64))
    );
    assert_eq!(crate::routing::punch_span(100, 64, None, Some(100)), None);
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.5);
    audio_from(&mut c, 1, Some((0, Tap::PreFx)));
    c.send(Command::SetPunch {
        start: Some(300),
        end: Some(700),
    })
    .unwrap();
    arm_and_record(&mut c, 1);
    c.send(Command::Play).unwrap();
    run(&mut e, 1024);
    let rec = c.take_recordings().remove(0);
    assert_eq!((rec.start, rec.sample.frames()), (300, 400));
}

#[test]
fn the_cue_bus_plays_a_preview_after_the_master_then_lets_it_go() {
    let (mut e, mut c) = small();
    c.send(Command::SetMasterGain(0.0)).unwrap();
    let s = constant(2000, 0.5);
    let weak = Arc::downgrade(&s);
    c.send(Command::SetCue {
        sample: Some(s),
        gain: 0.5,
    })
    .unwrap();
    let (l, _) = run(&mut e, 64);
    assert!(
        approx(l[0], 0.25),
        "after the master's fader, stopped or not"
    );
    assert!(c.status().cue_playing());
    run(&mut e, 2048);
    assert!(!c.status().cue_playing());
    c.collect();
    assert!(weak.upgrade().is_none(), "freed on the control side");
}
