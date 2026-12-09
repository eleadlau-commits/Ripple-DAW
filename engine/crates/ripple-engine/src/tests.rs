use super::*;

fn small_config() -> Config {
    Config {
        max_block: 64,
        tracks: 4,
        clips_per_track: 4,
        queue: 64,
        record_buffer: 4096,
    }
}

fn small() -> (Engine, Controller) {
    new(small_config())
}

fn constant(frames: usize, value: f32) -> Arc<Sample> {
    Arc::new(Sample::new(vec![value; frames], vec![value; frames]))
}

fn run(engine: &mut Engine, frames: usize) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; frames];
    let mut r = vec![0.0; frames];
    engine.process(&mut l, &mut r);
    (l, r)
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn silent_when_stopped() {
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(256, 0.5)),
    })
    .unwrap();
    let (l, r) = run(&mut e, 128);
    assert!(l.iter().chain(&r).all(|&s| s == 0.0));
    assert_eq!(c.status().position(), 0);
}

#[test]
fn clip_lands_on_its_frame_inside_a_block() {
    let (mut e, mut c) = small();
    // Centre pan at unity gain: -3 dB each side.
    let g = pan_gains(1.0, 0.0)[0];
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 64 + 10, constant(20, 1.0)),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 64); // gains ramp up from silence over the first block
    let (l, _) = run(&mut e, 64);
    assert_eq!(l[9], 0.0);
    assert!(approx(l[10], g), "{}", l[10]);
    assert!(approx(l[29], g));
    assert_eq!(l[30], 0.0);
    assert_eq!(c.status().position(), 128);
}

#[test]
fn trim_reads_from_offset() {
    let (mut e, mut c) = small();
    let s = Arc::new(Sample::new(
        (0..100).map(|i| i as f32).collect(),
        vec![0.0; 100],
    ));
    let mut clip = Clip::whole(1, 0, s);
    clip.offset = 50;
    clip.len = 10;
    c.send(Command::AddClip { track: 0, clip }).unwrap();
    c.send(Command::SetTrackPan {
        track: 0,
        pan: -1.0,
    })
    .unwrap(); // all left, gain 1
    c.send(Command::Play).unwrap();
    run(&mut e, 64); // ramps settle
    c.send(Command::Seek(0)).unwrap();
    let (l, _) = run(&mut e, 64);
    assert!(approx(l[0], 50.0));
    assert!(approx(l[9], 59.0));
    assert_eq!(l[10], 0.0);
}

#[test]
fn clip_length_is_clamped_to_its_sample() {
    let (mut e, mut c) = small();
    let mut clip = Clip::whole(1, 0, constant(10, 1.0));
    clip.offset = 8;
    clip.len = 1000;
    c.send(Command::AddClip { track: 0, clip }).unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 64); // would panic reading past the sample if not clamped
    assert!(l[1] > 0.0);
    assert_eq!(l[2], 0.0);
}

#[test]
fn fades_shape_the_clip() {
    let (mut e, mut c) = small();
    let mut clip = Clip::whole(1, 0, constant(40, 1.0));
    clip.fade_in = 10;
    clip.fade_out = 10;
    c.send(Command::AddClip { track: 0, clip }).unwrap();
    c.send(Command::SetTrackPan {
        track: 0,
        pan: -1.0,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 64);
    c.send(Command::Seek(0)).unwrap();
    let (l, _) = run(&mut e, 64);
    assert_eq!(l[0], 0.0);
    assert!(approx(l[5], 0.5));
    assert!(approx(l[20], 1.0));
    assert!(approx(l[35], 0.5));
}

#[test]
fn mute_and_solo() {
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(1000, 1.0)),
    })
    .unwrap();
    c.send(Command::AddClip {
        track: 1,
        clip: Clip::whole(1, 0, constant(1000, 1.0)),
    })
    .unwrap();
    c.send(Command::SetTrackPan {
        track: 0,
        pan: -1.0,
    })
    .unwrap();
    c.send(Command::SetTrackPan { track: 1, pan: 1.0 }).unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 64);
    c.send(Command::SetTrackSolo {
        track: 1,
        solo: true,
    })
    .unwrap();
    run(&mut e, 64); // ramp
    let (l, r) = run(&mut e, 64);
    assert!(
        l.iter().all(|&s| s == 0.0),
        "soloing track 1 silences track 0"
    );
    assert!(r.iter().all(|&s| approx(s, 1.0)), "{:?}", &r[..4]);
    c.send(Command::SetTrackMute {
        track: 1,
        mute: true,
    })
    .unwrap();
    run(&mut e, 64);
    let (_, r) = run(&mut e, 64);
    assert!(r.iter().all(|&s| s == 0.0));
}

#[test]
fn gain_changes_ramp_without_a_jump() {
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(1000, 1.0)),
    })
    .unwrap();
    c.send(Command::SetTrackPan {
        track: 0,
        pan: -1.0,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 64);
    c.send(Command::SetTrackGain {
        track: 0,
        gain: 0.0,
    })
    .unwrap();
    let (l, _) = run(&mut e, 64);
    let biggest_step = l
        .windows(2)
        .map(|w| (w[0] - w[1]).abs())
        .fold(0.0, f32::max);
    assert!(biggest_step < 0.02, "a step of {biggest_step} would click");
    assert!(approx(l[63], 0.0));
}

#[test]
fn removed_audio_is_freed_on_the_control_side() {
    let (mut e, mut c) = small();
    let s = constant(100, 1.0);
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(7, 0, s.clone()),
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(Arc::strong_count(&s), 2);
    c.send(Command::RemoveClip { track: 0, id: 7 }).unwrap();
    run(&mut e, 64);
    assert_eq!(
        Arc::strong_count(&s),
        2,
        "the engine hands it back instead of dropping it"
    );
    assert_eq!(c.collect(), 1);
    assert_eq!(Arc::strong_count(&s), 1);
}

#[test]
fn a_full_track_refuses_and_hands_the_clip_back() {
    let (mut e, mut c) = small();
    let s = constant(10, 1.0);
    for id in 0..5 {
        c.send(Command::AddClip {
            track: 0,
            clip: Clip::whole(id, 0, s.clone()),
        })
        .unwrap();
    }
    c.send(Command::AddClip {
        track: 99,
        clip: Clip::whole(9, 0, s.clone()),
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 2);
    assert_eq!(c.collect(), 2);
    assert_eq!(Arc::strong_count(&s), 5);
}

#[test]
fn meters_report_and_reset() {
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 2,
        clip: Clip::whole(1, 0, constant(1000, 0.5)),
    })
    .unwrap();
    c.send(Command::SetTrackPan {
        track: 2,
        pan: -1.0,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 64);
    run(&mut e, 64);
    assert!(approx(c.status().take_track_peak(2), 0.5));
    assert_eq!(c.status().take_track_peak(2), 0.0, "reading resets it");
    assert_eq!(c.status().take_track_peak(0), 0.0);
    let [ml, mr] = c.status().take_master_peak();
    assert!(approx(ml, 0.5) && mr == 0.0);
}

#[test]
fn large_requests_are_split_into_blocks() {
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(1000, 1.0)),
    })
    .unwrap();
    c.send(Command::SetTrackPan {
        track: 0,
        pan: -1.0,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 300); // max_block is 64
    assert!(approx(l[299], 1.0));
    assert_eq!(c.status().position(), 300);
}

/// Two input channels for `frames` frames: channel 0 counts up from `base`, channel 1 is -1.
fn input_block(frames: usize, base: f32) -> Vec<f32> {
    let mut v: Vec<f32> = (0..frames).map(|i| base + i as f32 * 1e-4).collect();
    v.extend(std::iter::repeat_n(-1.0, frames));
    v
}

fn run_in(engine: &mut Engine, input: &[f32], frames: usize) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; frames];
    let mut r = vec![0.0; frames];
    let inp = Input {
        data: input,
        channels: 2,
        frames,
    };
    engine.process_with_input(inp, &mut l, &mut r);
    (l, r)
}

fn arm(c: &mut Controller, track: usize, stereo: bool) {
    c.send(Command::SetTrackInput {
        track,
        input: Some(TrackInput { channel: 0, stereo }),
    })
    .unwrap();
    c.send(Command::SetTrackArm { track, arm: true }).unwrap();
}

#[test]
fn compensation_moves_earlier_and_trims_before_zero() {
    assert_eq!(dsp::compensate(1000, 256), (744, 0));
    assert_eq!(dsp::compensate(100, 256), (0, 156));
    assert_eq!(dsp::compensate(5, 0), (5, 0));
}

#[test]
fn armed_tracks_record_only_while_playing_with_record_on() {
    let (mut e, mut c) = small();
    arm(&mut c, 1, false);
    c.send(Command::SetTrackMonitor {
        track: 1,
        monitor: Monitor::Off,
    })
    .unwrap();
    let inp = input_block(32, 0.1);
    run_in(&mut e, &inp, 32); // stopped: nothing
    c.send(Command::Play).unwrap();
    run_in(&mut e, &inp, 32); // playing, record off: nothing
    c.collect();
    assert!(!c.has_recordings());
    c.send(Command::SetRecording(true)).unwrap();
    run_in(&mut e, &inp, 32);
    run_in(&mut e, &inp, 32);
    c.collect();
    assert!(c.has_recordings());
    assert!(c.status().recording());
    let recs = c.take_recordings();
    assert_eq!(recs.len(), 1);
    let r = &recs[0];
    assert_eq!(r.track, 1);
    assert_eq!(r.start, 32, "recording began after one played block");
    assert_eq!(r.sample.frames(), 64);
    // Mono input: channel 0 on both sides.
    assert!(approx(r.sample.left[3], 0.1 + 3e-4));
    assert_eq!(r.sample.left, r.sample.right);
    assert_eq!(c.status().record_dropped(), 0);
}

#[test]
fn stereo_input_and_latency_compensation() {
    let (mut e, mut c) = small();
    arm(&mut c, 0, true);
    c.set_record_offset(40);
    c.send(Command::Seek(100)).unwrap();
    c.send(Command::SetRecording(true)).unwrap();
    c.send(Command::Play).unwrap();
    run_in(&mut e, &input_block(64, 0.0), 64);
    let recs = c.take_recordings();
    assert_eq!(recs[0].start, 60);
    assert_eq!(recs[0].sample.right[0], -1.0, "channel 1 on the right");
}

#[test]
fn a_seek_while_recording_starts_a_new_take() {
    let (mut e, mut c) = small();
    arm(&mut c, 2, false);
    c.send(Command::SetRecording(true)).unwrap();
    c.send(Command::Play).unwrap();
    let inp = input_block(64, 0.0);
    run_in(&mut e, &inp, 64);
    c.collect();
    c.send(Command::Seek(1000)).unwrap();
    run_in(&mut e, &inp, 64);
    let mut recs = c.take_recordings();
    recs.sort_by_key(|r| r.start);
    assert_eq!(recs.iter().map(|r| r.start).collect::<Vec<_>>(), [0, 1000]);
}

#[test]
fn a_full_record_ring_drops_and_says_so() {
    let (mut e, mut c) = new(Config {
        record_buffer: 64,
        ..small_config()
    });
    arm(&mut c, 0, false);
    c.send(Command::SetRecording(true)).unwrap();
    c.send(Command::Play).unwrap();
    let inp = input_block(64, 0.0);
    run_in(&mut e, &inp, 64);
    run_in(&mut e, &inp, 64); // no collect in between: no room
    assert_eq!(c.status().record_dropped(), 1);
    assert_eq!(c.take_recordings()[0].sample.frames(), 64);
}

#[test]
fn armed_tracks_monitor_their_input_even_when_stopped() {
    let (mut e, mut c) = small();
    arm(&mut c, 0, false);
    c.send(Command::SetTrackPan {
        track: 0,
        pan: -1.0,
    })
    .unwrap();
    let inp = vec![0.5; 128];
    run_in(&mut e, &inp, 64); // ramps in
    let (l, r) = run_in(&mut e, &inp, 64);
    assert!(approx(l[10], 0.5), "monitored while stopped: {}", l[10]);
    assert_eq!(r[10], 0.0);
    // Disarmed, Auto stops monitoring.
    c.send(Command::SetTrackArm {
        track: 0,
        arm: false,
    })
    .unwrap();
    run_in(&mut e, &inp, 64);
    let (l, _) = run_in(&mut e, &inp, 64);
    assert_eq!(l[10], 0.0);
    // Monitor In plays the input through without arming.
    c.send(Command::SetTrackMonitor {
        track: 0,
        monitor: Monitor::In,
    })
    .unwrap();
    run_in(&mut e, &inp, 64);
    let (l, _) = run_in(&mut e, &inp, 64);
    assert!(approx(l[10], 0.5));
}

#[test]
fn an_input_channel_the_interface_lacks_is_silent() {
    let (mut e, mut c) = small();
    c.send(Command::SetTrackInput {
        track: 0,
        input: Some(TrackInput {
            channel: 1,
            stereo: true,
        }),
    })
    .unwrap();
    c.send(Command::SetTrackMonitor {
        track: 0,
        monitor: Monitor::In,
    })
    .unwrap();
    for _ in 0..3 {
        let (l, r) = run_in(&mut e, &[0.5; 128], 64);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }
}
