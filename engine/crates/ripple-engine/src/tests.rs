use super::*;

fn small_config() -> Config {
    Config {
        max_block: 64,
        tracks: 4,
        clips_per_track: 4,
        queue: 64,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: 0,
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
fn power_sums_every_sample_for_a_true_rms() {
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
    let _ = (
        c.status().take_power_frames(),
        c.status().take_track_power(2),
    );
    let _ = c.status().take_master_power();
    run(&mut e, 64);
    run(&mut e, 64);
    let frames = c.status().take_power_frames();
    assert_eq!(frames, 128);
    // 0.5 on the left only: the two channels' mean square is 0.125 a frame.
    let t = c.status().take_track_power(2) / frames as f64;
    assert!((t - 0.125).abs() < 1e-4, "{t}");
    assert_eq!(c.status().take_track_power(2), 0.0, "reading resets it");
    assert_eq!(c.status().take_track_power(0), 0.0);
    let [ml, mr] = c.status().take_master_power();
    assert!((ml / frames as f64 - 0.25).abs() < 1e-4, "{ml}");
    assert_eq!(mr, 0.0);
    assert_eq!(c.status().take_power_frames(), 0);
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
fn an_ack_is_shown_once_the_commands_before_it_are_in_effect() {
    let (mut e, mut c) = small();
    let inp = input_block(32, 0.0);
    assert_eq!(c.status().ack(), 0);
    c.send(Command::Seek(9600)).unwrap();
    c.send(Command::Ack(7)).unwrap();
    // Sent, not yet applied: the status still shows the old position, and says so.
    assert_eq!(c.status().ack(), 0);
    assert_eq!(c.status().position(), 0);
    run_in(&mut e, &inp, 32);
    assert_eq!(c.status().ack(), 7);
    assert_eq!(
        c.status().position(),
        9600,
        "the seek it marks is in the status"
    );
}

#[test]
fn an_armed_track_whose_input_channel_is_missing_counts_its_blocks() {
    let (mut e, mut c) = small();
    // Input 5 on a two-channel interface (or one opened without inputs).
    c.send(Command::SetTrackInput {
        track: 1,
        input: Some(TrackInput {
            channel: 4,
            stereo: false,
        }),
    })
    .unwrap();
    c.send(Command::SetTrackArm {
        track: 1,
        arm: true,
    })
    .unwrap();
    c.send(Command::SetRecording(true)).unwrap();
    c.send(Command::Play).unwrap();
    let inp = input_block(32, 0.1);
    run_in(&mut e, &inp, 32);
    run_in(&mut e, &inp, 32);
    assert!(c.take_recordings().is_empty());
    assert_eq!(c.status().record_missed(), 2);
    // An instrument track armed (no audio input) misses nothing.
    let (mut e, mut c) = small();
    c.send(Command::SetTrackArm {
        track: 2,
        arm: true,
    })
    .unwrap();
    c.send(Command::SetRecording(true)).unwrap();
    c.send(Command::Play).unwrap();
    run_in(&mut e, &inp, 32);
    assert_eq!(c.status().record_missed(), 0);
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
        max_latency: 0,
        voices: 16,
        returns: crate::RETURNS,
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

#[test]
fn grid_finds_beats_and_downbeats() {
    use dsp::Beats;
    let g = dsp::Grid::new(120.0, 4, 0); // 24000 frames a beat
    assert_eq!(g.next_tick(0), (0, 0));
    assert_eq!(g.next_tick(1), (24_000, 1));
    assert_eq!(g.next_tick(24_000), (24_000, 1));
    assert_eq!(g.next_click(0), (0, true));
    assert_eq!(g.next_click(1), (24_000, false));
    assert_eq!(g.next_click(72_001), (96_000, true));
    // An offset puts beat one later; beats before it count back from -1.
    let g = dsp::Grid::new(120.0, 4, 1000);
    assert_eq!(g.next_tick(0), (1000, 0));
    assert_eq!(g.next_tick(1001), (25_000, 1));
    // 6/8: a click each eighth, accented every six.
    let g = dsp::Grid::meter(120.0, 6, 8, 0);
    assert_eq!(g.next_click(1), (12_000, false));
    assert_eq!(g.next_click(60_001), (72_000, true));
}

#[test]
fn playback_wraps_at_the_loop_end_on_the_frame() {
    let (mut e, mut c) = small();
    // A clip whose value is its frame index, so the output shows where the playhead read.
    let ramp: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, Arc::new(Sample::new(ramp.clone(), ramp))),
    })
    .unwrap();
    c.send(Command::SetTrackPan {
        track: 0,
        pan: -1.0,
    })
    .unwrap();
    c.send(Command::SetLoop(Some((100, 150)))).unwrap();
    c.send(Command::Seek(100)).unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 64); // ramps in
    let (l, _) = run(&mut e, 64);
    // 64 frames played: 100..150 then 100..114; the next block starts at 114.
    assert!(approx(l[0], 0.114), "{}", l[0]);
    assert!(approx(l[35], 0.149));
    assert!(approx(l[36], 0.100), "wrapped: {}", l[36]);
    assert_eq!(c.status().position(), 128 % 50 + 100);
    c.send(Command::SetLoop(None)).unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().position(), 192);
}

#[test]
fn loop_recording_makes_a_take_per_pass() {
    let (mut e, mut c) = small();
    arm(&mut c, 0, false);
    c.send(Command::SetLoop(Some((0, 96)))).unwrap();
    c.send(Command::SetRecording(true)).unwrap();
    c.send(Command::Play).unwrap();
    let inp = input_block(64, 0.0);
    for _ in 0..3 {
        run_in(&mut e, &inp, 64);
        c.collect();
    }
    let recs = c.take_recordings();
    // 192 frames over a 96-frame loop: two passes.
    assert_eq!(recs.len(), 2);
    assert!(recs.iter().all(|r| r.start == 0 && r.sample.frames() == 96));
}

#[test]
fn metronome_clicks_on_beats_louder_on_the_bar() {
    let (mut e, mut c) = new(Config {
        max_block: 4096,
        ..small_config()
    });
    // 960 bpm: a beat every 3000 frames, 4 to a bar.
    c.send(Command::SetTempo {
        bpm: 960.0,
        beats: 4,
        unit: 4,
        offset: 0,
    })
    .unwrap();
    c.send(Command::SetMetronome(true)).unwrap();
    c.send(Command::Play).unwrap();
    let (l, r) = run(&mut e, 12_000);
    assert_eq!(l, r);
    let peak = |a: usize| l[a..a + 200].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak(0) > 0.1 && peak(3000) > 0.1 && peak(9000) > 0.1);
    assert!(
        l[2000..2999].iter().all(|x| x.abs() < 1e-3),
        "quiet between beats"
    );
    // The bar's first click is pitched higher: more zero crossings in its first 200 frames.
    let crossings = |a: usize| {
        l[a..a + 200]
            .windows(2)
            .filter(|w| w[0].signum() != w[1].signum())
            .count()
    };
    assert!(crossings(0) > crossings(3000));
    c.send(Command::SetMetronome(false)).unwrap();
    let (l, _) = run(&mut e, 4000);
    assert!(l.iter().all(|x| *x == 0.0));
}

#[test]
fn a_tempo_map_moves_the_metronome_and_what_plug_ins_are_told() {
    let (mut e, mut c) = new(Config {
        max_block: 4096,
        ..small_config()
    });
    // 960 bpm for a bar (3000 frames a beat), then 480 (6000 a beat), 3 beats a bar from bar two.
    let map = crate::TempoMap::new(0, &[(0.0, 960.0, false), (4.0, 480.0, false)], &[(1, 3)]);
    c.send(Command::SetTempoMap(Some(Arc::new(map)))).unwrap();
    c.send(Command::SetMetronome(true)).unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 40_000);
    let loud = |a: usize| l[a..a + 200].iter().fold(0.0f32, |m, x| m.max(x.abs())) > 0.1;
    for at in [0, 3000, 6000, 9000, 12_000, 18_000, 24_000, 30_000, 36_000] {
        assert!(loud(at), "a click at {at}");
    }
    assert!(!loud(15_000), "no click where 960 bpm would have put one");
    let crossings = |a: usize| {
        l[a..a + 200]
            .windows(2)
            .filter(|w| w[0].signum() != w[1].signum())
            .count()
    };
    // Bar two starts at 12000 and bar three (three beats later) at 30000.
    assert!(crossings(30_000) > crossings(24_000));
    assert!(crossings(12_000) > crossings(18_000));
    // Taking the map off goes back to the grid.
    c.send(Command::SetTempoMap(None)).unwrap();
    run(&mut e, 64);
    assert!(c.collect() >= 1, "the map went back to be freed");
}

#[test]
fn transport_under_a_tempo_map() {
    let map = crate::TempoMap::new(1000, &[(0.0, 120.0, false), (8.0, 60.0, false)], &[(2, 3)]);
    let at = 1000 + 8 * 24_000 + 48_000 + 12_000; // a beat and a quarter past beat 8
    let beat = map.beat_at(at as f64);
    assert!((beat - 9.25).abs() < 1e-9);
    let (_, bar_from, _) = map.bar_at(beat);
    let t = Transport {
        playing: true,
        position: at,
        bpm: map.bpm_at(at as f64),
        beats: map.meter_of(beat).beats,
        unit: 4,
        offset: 1000,
        anchor: (at, beat),
        bar_from,
    };
    assert_eq!(t.bpm, 60.0);
    assert!((t.quarters() - 9.25).abs() < 1e-9);
    assert_eq!(t.bar_start(), 8.0);
    let later = Transport {
        position: at + 2 * 48_000,
        ..t
    };
    assert!((later.quarters() - 11.25).abs() < 1e-9);
    assert_eq!(later.bar_start(), 11.0);
}

#[test]
fn count_in_clicks_first_then_rolls() {
    let (mut e, mut c) = new(Config {
        max_block: 4096,
        record_buffer: 20_000,
        max_latency: 0,
        voices: 16,
        returns: crate::RETURNS,
        ..small_config()
    });
    arm(&mut c, 0, false);
    c.send(Command::SetTrackMonitor {
        track: 0,
        monitor: Monitor::Off,
    })
    .unwrap();
    c.send(Command::SetRecording(true)).unwrap();
    c.send(Command::SetTempo {
        bpm: 960.0,
        beats: 4,
        unit: 4,
        offset: 0,
    })
    .unwrap();
    c.send(Command::SetMetronome(true)).unwrap();
    c.send(Command::SetCountIn(12_000)).unwrap(); // one bar
    c.send(Command::Seek(500)).unwrap();
    c.send(Command::Play).unwrap();
    let inp = vec![0.2; 2 * 10_000];
    run_in(&mut e, &inp, 10_000);
    assert_eq!(c.status().position(), 500, "still counting in");
    c.collect();
    assert!(!c.has_recordings(), "nothing recorded during the count-in");
    let (l, _) = run_in(&mut e, &inp, 10_000);
    // The count-in ends 2000 frames into this block; then the transport rolls and records.
    assert_eq!(c.status().position(), 500 + 8000);
    // Rolling from frame 500, the next beat (3000) lands 2000 + 2500 frames into the block.
    assert!(l[4500..4700].iter().any(|x| x.abs() > 0.1));
    assert!(l[2100..4400].iter().all(|x| x.abs() < 1e-3));
    let recs = c.take_recordings();
    assert_eq!(recs[0].start, 500);
    assert_eq!(recs[0].sample.frames(), 8000);
}

// ---- Sends, returns and effects ----

/// An impulse on track 0 at frame 128 (after the gains have ramped in).
fn impulse_on_track_0(c: &mut Controller) {
    let mut l = vec![0.0; 64];
    l[0] = 1.0;
    let s = Arc::new(Sample::new(l.clone(), l));
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 128, s),
    })
    .unwrap();
}

fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}

#[test]
fn a_send_feeds_the_reverb_and_its_tail_rings_on_after_stop() {
    let (mut e, mut c) = small();
    impulse_on_track_0(&mut c);
    c.send(Command::SetTrackSend {
        track: 0,
        send: 0,
        amount: 1.0,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (dry, _) = run(&mut e, 192);
    assert!(dry[128] > 0.5, "the dry hit");
    c.send(Command::Stop).unwrap();
    let (l, _) = run(&mut e, 48_000);
    assert!(
        energy(&l) > 1e-4,
        "the reverb's tail after stop: {}",
        energy(&l)
    );
    assert!(c.status().take_return_peak(0) > 0.0);
    assert_eq!(
        c.status().take_return_peak(1),
        0.0,
        "nothing sent to the delay"
    );
}

#[test]
fn a_muted_track_sends_nothing_and_a_muted_return_is_silent() {
    for case in 0..2 {
        let (mut e, mut c) = small();
        impulse_on_track_0(&mut c);
        c.send(Command::SetTrackSend {
            track: 0,
            send: 0,
            amount: 1.0,
        })
        .unwrap();
        c.send(Command::SetTrackGain {
            track: 0,
            gain: 0.0,
        })
        .unwrap();
        if case == 0 {
            c.send(Command::SetTrackMute {
                track: 0,
                mute: true,
            })
            .unwrap();
        } else {
            c.send(Command::SetReturnMute { ret: 0, mute: true })
                .unwrap();
        }
        c.send(Command::Play).unwrap();
        let (l, r) = run(&mut e, 24_000);
        assert_eq!(energy(&l) + energy(&r), 0.0, "case {case}");
    }
}

#[test]
fn the_delay_echoes_on_the_tempo() {
    let (mut e, mut c) = small();
    impulse_on_track_0(&mut c);
    c.send(Command::SetTrackSend {
        track: 0,
        send: 1,
        amount: 1.0,
    })
    .unwrap();
    c.send(Command::SetTrackGain {
        track: 0,
        gain: 0.0,
    })
    .unwrap();
    c.send(Command::SetTrackEffect {
        track: RETURN_LANE + 1,
        effect: effects::Effect::Delay(effects::DelayFxSettings {
            beats: 0.5,
            feedback: 0.0,
            ping_pong: false,
            tone: 20_000.0,
            ..effects::DelayFxSettings::send()
        }),
    })
    .unwrap();
    c.send(Command::SetTempo {
        bpm: 120.0,
        beats: 4,
        unit: 4,
        offset: 0,
    })
    .unwrap();
    // Gain 0 means post-fader sends hear nothing: Ableton's sends are post-fader too.
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 24_000);
    assert_eq!(energy(&l), 0.0);
    // Fader up: half a beat at 120 bpm is 12 000 frames after the hit.
    c.send(Command::SetTrackGain {
        track: 0,
        gain: 1.0,
    })
    .unwrap();
    c.send(Command::Seek(0)).unwrap();
    let (l, _) = run(&mut e, 13_000);
    let g = pan_gains(1.0, 0.0)[0];
    assert!(approx(l[128], g), "dry {}", l[128]);
    // Through the track's centre pan and then the return's: -3 dB twice.
    assert!(approx(l[12_128], g * g), "{} vs {}", l[12_128], g * g);
}

#[test]
fn eq_and_compressor_shape_the_track() {
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(48_000, 1.0)),
    })
    .unwrap();
    c.send(Command::SetTrackComp {
        track: 0,
        comp: fx::CompSettings {
            on: true,
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 0.0,
            attack_ms: 1.0,
            release_ms: 50.0,
            makeup_db: 0.0,
        },
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 24_000);
    let want = fx::db_to_gain(-15.0) * pan_gains(1.0, 0.0)[0];
    assert!((l[23_999] - want).abs() < 1e-3, "{} vs {want}", l[23_999]);
    assert!((c.status().take_track_reduction(0) - 15.0).abs() < 0.1);
    // A low cut removes DC entirely.
    c.send(Command::SetTrackComp {
        track: 0,
        comp: fx::CompSettings::default(),
    })
    .unwrap();
    c.send(Command::SetTrackEq {
        track: 0,
        eq: fx::EqSettings {
            on: true,
            cut: 80.0,
            ..Default::default()
        },
    })
    .unwrap();
    let (l, _) = run(&mut e, 20_000);
    assert!(l[19_999].abs() < 1e-3, "{}", l[19_999]);
}

#[test]
fn the_chain_runs_devices_in_its_order_and_skips_what_it_leaves_out() {
    use devices::{Chain, Curve, Device, SaturatorSettings, UtilitySettings};
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(48_000, 0.5)),
    })
    .unwrap();
    // Utility: +12 dB. Saturator: hard clip at full level, no drive.
    c.send(Command::SetTrackUtility {
        track: 0,
        utility: UtilitySettings {
            on: true,
            gain_db: 12.041,
            ..Default::default()
        },
    })
    .unwrap();
    c.send(Command::SetTrackSaturator {
        track: 0,
        saturator: SaturatorSettings {
            on: true,
            curve: Curve::Hard,
            drive_db: 0.0,
            ..Default::default()
        },
    })
    .unwrap();
    let centre = pan_gains(1.0, 0.0)[0];
    let level = |e: &mut Engine, c: &mut Controller, order: &[Device]| {
        c.send(Command::SetTrackChain {
            track: 0,
            chain: Chain::new(order).unwrap(),
        })
        .unwrap();
        let (l, _) = run(e, 4096);
        l[4095] / centre
    };
    c.send(Command::Play).unwrap();
    // Louder first, then clipped: full level.
    let a = level(&mut e, &mut c, &[Device::Utility, Device::Saturator]);
    assert!((a - 1.0).abs() < 1e-3, "{a}");
    // Clipped first (nothing to clip), then louder.
    let b = level(&mut e, &mut c, &[Device::Saturator, Device::Utility]);
    assert!((b - 2.0).abs() < 1e-3, "{b}");
    // Neither: as it is.
    let n = level(&mut e, &mut c, &[Device::Eq]);
    assert!((n - 0.5).abs() < 1e-3, "{n}");
}

#[test]
fn a_reverb_insert_gets_its_buffers_from_the_controller_and_rings_on_after_its_clip() {
    use effects::{Effect, ReverbFxSettings};
    let (mut e, mut c) = small();
    // A short burst at the start, then nothing.
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(256, 0.5)),
    })
    .unwrap();
    let chain = devices::Chain::new(&[devices::Device::Reverb]).unwrap();
    c.send(Command::SetTrackChain { track: 0, chain }).unwrap();
    // Off: no buffers yet.
    let reverb = |on| {
        Effect::Reverb(ReverbFxSettings {
            on,
            mix: 1.0,
            ..Default::default()
        })
    };
    c.send(Command::SetTrackEffect {
        track: 0,
        effect: reverb(false),
    })
    .unwrap();
    run(&mut e, 64);
    assert!(!e.tracks[0].fx.reverb.has_memory());
    // On: the controller sends them first, once.
    for _ in 0..3 {
        c.send(Command::SetTrackEffect {
            track: 0,
            effect: reverb(true),
        })
        .unwrap();
    }
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 24_000);
    assert!(e.tracks[0].fx.reverb.has_memory());
    assert_eq!(c.collect(), 0, "the buffers were sent once and kept");
    // Long after the clip's 256 frames, the tail is still heard.
    let tail = l[12_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(tail > 1e-4, "{tail}");
    assert_eq!(c.status().refused(), 0);
}

#[test]
fn an_auto_filter_in_the_chain_filters_the_track() {
    use effects::{AutoFilterSettings, Effect, FilterKind};
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(48_000, 0.5)),
    })
    .unwrap();
    let chain = devices::Chain::new(&[devices::Device::AutoFilter]).unwrap();
    c.send(Command::SetTrackChain { track: 0, chain }).unwrap();
    // A high pass takes the constant (DC) away.
    c.send(Command::SetTrackEffect {
        track: 0,
        effect: Effect::AutoFilter(AutoFilterSettings {
            on: true,
            kind: FilterKind::HighPass,
            cutoff: 200.0,
            ..Default::default()
        }),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 9600);
    assert!(l[9599].abs() < 1e-3, "{}", l[9599]);
    // Taken out of the chain, it no longer runs.
    c.send(Command::SetTrackChain {
        track: 0,
        chain: devices::Chain::new(&[]).unwrap(),
    })
    .unwrap();
    let (l, _) = run(&mut e, 64);
    assert!(l[63] > 0.3);
}

#[test]
fn a_send_to_a_return_that_does_not_exist_is_refused() {
    let (mut e, mut c) = small();
    c.send(Command::SetTrackSend {
        track: 0,
        send: RETURNS,
        amount: 1.0,
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 1);
}

// ---- MIDI and the synth ----

fn sine_synth() -> synth::SynthSettings {
    synth::SynthSettings {
        osc1: synth::Wave::Sine,
        osc2_mix: 0.0,
        cutoff: 18_000.0,
        filter_env: 0.0,
        gain_db: 0.0,
        amp: synth::Adsr {
            attack_ms: 0.1,
            decay_ms: 10.0,
            sustain: 1.0,
            release_ms: 5.0,
        },
        ..Default::default()
    }
}

fn midi_clip(id: ClipId, start: u64, len: u64, notes: Vec<Note>) -> MidiClip {
    MidiClip {
        id,
        start,
        len,
        notes: Arc::new(Notes::new(notes)),
    }
}

#[test]
fn a_midi_clip_plays_its_notes_on_their_frames() {
    let (mut e, mut c) = small();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine_synth()),
    })
    .unwrap();
    let note = Note {
        start: 100,
        len: 1000,
        pitch: 69,
        velocity: 1.0,
    };
    c.send(Command::AddMidiClip {
        track: 0,
        clip: midi_clip(1, 1000, 4000, vec![note]),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 4000);
    assert!(
        l[..1100].iter().all(|x| *x == 0.0),
        "silent before the note"
    );
    assert!(l[1110..2100].iter().any(|x| x.abs() > 0.2), "the note");
    // Released at 2100 with a 5 ms release: quiet well before 2600.
    assert!(l[2700..].iter().all(|x| x.abs() < 1e-3), "released");
}

#[test]
fn notes_are_cut_at_the_clip_end_and_let_go_on_stop_and_seek() {
    let (mut e, mut c) = small();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine_synth()),
    })
    .unwrap();
    let long = Note {
        start: 0,
        len: 1_000_000,
        pitch: 60,
        velocity: 1.0,
    };
    c.send(Command::AddMidiClip {
        track: 0,
        clip: midi_clip(1, 0, 2000, vec![long]),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 4000);
    assert!(l[500..1900].iter().any(|x| x.abs() > 0.2));
    assert!(
        l[3000..].iter().all(|x| x.abs() < 1e-3),
        "cut at the clip's end"
    );
    // A held live note on a stopped, armed track sounds; stop lets clip notes go.
    c.send(Command::Seek(0)).unwrap();
    run(&mut e, 600);
    c.send(Command::Stop).unwrap();
    let (l, _) = run(&mut e, 2000);
    assert!(l[1500..].iter().all(|x| x.abs() < 1e-3), "stop released it");
}

#[test]
fn live_notes_sound_on_an_armed_instrument_track_while_stopped() {
    let (mut e, mut c) = small();
    c.send(Command::SetInstrument {
        track: 1,
        synth: Some(sine_synth()),
    })
    .unwrap();
    c.send(Command::NoteOn {
        track: 1,
        pitch: 64,
        velocity: 0.9,
    })
    .unwrap();
    let (l, _) = run(&mut e, 1000);
    assert!(l.iter().all(|x| *x == 0.0), "not armed: silent");
    c.send(Command::NoteOff {
        track: 1,
        pitch: 64,
    })
    .unwrap();
    c.send(Command::SetTrackArm {
        track: 1,
        arm: true,
    })
    .unwrap();
    c.send(Command::NoteOn {
        track: 1,
        pitch: 64,
        velocity: 0.9,
    })
    .unwrap();
    let (l, _) = run(&mut e, 2000);
    assert!(l[1000..].iter().any(|x| x.abs() > 0.1));
    // Notes to an audio track are refused.
    c.send(Command::NoteOn {
        track: 2,
        pitch: 64,
        velocity: 0.9,
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 1);
}

#[test]
fn removed_notes_are_freed_on_the_control_side() {
    let (mut e, mut c) = small();
    let notes = Arc::new(Notes::new(vec![Note {
        start: 0,
        len: 10,
        pitch: 60,
        velocity: 1.0,
    }]));
    let weak = Arc::downgrade(&notes);
    c.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 7,
            start: 0,
            len: 100,
            notes,
        },
    })
    .unwrap();
    run(&mut e, 64);
    c.send(Command::RemoveMidiClip { track: 0, id: 7 }).unwrap();
    run(&mut e, 64);
    assert!(weak.upgrade().is_some(), "not freed on the audio thread");
    assert_eq!(c.collect(), 1);
    assert!(weak.upgrade().is_none());
}

#[test]
fn notes_sort_and_drop_empty_ones() {
    let n = |start, len| Note {
        start,
        len,
        pitch: 60,
        velocity: 1.0,
    };
    let notes = Notes::new(vec![n(50, 10), n(10, 0), n(5, 3)]);
    assert_eq!(notes.as_slice(), &[n(5, 3), n(50, 10)]);
}

type Heard = Arc<std::sync::Mutex<Vec<(u64, NoteEvent)>>>;

/// A plug-in for tests: adds `dc` to every frame, and records each note with its block's start.
struct Probe {
    dc: f32,
    frame: u64,
    notes: Heard,
    released: Arc<std::sync::atomic::AtomicU32>,
}

impl Plugin for Probe {
    fn process(
        &mut self,
        _: &Transport,
        events: &[NoteEvent],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        for e in events {
            self.notes
                .lock()
                .unwrap()
                .push((self.frame + e.at as u64, *e));
        }
        for x in left.iter_mut().chain(right.iter_mut()) {
            *x += self.dc;
        }
        self.frame += left.len() as u64;
    }
    fn release_all(&mut self) {
        self.released.fetch_add(1, Ordering::Relaxed);
    }
    // Parameter 7 is the offset.
    fn set_param(&mut self, id: u32, value: f64) {
        if id == 7 {
            self.dc = value as f32;
        }
    }
}

fn probe(dc: f32) -> (Box<dyn Plugin>, Heard, Arc<std::sync::atomic::AtomicU32>) {
    let notes = Arc::new(std::sync::Mutex::new(Vec::new()));
    let released = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let p = Probe {
        dc,
        frame: 0,
        notes: notes.clone(),
        released: released.clone(),
    };
    (Box::new(p), notes, released)
}

#[test]
fn an_insert_changes_the_track_and_goes_back_when_replaced() {
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(48_000, 0.25)),
    })
    .unwrap();
    let (p, _, _) = probe(0.25);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(p),
    })
    .unwrap();
    c.send(Command::SetTrackPan { track: 0, pan: 0.0 }).unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 2048);
    let centre = pan_gains(1.0, 0.0)[0];
    assert!(
        approx(l[2000], 0.5 * centre),
        "0.25 + 0.25 through the centre pan: {}",
        l[2000]
    );
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: None,
    })
    .unwrap();
    let (l, _) = run(&mut e, 512);
    assert!(approx(l[500], 0.25 * centre));
    assert_eq!(c.collect(), 1, "the plug-in came back to be freed");
}

#[test]
fn a_player_gets_timeline_and_live_notes_in_place_of_the_synth() {
    let (mut e, mut c) = small();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine_synth()),
    })
    .unwrap();
    let (p, notes, released) = probe(0.0);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Instrument,
        plugin: Some(p),
    })
    .unwrap();
    let note = Note {
        start: 100,
        len: 1000,
        pitch: 69,
        velocity: 1.0,
    };
    c.send(Command::AddMidiClip {
        track: 0,
        clip: midi_clip(1, 1000, 4000, vec![note]),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 4000);
    assert!(l.iter().all(|x| *x == 0.0), "the synth stays quiet");
    let got: Vec<(u64, bool, u8)> = notes
        .lock()
        .unwrap()
        .iter()
        .map(|(t, n)| (*t, n.on, n.pitch))
        .collect();
    assert_eq!(got, vec![(1100, true, 69), (2100, false, 69)]);
    c.send(Command::Stop).unwrap();
    run(&mut e, 128);
    assert!(released.load(Ordering::Relaxed) >= 1, "stop lets notes go");
    // A live note on the armed track arrives at the start of the next block.
    c.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    c.send(Command::NoteOn {
        track: 0,
        pitch: 60,
        velocity: 0.5,
    })
    .unwrap();
    run(&mut e, 128);
    let last = *notes.lock().unwrap().last().unwrap();
    assert_eq!((last.1.on, last.1.pitch, last.1.at), (true, 60, 0));
}

/// Notes played into a muted (or soloed-away) armed track don't pile up and all start
/// together when it is heard again; their note-offs still arrive.
#[test]
fn live_notes_on_a_muted_track_dont_pile_up() {
    let (mut e, mut c) = small();
    let mut live = c.live_input().unwrap();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine_synth()),
    })
    .unwrap();
    c.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    c.send(Command::SetTrackMute {
        track: 0,
        mute: true,
    })
    .unwrap();
    run(&mut e, 128);
    // More notes than the queue holds: their note-offs must not fill it either.
    for i in 0..300u64 {
        let at = e.clock();
        for (velocity, d) in [(0.8, 0), (0.0, 30)] {
            live.send(LiveNote {
                track: 0,
                pitch: 40 + (i % 40) as u8,
                velocity,
                at: at + d,
                kind: EventKind::Note,
                channel: 0,
            });
        }
        run(&mut e, 64);
    }
    assert_eq!(
        c.status().refused(),
        0,
        "nothing piled up into a full queue"
    );
    c.send(Command::SetTrackMute {
        track: 0,
        mute: false,
    })
    .unwrap();
    let (l, _) = run(&mut e, 256);
    assert!(l.iter().all(|x| *x == 0.0), "no burst of old notes");
}

#[test]
fn timed_live_notes_land_on_their_frames() {
    let (mut e, mut c) = small();
    let mut live = c.live_input().expect("a live input");
    assert!(c.live_input().is_none(), "handed out once");
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine_synth()),
    })
    .unwrap();
    let (p, notes, _) = probe(0.0);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Instrument,
        plugin: Some(p),
    })
    .unwrap();
    c.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(e.clock(), 64);
    let note = |pitch, velocity, at| LiveNote {
        track: 0,
        pitch,
        velocity,
        at,
        kind: EventKind::Note,
        channel: 0,
    };
    // Two blocks ahead, on their frames; one already late lands at the next block's start.
    assert!(live.send(note(60, 0.5, 164)));
    assert!(live.send(note(60, 0.0, 214)));
    assert!(live.send(note(61, 0.7, 10)));
    for _ in 0..4 {
        run(&mut e, 64);
    }
    let got: Vec<(u64, bool, u8)> = notes
        .lock()
        .unwrap()
        .iter()
        .map(|(t, n)| (*t, n.on, n.pitch))
        .collect();
    assert_eq!(got, vec![(64, true, 61), (164, true, 60), (214, false, 60)]);
    // The clock runs while the transport is stopped, and on through blocks of any size.
    assert_eq!(e.clock(), 320);
    run(&mut e, 100);
    assert_eq!(e.clock(), 420);
    // Not listening: a note-on is dropped, a note-off still arrives. An audio track refuses.
    c.send(Command::SetTrackArm {
        track: 0,
        arm: false,
    })
    .unwrap();
    run(&mut e, 64);
    notes.lock().unwrap().clear();
    live.send(note(62, 0.5, 500));
    live.send(note(61, 0.0, 500));
    live.send(LiveNote {
        track: 2,
        ..note(62, 0.5, 500)
    });
    run(&mut e, 128);
    let got: Vec<(u64, bool, u8)> = notes
        .lock()
        .unwrap()
        .iter()
        .map(|(t, n)| (*t, n.on, n.pitch))
        .collect();
    assert_eq!(got, vec![(500, false, 61)]);
    assert_eq!(c.status().refused(), 1);
}

#[test]
fn the_synth_starts_a_timed_live_note_on_its_frame() {
    let (mut e, mut c) = small();
    let mut live = c.live_input().unwrap();
    c.send(Command::SetInstrument {
        track: 1,
        synth: Some(sine_synth()),
    })
    .unwrap();
    c.send(Command::SetTrackArm {
        track: 1,
        arm: true,
    })
    .unwrap();
    run(&mut e, 64);
    live.send(LiveNote {
        track: 1,
        pitch: 69,
        velocity: 1.0,
        at: 64 + 40,
        kind: EventKind::Note,
        channel: 0,
    });
    let (l, _) = run(&mut e, 64);
    assert!(l[..40].iter().all(|x| *x == 0.0), "silent before its frame");
    assert!(l[41..].iter().any(|x| x.abs() > 1e-4), "sounding after it");
}

#[test]
fn live_offsets() {
    assert_eq!(live_offset(110, 100, 64), Some(10));
    assert_eq!(live_offset(90, 100, 64), Some(0), "late: at the start");
    assert_eq!(live_offset(163, 100, 64), Some(63));
    assert_eq!(live_offset(164, 100, 64), None, "the next block's");
}

#[test]
fn a_plugin_for_a_missing_slot_is_refused_and_handed_back() {
    let (mut e, mut c) = small();
    let (p, _, _) = probe(0.0);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(INSERTS),
        plugin: Some(p),
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 1);
    assert_eq!(c.collect(), 1);
}

#[test]
fn transport_counts_quarter_notes_from_bar_one() {
    let t = Transport::steady(true, 48_000 * 3, 120.0, 4, 48_000);
    assert!(
        approx(t.quarters() as f32, 4.0),
        "two seconds past bar one at 120 bpm"
    );
    assert!(approx(t.bar_start() as f32, 4.0));
    let early = Transport { position: 0, ..t };
    assert!(approx(early.quarters() as f32, -2.0));
    assert!(approx(early.bar_start() as f32, -4.0));
}

#[test]
fn envelope_joins_points_with_lines() {
    let p = [(100, 0.0), (200, 1.0), (300, 0.5)];
    assert_eq!(dsp::envelope_at(&[], 5), None);
    assert_eq!(dsp::envelope_at(&p, 0), Some(0.0));
    assert_eq!(dsp::envelope_at(&p, 150), Some(0.5));
    assert_eq!(dsp::envelope_at(&p, 200), Some(1.0));
    assert_eq!(dsp::envelope_at(&p, 250), Some(0.75));
    assert_eq!(dsp::envelope_at(&p, 999), Some(0.5));
    // Two points on one frame: a jump, the later value from there on.
    let jump = [(0, 0.0), (100, 0.0), (100, 1.0), (200, 1.0)];
    assert_eq!(dsp::envelope_at(&jump, 99), Some(0.0));
    assert_eq!(dsp::envelope_at(&jump, 100), Some(1.0));
    let e = Envelope::new(vec![(200, 1.0), (100, 0.0), (150, f32::NAN)]);
    assert_eq!(e.points(), &[(100, 0.0), (200, 1.0)]);
}

#[test]
fn envelope_curves_follow_their_points() {
    // Out of order, a NaN point dropped: each curve stays with its point.
    let e = Envelope::with_curves(vec![
        (200, 1.0, 0.0),
        (0, 0.0, 0.5),
        (100, 0.5, f32::NAN),
        (50, f32::NAN, 0.9),
        (300, 0.0, 7.0),
    ]);
    assert_eq!(e.points(), &[(0, 0.0), (100, 0.5), (200, 1.0), (300, 0.0)]);
    assert_eq!(e.curves(), &[0.5, 0.0, 0.0, 1.0]);
    let want = 0.5 * dsp::curve_shape(0.5, 0.5) as f32;
    assert!((e.at(50).unwrap() - want).abs() < 1e-6);
    assert_eq!(e.at(150), Some(0.75));
    // All straight: no curves kept, the same as `new`.
    let s = Envelope::with_curves(vec![(0, 0.0, 0.0), (10, 1.0, 0.0)]);
    assert!(s.curves().is_empty());
    assert_eq!(s.at(5), Envelope::new(vec![(0, 0.0), (10, 1.0)]).at(5));
}

#[test]
fn automation_moves_the_fader_and_pan() {
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(48_000, 1.0)),
    })
    .unwrap();
    // The fader rises from silence at 0 to full at 6400; the set gain (0.25) is ignored.
    c.send(Command::SetTrackGain {
        track: 0,
        gain: 0.25,
    })
    .unwrap();
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Gain,
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0), (6400, 1.0)]))),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 8000);
    let g = pan_gains(1.0, 0.0)[0];
    // Ramped across each block to the value at its end: the line itself.
    assert!((l[3200] - 0.5 * g).abs() < 1e-3, "{}", l[3200]);
    assert!(approx(l[7000], g), "{}", l[7000]);
    // Hard right by automation: nothing on the left.
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Pan,
        envelope: Some(Arc::new(Envelope::new(vec![(0, 1.0)]))),
    })
    .unwrap();
    let (l, r) = run(&mut e, 256);
    assert!(
        approx(l[200], 0.0) && approx(r[200], 1.0),
        "{} {}",
        l[200],
        r[200]
    );
    // Taken off, the set values come back.
    for param in [Param::Gain, Param::Pan] {
        c.send(Command::SetAutomation {
            track: 0,
            param,
            envelope: None,
        })
        .unwrap();
    }
    // A send that doesn't exist is refused (and its envelope handed back).
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Send(9),
        envelope: Some(Arc::new(Envelope::new(vec![(0, 1.0)]))),
    })
    .unwrap();
    let (l, _) = run(&mut e, 256);
    assert!(approx(l[200], 0.25 * g), "{}", l[200]);
    assert_eq!(c.status().refused(), 1);
}

#[test]
fn automation_moves_a_device_parameter_and_lets_go_of_it() {
    use params::DeviceParam;
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(48_000, 0.5)),
    })
    .unwrap();
    // The utility on at +6 dB; automation takes its gain down to -6 dB.
    c.send(Command::SetTrackUtility {
        track: 0,
        utility: devices::UtilitySettings {
            on: true,
            gain_db: 6.0206,
            ..Default::default()
        },
    })
    .unwrap();
    c.send(Command::SetTrackChain {
        track: 0,
        chain: devices::Chain::new(&[devices::Device::Utility]).unwrap(),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let g = pan_gains(1.0, 0.0)[0];
    let (l, _) = run(&mut e, 2048);
    assert!(approx(l[2000], 1.0 * g), "set: {}", l[2000]);
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Device(DeviceParam::UtilGain),
        envelope: Some(Arc::new(Envelope::new(vec![(0, -6.0206)]))),
    })
    .unwrap();
    let (l, _) = run(&mut e, 2048);
    assert!(approx(l[2000], 0.25 * g), "automated: {}", l[2000]);
    // Changing the set value while automated changes nothing heard.
    c.send(Command::SetTrackUtility {
        track: 0,
        utility: devices::UtilitySettings {
            on: true,
            gain_db: 0.0,
            ..Default::default()
        },
    })
    .unwrap();
    let (l, _) = run(&mut e, 2048);
    assert!(approx(l[2000], 0.25 * g), "still automated: {}", l[2000]);
    // Taken off: the set value (now 0 dB) comes back.
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Device(DeviceParam::UtilGain),
        envelope: None,
    })
    .unwrap();
    let (l, _) = run(&mut e, 2048);
    assert!(approx(l[2000], 0.5 * g), "let go: {}", l[2000]);
    // Codes round-trip: fader, pan, sends A and B, the devices, then sends C onwards (songs
    // saved with two returns keep their codes).
    let codes: Vec<usize> = (0..4 + params::DEVICE_PARAMS)
        .chain(MORE_SENDS_AT..PARAMS)
        .collect();
    for &i in &codes {
        assert_eq!(Param::from_index(i).and_then(Param::index), Some(i));
    }
    assert_eq!(Param::Send(1).index(), Some(3));
    assert_eq!(Param::Send(2).index(), Some(MORE_SENDS_AT));
    assert_eq!(Param::from_index(4 + params::DEVICE_PARAMS), None);
    assert_eq!(Param::from_index(PARAMS), None);
}

#[test]
fn automation_moves_a_plug_in_parameter() {
    let (mut e, mut c) = small();
    let (p, _, _) = probe(0.0);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(p),
    })
    .unwrap();
    c.send(Command::SetPluginAutomation {
        track: 0,
        slot: Slot::Insert(0),
        id: 7,
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0), (4800, 0.5)]))),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let g = pan_gains(1.0, 0.0)[0];
    let (l, _) = run(&mut e, 6400);
    // A plug-in that ignores offsets keeps the last value it is given (the block's last
    // frame's): by 4800 it holds 0.5.
    assert!(l[2400] > 0.1 * g && l[2400] < 0.4 * g, "{}", l[2400]);
    assert!(approx(l[6000], 0.5 * g), "{}", l[6000]);
    // Too many automated parameters on one track: the 33rd is refused, its envelope handed back.
    for id in 100..100 + PLUGIN_AUTOS as u32 {
        c.send(Command::SetPluginAutomation {
            track: 0,
            slot: Slot::Insert(1),
            id,
            envelope: Some(Arc::new(Envelope::new(vec![(0, 0.1)]))),
        })
        .unwrap();
    }
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 1);
    // Stopping one that isn't automated is nothing; stopping one frees its place.
    c.send(Command::SetPluginAutomation {
        track: 0,
        slot: Slot::Insert(0),
        id: 7,
        envelope: None,
    })
    .unwrap();
    c.send(Command::SetPluginAutomation {
        track: 0,
        slot: Slot::Insert(3),
        id: 1,
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.1)]))),
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 1);
}

type Points = Arc<std::sync::Mutex<Vec<(u64, u32, u32, f64)>>>;

/// A plug-in for tests that records each parameter point it is given: (the timeline frame of
/// the block it lands in, the parameter, the offset, the value).
struct Recorder {
    frame: u64,
    points: Points,
}

impl Plugin for Recorder {
    fn process(&mut self, t: &Transport, _: &[NoteEvent], l: &mut [f32], _: &mut [f32]) {
        // Points come before the block they land in, which starts where this one ends.
        self.frame = t.position + l.len() as u64;
    }
    fn set_param_at(&mut self, id: u32, offset: u32, value: f64) {
        self.points
            .lock()
            .unwrap()
            .push((self.frame, id, offset, value));
    }
}

#[test]
fn plug_in_automation_lands_on_its_frames() {
    let (mut e, mut c) = small();
    let points: Points = Default::default();
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Box::new(Recorder {
            frame: 0,
            points: points.clone(),
        })),
    })
    .unwrap();
    // 0 to 1 across 6400 frames, then held.
    c.send(Command::SetPluginAutomation {
        track: 0,
        slot: Slot::Insert(0),
        id: 3,
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0), (6400, 1.0)]))),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    // The first block only sets things up (the recorder learns where blocks start from it).
    run(&mut e, 64);
    points.lock().unwrap().clear();
    for _ in 0..120 {
        run(&mut e, 64);
    }
    let got = points.lock().unwrap().clone();
    let at = |f: u64| f.min(6400) as f64 / 6400.0;
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    // While it ramps, each block gets its first frame's value at offset 0 and its last
    // frame's at offset 63: the plug-in follows the line exactly, not a block early.
    let ramp: Vec<_> = got.iter().filter(|p| p.0 + 64 <= 6400).collect();
    assert_eq!(ramp.len(), 2 * (6400 / 64 - 1), "{:?}", &got[..4]);
    for pair in ramp.chunks(2) {
        let block = pair[0].0;
        let (a, b) = (pair[0], pair[1]);
        assert!(
            a.0 == block && a.1 == 3 && a.2 == 0 && near(a.3, at(block)),
            "{a:?}"
        );
        assert!(
            b.0 == block && b.1 == 3 && b.2 == 63 && near(b.3, at(block + 63)),
            "{b:?}"
        );
    }
    // Where it starts to hold, the block gets its value at offset 0; then nothing more.
    assert_eq!(*got.last().unwrap(), (6400, 3, 0, 1.0));
    assert_eq!(got.len(), ramp.len() + 1);
    // A jump: a point at offset 0 alone (the value holds across the block).
    c.send(Command::SetPluginAutomation {
        track: 0,
        slot: Slot::Insert(0),
        id: 3,
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.25)]))),
    })
    .unwrap();
    points.lock().unwrap().clear();
    run(&mut e, 64);
    run(&mut e, 64);
    let got = points.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].1, got[0].2, got[0].3), (3, 0, 0.25));
}

#[test]
fn plugin_points_are_the_block_ends() {
    let env = Envelope::new(vec![(0, 0.0), (100, 1.0), (200, 1.0), (300, 2.0)]);
    let nan = f32::NAN;
    // Nothing given yet: both ends.
    assert_eq!(plugin_points(&env, 0, 11, nan), [Some(0.0), Some(0.1)]);
    // Continuing a ramp: the start differs from the last block's end by one frame.
    assert_eq!(plugin_points(&env, 50, 11, 0.49), [Some(0.5), Some(0.6)]);
    // Held: nothing; the start is already there: the end only.
    assert_eq!(plugin_points(&env, 150, 10, 1.0), [None, None]);
    assert_eq!(plugin_points(&env, 95, 6, 0.95), [None, Some(1.0)]);
    // A step at the start that holds: offset 0 only. One frame: offset 0 only.
    assert_eq!(plugin_points(&env, 150, 10, 0.3), [Some(1.0), None]);
    assert_eq!(plugin_points(&env, 50, 1, nan), [Some(0.5), None]);
    // Clamped to 0..1.
    assert_eq!(plugin_points(&env, 250, 10, 1.0), [None, None]);
    assert_eq!(
        plugin_points(&Envelope::default(), 0, 10, nan),
        [None, None]
    );
}

fn sine(frames: usize, freq: f32, amp: f32) -> Vec<f32> {
    (0..frames)
        .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / SAMPLE_RATE as f32).sin())
        .collect()
}

#[test]
fn limiter_holds_the_ceiling_and_lets_quiet_through() {
    use master::{Limiter, LimiterSettings, LOOKAHEAD};
    let mut lim = Limiter::default();
    lim.set(&LimiterSettings {
        on: true,
        gain_db: 12.0,
        ceiling_db: -1.0,
        release_ms: 50.0,
    });
    let ceiling = fx::db_to_gain(-1.0);
    // A loud tone with sudden spikes, in odd block sizes.
    let mut l = sine(48_000, 220.0, 0.5);
    for i in (1000..48_000).step_by(4801) {
        l[i] = 1.0;
    }
    let mut r = l.clone();
    let mut deepest = 0.0f32;
    for (lb, rb) in l.chunks_mut(333).zip(r.chunks_mut(333)) {
        lim.process(lb, rb, true);
        deepest = deepest.min(lim.reduction);
    }
    let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak <= ceiling + 1e-6, "peak {peak} over {ceiling}");
    assert!(deepest < -6.0, "it limited: {deepest}");
    // Quiet input passes untouched, just delayed by the look-ahead.
    let mut quiet = Limiter::default();
    quiet.set(&LimiterSettings {
        on: true,
        ..Default::default()
    });
    let src = sine(4096, 440.0, 0.1);
    let (mut a, mut b) = (src.clone(), src.clone());
    quiet.process(&mut a, &mut b, true);
    for i in LOOKAHEAD..4096 {
        assert!((a[i] - src[i - LOOKAHEAD]).abs() < 1e-6);
    }
    assert_eq!(quiet.reduction, 0.0);
}

#[test]
fn while_monitoring_the_limiter_adds_no_delay_and_still_holds_the_ceiling() {
    use master::{Limiter, LimiterSettings};
    let mut lim = Limiter::default();
    lim.set(&LimiterSettings {
        on: true,
        gain_db: 12.0,
        ceiling_db: -1.0,
        release_ms: 50.0,
    });
    let ceiling = fx::db_to_gain(-1.0);
    let mut l = sine(9600, 220.0, 0.5);
    l[3000] = 1.0;
    let mut r = l.clone();
    for (k, (lb, rb)) in l.chunks_mut(128).zip(r.chunks_mut(128)).enumerate() {
        // Switch modes part way, both ways.
        lim.process(lb, rb, (20..50).contains(&k));
    }
    let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak <= ceiling + 1e-6, "peak {peak}");
    // Quiet input comes straight through, undelayed.
    let mut quiet = Limiter::default();
    quiet.set(&LimiterSettings {
        on: true,
        ..Default::default()
    });
    let src = sine(512, 440.0, 0.1);
    let (mut a, mut b) = (src.clone(), src.clone());
    quiet.process(&mut a, &mut b, false);
    assert!(a.iter().zip(&src).all(|(x, y)| (x - y).abs() < 1e-6));
}

#[test]
fn an_armed_track_takes_the_limiter_look_ahead_out_of_what_is_heard() {
    // When the monitored input first sounds, with the limiter off and on.
    let first_sound = |limit: bool| {
        let (mut e, mut c) = small();
        c.send(Command::SetLimiter(master::LimiterSettings {
            on: limit,
            ..Default::default()
        }))
        .unwrap();
        arm(&mut c, 0, false);
        let silence = vec![0.0f32; 512];
        let quiet: Vec<f32> = (0..256).flat_map(|_| [0.1f32, 0.0]).collect();
        let mut out = Vec::new();
        for block in 0..6 {
            let input = if block < 3 { &silence } else { &quiet };
            out.extend(run_in(&mut e, input, 256).0);
        }
        out.iter().position(|x| x.abs() > 1e-4).unwrap()
    };
    assert_eq!(first_sound(true), first_sound(false));
}

#[test]
fn loudness_matches_bs1770() {
    use master::Loudness;
    // A 997 Hz tone at -20 dBFS in both channels is -20 LUFS (0 dBFS in one channel is -3.01).
    let mut m = Loudness::default();
    let tone = sine(48_000 * 4, 997.0, fx::db_to_gain(-20.0));
    for c in tone.chunks(128) {
        m.process(c, c);
    }
    assert!(
        (m.momentary() + 20.0).abs() < 0.1,
        "momentary {}",
        m.momentary()
    );
    assert!(
        (m.short_term() + 20.0).abs() < 0.1,
        "short {}",
        m.short_term()
    );
    assert!(
        (m.integrated() + 20.0).abs() < 0.1,
        "integrated {}",
        m.integrated()
    );
    // Ten quiet seconds at -40 fall under the relative gate: integrated stays near -20.
    let quiet = sine(48_000 * 10, 997.0, fx::db_to_gain(-40.0));
    for c in quiet.chunks(128) {
        m.process(c, c);
    }
    assert!((m.momentary() + 40.0).abs() < 0.1);
    assert!(
        (m.integrated() + 20.0).abs() < 0.3,
        "gated {}",
        m.integrated()
    );
    m.reset();
    assert_eq!(m.integrated(), f32::NEG_INFINITY);
}

#[test]
fn master_chain_limits_and_meters_the_output() {
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(
            1,
            0,
            Arc::new(Sample::new(
                sine(96_000, 200.0, 1.0),
                sine(96_000, 200.0, 1.0),
            )),
        ),
    })
    .unwrap();
    c.send(Command::SetLimiter(master::LimiterSettings {
        on: true,
        gain_db: 6.0,
        ceiling_db: -3.0,
        release_ms: 80.0,
    }))
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, r) = run(&mut e, 48_000);
    let peak = l
        .iter()
        .chain(&r)
        .skip(512)
        .fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak <= fx::db_to_gain(-3.0) + 1e-5, "{peak}");
    let red = c.status().take_master_reduction();
    assert!(red[1] > 3.0, "{red:?}");
    let [mo, _, int] = c.status().loudness();
    assert!(mo.is_finite() && int.is_finite() && mo < 0.0, "{mo} {int}");
    c.send(Command::ResetLoudness).unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().loudness()[2], f32::NEG_INFINITY);
}

#[test]
fn true_peak_finds_the_peak_between_samples() {
    // A tone at a quarter of the sample rate, 45 degrees off: every sample sits at 0.707 of
    // the wave's peak, which is 1.0 between them.
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let s: Vec<f32> = (0..48_000).map(|i| [h, h, -h, -h][i % 4]).collect();
    let sample_peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!((sample_peak - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
    let tp = master::true_peak(&s, &s);
    assert!((tp - 1.0).abs() < 0.03, "true peak {tp}");
    let (lufs, tp2) = master::analyse(&s, &s);
    assert!(lufs.is_finite() && (tp2 - tp).abs() < 1e-6);
}

#[test]
fn true_peak_in_pieces_matches_the_whole() {
    let mut seed = 7u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    };
    for n in [0usize, 1, 3, 6, 7, 12, 13, 1000, 4097] {
        let l: Vec<f32> = (0..n).map(|_| noise()).collect();
        let r: Vec<f32> = (0..n).map(|_| 0.5 * noise()).collect();
        let whole = master::true_peak(&l, &r);
        for chunk in [1usize, 5, 256] {
            let mut tp = master::TruePeak::default();
            for (a, b) in l.chunks(chunk).zip(r.chunks(chunk)) {
                tp.process(a, b);
            }
            let got = tp.finish();
            assert!(
                (got - whole).abs() < 1e-6,
                "{n} frames in {chunk}s: {got} vs {whole}"
            );
        }
    }
}

// ---- Groups and sidechains ----

fn clip_on(c: &mut Controller, track: usize, value: f32) {
    c.send(Command::AddClip {
        track,
        clip: Clip::whole(track as ClipId + 1, 0, constant(48_000, value)),
    })
    .unwrap();
}

fn route(c: &mut Controller, track: usize, output: Option<usize>) {
    c.send(Command::SetTrackOutput { track, output }).unwrap();
}

#[test]
fn a_group_plays_its_tracks_through_its_own_fader_in_the_same_block() {
    let (mut e, mut c) = small();
    // Tracks 1 and 3 into group 0 (a group above its tracks, so it runs after them).
    clip_on(&mut c, 1, 0.5);
    // Track 3's clip starts mid-block: it must reach the master on that very frame.
    c.send(Command::AddClip {
        track: 3,
        clip: Clip::whole(4, 300, constant(48_000, 0.25)),
    })
    .unwrap();
    route(&mut c, 1, Some(0));
    route(&mut c, 3, Some(0));
    c.send(Command::SetTrackGain {
        track: 0,
        gain: 0.5,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let centre = pan_gains(1.0, 0.0)[0];
    let (l, _) = run(&mut e, 512);
    let alone = 0.5 * centre * 0.5 * centre;
    let both = (0.5 + 0.25) * centre * 0.5 * centre;
    assert!((l[299] - alone).abs() < 1e-5, "{} vs {alone}", l[299]);
    assert!((l[300] - both).abs() < 1e-5, "{} vs {both}", l[300]);
    assert!((l[511] - both).abs() < 1e-5);
    assert!(c.status().take_track_peak(0) > 0.15, "the group meters");
    // Muting the group silences its tracks.
    c.send(Command::SetTrackMute {
        track: 0,
        mute: true,
    })
    .unwrap();
    run(&mut e, 64);
    let (l, _) = run(&mut e, 64);
    assert!(l.iter().all(|v| v.abs() < 1e-7));
}

#[test]
fn soloing_a_track_keeps_its_group_and_soloing_a_group_keeps_its_tracks() {
    let (mut e, mut c) = small();
    clip_on(&mut c, 1, 0.5);
    clip_on(&mut c, 2, 0.25);
    clip_on(&mut c, 3, 0.125); // straight to the master
    route(&mut c, 1, Some(0));
    route(&mut c, 2, Some(0));
    let centre = pan_gains(1.0, 0.0)[0];
    c.send(Command::SetTrackSolo {
        track: 1,
        solo: true,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 64);
    let (l, _) = run(&mut e, 64);
    assert!(
        (l[63] - 0.5 * centre * centre).abs() < 1e-5,
        "only track 1, through the group"
    );
    c.send(Command::SetTrackSolo {
        track: 1,
        solo: false,
    })
    .unwrap();
    c.send(Command::SetTrackSolo {
        track: 0,
        solo: true,
    })
    .unwrap();
    run(&mut e, 64);
    let (l, _) = run(&mut e, 64);
    assert!(
        (l[63] - 0.75 * centre * centre).abs() < 1e-5,
        "the group and both its tracks"
    );
}

#[test]
fn a_route_that_makes_a_loop_is_refused() {
    let (mut e, mut c) = small();
    route(&mut c, 1, Some(0));
    route(&mut c, 0, Some(1)); // loop
    route(&mut c, 2, Some(2)); // itself
    route(&mut c, 2, Some(9)); // no such track
    c.send(Command::SetSidechain {
        track: 1,
        device: devices::Device::Comp,
        source: Some(0), // 0 hears 1 (its group), so 1 can't hear 0
        pre: false,
    })
    .unwrap();
    c.send(Command::SetSidechain {
        track: 1,
        device: devices::Device::Eq, // not a device with a sidechain
        source: Some(2),
        pre: false,
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 5);
    // Track 1 still reaches the master through group 0.
    clip_on(&mut c, 1, 0.5);
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 64);
    assert!(l[63] > 0.2);
}

#[test]
fn a_sidechain_ducks_a_track_by_another_tracks_sound() {
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.1); // a quiet pad, well under the threshold on its own
    clip_on(&mut c, 1, 1.0); // a loud key...
    route(&mut c, 1, Some(2));
    c.send(Command::SetTrackMute {
        track: 2,
        mute: true,
    })
    .unwrap(); // ...heard only through a muted group
    c.send(Command::SetTrackComp {
        track: 0,
        comp: fx::CompSettings {
            on: true,
            threshold_db: -20.0,
            ratio: 100.0,
            knee_db: 0.0,
            attack_ms: 0.1,
            release_ms: 50.0,
            makeup_db: 0.0,
        },
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let centre = pan_gains(1.0, 0.0)[0];
    let (l, _) = run(&mut e, 4096);
    assert!((l[4095] - 0.1 * centre).abs() < 1e-4, "no key: untouched");
    c.send(Command::SetSidechain {
        track: 0,
        device: devices::Device::Comp,
        source: Some(1),
        pre: false,
    })
    .unwrap();
    let (l, _) = run(&mut e, 4096);
    // The key is at -3 dB after track 1's centre pan, 17 dB over: turned down by about 17 dB.
    let want = 0.1 * centre * fx::db_to_gain(-(fx::gain_to_db(centre) + 20.0) * 0.99);
    assert!((l[4095] - want).abs() < 2e-3, "{} vs {want}", l[4095]);
    assert!(c.status().refused() == 0);
}

#[test]
fn a_muted_ghost_track_keys_a_sidechain_listening_before_its_fader() {
    let comp = fx::CompSettings {
        on: true,
        threshold_db: -20.0,
        ratio: 100.0,
        knee_db: 0.0,
        attack_ms: 0.1,
        release_ms: 50.0,
        makeup_db: 0.0,
    };
    // The pad's level at the end, with the ghost kick muted, listening after or before its fader.
    let pad_level = |pre: bool| {
        let (mut e, mut c) = small();
        clip_on(&mut c, 0, 0.1);
        clip_on(&mut c, 1, 1.0);
        c.send(Command::SetTrackMute {
            track: 1,
            mute: true,
        })
        .unwrap();
        c.send(Command::SetTrackComp { track: 0, comp }).unwrap();
        c.send(Command::SetSidechain {
            track: 0,
            device: devices::Device::Comp,
            source: Some(1),
            pre,
        })
        .unwrap();
        c.send(Command::Play).unwrap();
        let (l, _) = run(&mut e, 4096);
        l[4095]
    };
    let centre = pan_gains(1.0, 0.0)[0];
    assert!(
        (pad_level(false) - 0.1 * centre).abs() < 1e-4,
        "post-fader: a muted key is silent"
    );
    assert!(pad_level(true) < 0.1 * centre * 0.2, "pre-fader: it ducks");
    // (Only the ducked pad is heard: the muted kick itself stays silent.)
}

#[test]
fn the_scope_keeps_the_last_frames_of_the_output() {
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.5);
    c.send(Command::Play).unwrap();
    run(&mut e, 64);
    let (l, r) = run(&mut e, 64);
    let mut out = vec![0.0; 32];
    c.status().scope(&mut out);
    for (i, v) in out.iter().enumerate() {
        assert!((v - 0.5 * (l[32 + i] + r[32 + i])).abs() < 1e-7);
    }
}

#[test]
fn the_master_on_a_premaster_render_matches_a_full_render() {
    let song = |c: &mut Controller, master: bool| {
        let s = Arc::new(Sample::new(
            sine(24_000, 200.0, 0.9),
            sine(24_000, 310.0, 0.8),
        ));
        c.send(Command::AddClip {
            track: 0,
            clip: Clip::whole(1, 0, s),
        })
        .unwrap();
        if master {
            c.send(Command::SetMasterGain(0.7)).unwrap();
            c.send(Command::SetMasterEq(fx::EqSettings {
                on: true,
                cut: 40.0,
                low_freq: 120.0,
                low_db: 3.0,
                mid_freq: 1000.0,
                mid_db: -2.0,
                mid_q: 1.0,
                high_freq: 8000.0,
                high_db: 1.5,
            }))
            .unwrap();
            c.send(Command::SetMasterComp(fx::CompSettings {
                on: true,
                threshold_db: -18.0,
                ..Default::default()
            }))
            .unwrap();
            c.send(Command::SetLimiter(master::LimiterSettings {
                on: true,
                gain_db: 8.0,
                ceiling_db: -1.0,
                release_ms: 80.0,
            }))
            .unwrap();
        }
        c.send(Command::Play).unwrap();
    };
    // As exports render: one frame first (so the faders start at full level), then blocks.
    let render = |e: &mut Engine| {
        let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
        e.process(&mut l[..1], &mut r[..1]);
        e.process(&mut l[1..], &mut r[1..]);
        (l, r)
    };
    let (mut e, mut c) = small();
    song(&mut c, true);
    let (fl, fr) = render(&mut e);
    let (mut e, mut c) = small();
    song(&mut c, false);
    let (mut pl, mut pr) = render(&mut e);
    let (mut m, mut mc) = small();
    song(&mut mc, true);
    m.master_offline(&mut pl, &mut pr);
    let worst = fl
        .iter()
        .zip(&pl)
        .chain(fr.iter().zip(&pr))
        .fold(0.0f32, |w, (a, b)| w.max((a - b).abs()));
    assert!(worst < 1e-5, "{worst}");
    assert!(fl.iter().any(|x| x.abs() > 0.5), "the song is there");
}

#[test]
fn routes_sent_together_are_refused_exactly_as_one_by_one() {
    // Random outputs and sidechains, some making loops: all in one block, or a block each,
    // the same ones are refused and the routing ends the same.
    let config = Config {
        max_block: 32,
        tracks: 12,
        clips_per_track: 1,
        queue: 512,
        record_buffer: 1024,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: 0,
    };
    let mut seed = 0x2545_f491_u64;
    let mut rand = |m: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % m as u64) as usize
    };
    let mut refused = 0;
    for _ in 0..40 {
        // (output?, track, to, pre)
        let cmds: Vec<(bool, usize, Option<usize>, bool)> = (0..60)
            .map(|_| {
                (
                    rand(2) == 0,
                    rand(12),
                    (rand(13) < 12).then(|| rand(12)),
                    rand(2) == 0,
                )
            })
            .collect();
        let cmd = |&(output, track, to, pre): &(bool, usize, Option<usize>, bool)| {
            if output {
                Command::SetTrackOutput { track, output: to }
            } else {
                Command::SetSidechain {
                    track,
                    device: devices::Device::Comp,
                    source: to,
                    pre,
                }
            }
        };
        let (mut a, mut ca) = new(config);
        let (mut b, mut cb) = new(config);
        for c in &cmds {
            ca.send(cmd(c)).unwrap();
            cb.send(cmd(c)).unwrap();
            run(&mut b, 1);
        }
        run(&mut a, 1);
        assert_eq!(ca.status().refused(), cb.status().refused());
        refused += ca.status().refused();
        assert_eq!(a.routing.outputs, b.routing.outputs);
        assert_eq!(a.routing.keys, b.routing.keys);
        assert_eq!(a.routing.order, b.routing.order);
    }
    assert!(refused > 40, "loops were tried: {refused}");
}

/// An insert that delays its sound by `frames` and says so.
struct Late {
    d: dsp::Delay,
    frames: u32,
}

impl Late {
    fn boxed(frames: usize) -> Box<dyn Plugin> {
        let mut d = dsp::Delay::new(frames);
        d.set(frames);
        Box::new(Late {
            d,
            frames: frames as u32,
        })
    }
}

impl Plugin for Late {
    fn process(&mut self, _: &Transport, _: &[NoteEvent], left: &mut [f32], right: &mut [f32]) {
        self.d.process(left, right, true);
    }
    fn latency(&self) -> u32 {
        self.frames
    }
}

#[test]
fn plugin_delays_are_compensated_through_groups_to_the_master() {
    let config = Config {
        max_block: 64,
        tracks: 4,
        clips_per_track: 2,
        queue: 64,
        record_buffer: 1024,
        max_latency: 4096,
        returns: crate::RETURNS,
        voices: 16,
        workers: 0,
    };
    let (mut e, mut c) = new(config);
    // A click at frame 100 on tracks 0, 1 and 2. Track 0 has a 300-frame plug-in, both feed
    // group 3, which has a 200-frame one; track 2 goes straight to the master.
    let mut click = vec![0.0; 200];
    click[0] = 1.0;
    let click = Arc::new(Sample::new(click.clone(), click));
    for t in 0..3 {
        c.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1 + t as u32, 100, click.clone()),
        })
        .unwrap();
        c.send(Command::SetTrackChain {
            track: t,
            chain: devices::Chain::default(),
        })
        .unwrap();
    }
    c.send(Command::SetTrackOutput {
        track: 0,
        output: Some(3),
    })
    .unwrap();
    c.send(Command::SetTrackOutput {
        track: 1,
        output: Some(3),
    })
    .unwrap();
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Late::boxed(300)),
    })
    .unwrap();
    c.send(Command::SetPlugin {
        track: 3,
        slot: Slot::Insert(0),
        plugin: Some(Late::boxed(200)),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 2048);
    assert_eq!(c.status().latency(), 500);
    // All three clicks land together, 500 frames late (the two in the group through its fader
    // as well as their own).
    let hits: Vec<usize> = (0..l.len()).filter(|&i| l[i].abs() > 1e-6).collect();
    assert_eq!(hits, [600]);
    let g = pan_gains(1.0, 0.0)[0];
    assert!((l[600] - (2.0 * g * g + g)).abs() < 1e-5, "{}", l[600]);
    // Taking the plug-ins out lines everything up on time again.
    for t in [0, 3] {
        c.send(Command::SetPlugin {
            track: t,
            slot: Slot::Insert(0),
            plugin: None,
        })
        .unwrap();
    }
    c.send(Command::Seek(0)).unwrap();
    let (l, _) = run(&mut e, 1024);
    assert_eq!(c.status().latency(), 0);
    let hits: Vec<usize> = (0..l.len()).filter(|&i| l[i].abs() > 1e-6).collect();
    assert_eq!(hits, [100]);
}

fn ramp_sample(frames: usize) -> Arc<Sample> {
    let v: Vec<f32> = (0..frames).map(|i| (i + 1) as f32 / 1000.0).collect();
    Arc::new(Sample::new(v.clone(), v))
}

#[test]
fn a_session_clip_loops_from_its_launch_until_stopped_then_the_arrangement_returns() {
    let (mut e, mut c) = small();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, constant(48_000, 0.25)),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    // Plays 50 frames of a 100-frame sample, every 80 frames, from frame 128 to frame 400.
    let mut audio = Clip::whole(9, 0, ramp_sample(100));
    audio.len = 50;
    let clip = SessionClip {
        audio: Some(audio),
        midi: None,
        len: 80,
        origin: None,
    };
    c.send(Command::Launch {
        track: 0,
        clip: Some(Box::new(clip)),
        at: 128,
    })
    .unwrap();
    let g = pan_gains(1.0, 0.0)[0];
    let (l, _) = run(&mut e, 128);
    // (The first block fades the track in.)
    assert!(
        l[64..].iter().all(|&x| (x - 0.25 * g).abs() < 1e-6),
        "the arrangement"
    );
    // One request waits at a time (a stop sent now would call the launch off): this one is
    // sent once the launch has happened.
    let (mut l, _) = run(&mut e, 64);
    c.send(Command::Launch {
        track: 0,
        clip: None,
        at: 400,
    })
    .unwrap();
    l.extend(run(&mut e, 448).0);
    // l[0] is frame 128.
    for (i, &x) in l.iter().enumerate().take(272) {
        let into = i % 80;
        let want = if into < 50 {
            (into + 1) as f32 / 1000.0 * g
        } else {
            0.0
        };
        assert!((x - want).abs() < 1e-6, "frame {}: {x} not {want}", 128 + i);
    }
    assert!(
        l[272..].iter().all(|&x| x == 0.0),
        "stopped at 400, arrangement still off"
    );
    c.send(Command::BackToArrangement).unwrap();
    let (l, _) = run(&mut e, 64);
    assert!(
        l.iter().all(|&x| (x - 0.25 * g).abs() < 1e-6),
        "the arrangement again"
    );
}

#[test]
fn session_notes_loop_and_end_on_the_loop_and_where_they_stop() {
    let (mut e, mut c) = small();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine_synth()),
    })
    .unwrap();
    let (p, notes, released) = probe(0.0);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Instrument,
        plugin: Some(p),
    })
    .unwrap();
    let note = |start, len| Note {
        start,
        len,
        pitch: 60,
        velocity: 1.0,
    };
    c.send(Command::AddMidiClip {
        track: 0,
        clip: midi_clip(1, 0, 4000, vec![note(0, 1000)]),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    // A note longer than the 100-frame loop: cut off at each loop's end.
    let clip = SessionClip {
        audio: None,
        midi: Some(midi_clip(2, 0, 100, vec![note(10, 200)])),
        len: 100,
        origin: None,
    };
    c.send(Command::Launch {
        track: 0,
        clip: Some(Box::new(clip)),
        at: 70,
    })
    .unwrap();
    run(&mut e, 128);
    assert_eq!(
        released.load(Ordering::Relaxed),
        1,
        "the arrangement's note let go"
    );
    c.send(Command::Launch {
        track: 0,
        clip: None,
        at: 300,
    })
    .unwrap();
    run(&mut e, 512);
    let heard: Vec<(u64, bool)> = notes
        .lock()
        .unwrap()
        .iter()
        .map(|(f, n)| (*f, n.on))
        .collect();
    assert_eq!(
        heard,
        [
            (0, true),
            (80, true),
            (170, false),
            (180, true),
            (270, false),
            (280, true),
            (300, false)
        ]
    );
}

/// A jump of the playhead keeps session loops on the song's bars: the loop plays what it
/// would have played had it run there all along, counted from the frame it was launched on
/// (backwards too, for a jump to before it).
#[test]
fn a_session_loop_keeps_its_place_on_the_song_when_the_playhead_jumps() {
    let (mut e, mut c) = small();
    c.send(Command::Seek(1000)).unwrap();
    c.send(Command::Play).unwrap();
    let clip = SessionClip {
        audio: Some(Clip::whole(1, 0, ramp_sample(100))),
        midi: None,
        len: 100,
        origin: None,
    };
    c.send(Command::Launch {
        track: 0,
        clip: Some(Box::new(clip)),
        at: 1000,
    })
    .unwrap();
    run(&mut e, 128);
    let g = pan_gains(1.0, 0.0)[0];
    let first = |e: &mut Engine| run(e, 64).0[0] / g * 1000.0;
    // Forward to 1250: 50 into the loop (not 28 + 0, where it had got to).
    c.send(Command::Seek(1250)).unwrap();
    assert!((first(&mut e) - 51.0).abs() < 1e-3);
    // Back before the launch, to 930: the loop counted back from 1000, so 30 in.
    c.send(Command::Seek(930)).unwrap();
    assert!((first(&mut e) - 31.0).abs() < 1e-3);
    // The start of the song: 0 in.
    c.send(Command::Seek(0)).unwrap();
    assert!((first(&mut e) - 1.0).abs() < 1e-3);
}

/// A launch that reaches the engine after its frame starts at once, but in the place in its
/// loop it would have reached had it started on time: it stays on the bar grid.
#[test]
fn a_late_launch_keeps_the_phase_it_was_asked_for() {
    let (mut e, mut c) = small();
    c.send(Command::Play).unwrap();
    run(&mut e, 256);
    c.send(Command::Launch {
        track: 0,
        clip: Some(Box::new(SessionClip {
            audio: Some(Clip::whole(1, 0, ramp_sample(100))),
            midi: None,
            len: 100,
            origin: None,
        })),
        at: 200, // 56 frames ago
    })
    .unwrap();
    let (l, _) = run(&mut e, 64);
    let g = pan_gains(1.0, 0.0)[0];
    let at = |i: usize| l[i] / g * 1000.0;
    assert!((at(0) - 57.0).abs() < 1e-3, "56 frames in: {}", at(0));
    assert!((at(43) - 100.0).abs() < 1e-3);
    assert!(
        (at(44) - 1.0).abs() < 1e-3,
        "round again on frame 300, on the grid"
    );
}

/// A follow action's launch, sent long before its frame while another clip plays, switches
/// on exactly that frame, inside a block.
#[test]
fn a_launch_sent_ahead_switches_on_its_frame() {
    let (mut e, mut c) = small();
    c.send(Command::Play).unwrap();
    let clip = |id, len| {
        Some(Box::new(SessionClip {
            audio: Some(Clip::whole(id, 0, ramp_sample(len))),
            midi: None,
            len: len as u64,
            origin: None,
        }))
    };
    c.send(Command::Launch {
        track: 0,
        clip: clip(1, 100),
        at: 0,
    })
    .unwrap();
    run(&mut e, 10);
    // Sent on frame 10 for frame 1003.
    c.send(Command::Launch {
        track: 0,
        clip: clip(2, 300),
        at: 1003,
    })
    .unwrap();
    let (l, _) = run(&mut e, 1200);
    let g = pan_gains(1.0, 0.0)[0];
    let at = |f: usize| l[f - 10] / g * 1000.0;
    assert!(
        (at(1002) - 3.0).abs() < 1e-3,
        "the first clip up to 1002: {}",
        at(1002)
    );
    assert!(
        (at(1003) - 1.0).abs() < 1e-3,
        "the second from 1003: {}",
        at(1003)
    );
    assert!((at(1103) - 101.0).abs() < 1e-3);
}

/// Legato: a clip launched on frame 300 with its loop counted from frame 160 (where the clip
/// it takes over was launched) starts on 300, 40 frames into its loop of 100, and comes round
/// on the grid that origin sets; notes it would be holding start on its frame.
#[test]
fn a_legato_launch_carries_on_from_the_origin() {
    let (mut e, mut c) = small();
    c.send(Command::Play).unwrap();
    c.send(Command::Launch {
        track: 0,
        clip: Some(Box::new(SessionClip {
            audio: Some(Clip::whole(1, 0, ramp_sample(100))),
            midi: None,
            len: 100,
            origin: Some(160),
        })),
        at: 300,
    })
    .unwrap();
    let (l, _) = run(&mut e, 512);
    let g = pan_gains(1.0, 0.0)[0];
    let at = |i: usize| l[i] / g * 1000.0;
    assert_eq!(l[299], 0.0, "silent before it starts");
    assert!((at(300) - 41.0).abs() < 1e-3, "40 frames in: {}", at(300));
    assert!((at(359) - 100.0).abs() < 1e-3);
    assert!(
        (at(360) - 1.0).abs() < 1e-3,
        "round again on 360: {}",
        at(360)
    );
    // A later origin than its frame counts as none: it starts from the top.
    c.send(Command::Launch {
        track: 0,
        clip: Some(Box::new(SessionClip {
            audio: Some(Clip::whole(2, 0, ramp_sample(100))),
            midi: None,
            len: 100,
            origin: Some(5000),
        })),
        at: 600,
    })
    .unwrap();
    let (l, _) = run(&mut e, 256);
    assert!((l[600 - 512] / g * 1000.0 - 1.0).abs() < 1e-3);
}

/// A late MIDI launch: a note it missed that still sounds starts at once; one that already
/// ended is skipped; later notes keep their frames on the grid.
#[test]
fn a_late_midi_launch_catches_up_on_held_notes() {
    let (mut e, mut c) = small();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine_synth()),
    })
    .unwrap();
    let (p, notes, _) = probe(0.0);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Instrument,
        plugin: Some(p),
    })
    .unwrap();
    let note = |start, len, pitch| Note {
        start,
        len,
        pitch,
        velocity: 1.0,
    };
    c.send(Command::Play).unwrap();
    run(&mut e, 256);
    let clip = SessionClip {
        audio: None,
        midi: Some(midi_clip(
            2,
            0,
            100,
            vec![note(0, 80, 60), note(10, 30, 61), note(90, 5, 62)],
        )),
        len: 100,
        origin: None,
    };
    c.send(Command::Launch {
        track: 0,
        clip: Some(Box::new(clip)),
        at: 200, // 56 frames ago
    })
    .unwrap();
    run(&mut e, 64);
    let heard: Vec<(u64, bool, u8)> = notes
        .lock()
        .unwrap()
        .iter()
        .map(|(f, n)| (*f, n.on, n.pitch))
        .collect();
    assert_eq!(
        heard,
        [
            (256, true, 60),
            (280, false, 60),
            (290, true, 62),
            (295, false, 62),
            (300, true, 60),
            (310, true, 61)
        ]
    );
}

/// A request still waiting when the playhead jumps keeps its distance from the playhead: it
/// neither waits for its old frame to come round nor fires at once.
#[test]
fn a_waiting_launch_moves_with_a_seek() {
    for to in [5000u64, 0] {
        let (mut e, mut c) = small();
        c.send(Command::Play).unwrap();
        c.send(Command::Launch {
            track: 0,
            clip: Some(Box::new(SessionClip {
                audio: Some(Clip::whole(1, 0, constant(1000, 0.5))),
                midi: None,
                len: 1000,
                origin: None,
            })),
            at: 1000,
        })
        .unwrap();
        run(&mut e, 128);
        c.send(Command::Seek(to)).unwrap();
        let (l, _) = run(&mut e, 1024);
        let first = l.iter().position(|x| *x != 0.0);
        assert_eq!(first, Some(872), "seek to {to}");
    }
}

#[test]
fn a_session_clip_longer_than_its_sample_is_kept_inside_it() {
    let (mut e, mut c) = small();
    c.send(Command::Play).unwrap();
    let mut audio = Clip::whole(1, 0, ramp_sample(100));
    audio.offset = 60;
    audio.len = 1000;
    c.send(Command::Launch {
        track: 0,
        clip: Some(Box::new(SessionClip {
            audio: Some(audio),
            midi: None,
            len: 128,
            origin: None,
        })),
        at: 0,
    })
    .unwrap();
    let (l, _) = run(&mut e, 256);
    let g = pan_gains(1.0, 0.0)[0];
    // 40 frames of the sample (60..100), then silence, each 128 frames.
    assert!((l[128] - 61.0 / 1000.0 * g).abs() < 1e-6, "{}", l[128]);
    assert!((l[167] - 100.0 / 1000.0 * g).abs() < 1e-6);
    assert_eq!(l[168], 0.0);
}

fn drum_track(c: &mut Controller, track: usize) {
    c.send(Command::SetInstrument {
        track,
        synth: Some(synth::SynthSettings::default()),
    })
    .unwrap();
    c.send(Command::SetInstrumentKind {
        track,
        kind: sampler::Kind::Drums,
    })
    .unwrap();
}

#[test]
fn a_drum_rack_plays_its_pads_from_a_midi_clip_and_lights_them() {
    let (mut e, mut c) = small();
    drum_track(&mut c, 1);
    c.send(Command::SetDrumPadSample {
        track: 1,
        pad: 2,
        sample: Some(constant(4800, 0.5)),
    })
    .unwrap();
    let note = |start, pitch| Note {
        start,
        len: 100,
        pitch,
        velocity: 1.0,
    };
    c.send(Command::AddMidiClip {
        track: 1,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 48_000,
            // Pad 2 (note 38), and pad 0, which has no sample.
            notes: Arc::new(Notes::new(vec![note(10, 38), note(20, 36)])),
        },
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 1024);
    assert!(l[..10].iter().all(|x| *x == 0.0));
    assert!(
        l[200..1000].iter().any(|x| x.abs() > 0.2),
        "the pad sounded"
    );
    assert!(c.status().take_track_peak(1) > 0.2);
    assert_eq!(
        c.status().take_track_pads(1),
        0b100,
        "only the pad with a sample"
    );
    assert_eq!(c.status().take_track_pads(1), 0);
    // A new sample on the pad: the old one goes back to be freed.
    c.send(Command::SetDrumPadSample {
        track: 1,
        pad: 2,
        sample: None,
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.collect(), 1);
    // No such pad or track: refused, and the sample still comes back.
    c.send(Command::SetDrumPadSample {
        track: 1,
        pad: 16,
        sample: Some(constant(10, 0.1)),
    })
    .unwrap();
    c.send(Command::SetSamplerSample {
        track: 9,
        sample: Some(constant(10, 0.1)),
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 2);
    assert_eq!(c.collect(), 2);
}

/// A launched clip's first note, on the frame the session takes the track over, keeps
/// sounding: only the arrangement's notes are let go there.
#[test]
fn a_launched_clips_first_note_survives_the_takeover() {
    let (mut e, mut c) = small();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine_synth()),
    })
    .unwrap();
    let s = SessionClip {
        audio: None,
        midi: Some(midi_clip(
            2,
            0,
            48_000,
            vec![Note {
                start: 0,
                len: 40_000,
                pitch: 69,
                velocity: 1.0,
            }],
        )),
        len: 48_000,
        origin: None,
    };
    c.send(Command::Launch {
        track: 0,
        clip: Some(Box::new(s)),
        at: 100,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 9600);
    assert!(
        l[4800..].iter().any(|x| x.abs() > 0.1),
        "the note still sounds 100 ms on"
    );
}

/// The session taking a Sampler track over (or giving it back) lets the notes it was playing
/// go, as it does the synth's: a held arrangement note doesn't hang on.
#[test]
fn the_session_taking_over_lets_a_samplers_notes_go() {
    for back in [false, true] {
        let (mut e, mut c) = small();
        drum_track(&mut c, 0);
        c.send(Command::SetInstrumentKind {
            track: 0,
            kind: sampler::Kind::Sampler,
        })
        .unwrap();
        c.send(Command::SetSamplerSample {
            track: 0,
            sample: Some(constant(480_000, 0.5)),
        })
        .unwrap();
        let held = vec![Note {
            start: 0,
            len: 400_000,
            pitch: 60,
            velocity: 1.0,
        }];
        let clip = midi_clip(1, 0, 400_000, held.clone());
        if back {
            // The note is the session clip's; then the track goes back to an empty arrangement.
            let s = SessionClip {
                audio: None,
                midi: Some(midi_clip(2, 0, 400_000, held)),
                len: 400_000,
                origin: None,
            };
            c.send(Command::Launch {
                track: 0,
                clip: Some(Box::new(s)),
                at: 0,
            })
            .unwrap();
        } else {
            c.send(Command::AddMidiClip { track: 0, clip }).unwrap();
        }
        c.send(Command::Play).unwrap();
        let (l, _) = run(&mut e, 4800);
        assert!(l[4000..].iter().any(|x| x.abs() > 0.1), "it plays");
        if back {
            c.send(Command::BackToArrangement).unwrap();
        } else {
            c.send(Command::Launch {
                track: 0,
                clip: None,
                at: 4800,
            })
            .unwrap();
        }
        for _ in 0..20 {
            run(&mut e, 4800); // two seconds: well past the 200 ms release
        }
        let (l, _) = run(&mut e, 4800);
        assert!(l.iter().all(|x| x.abs() < 1e-4), "let go (back: {back})");
    }
}

#[test]
fn audition_plays_unarmed_and_the_sampler_follows_the_keyboard() {
    let (mut e, mut c) = small();
    drum_track(&mut c, 0);
    c.send(Command::SetInstrumentKind {
        track: 0,
        kind: sampler::Kind::Sampler,
    })
    .unwrap();
    let sine: Vec<f32> = (0..48_000)
        .map(|i| (i as f32 * 480.0 / 48_000.0 * std::f32::consts::TAU).sin())
        .collect();
    c.send(Command::SetSamplerSample {
        track: 0,
        sample: Some(Arc::new(Sample::new(sine.clone(), sine))),
    })
    .unwrap();
    c.send(Command::SetSampler {
        track: 0,
        settings: sampler::SamplerSettings {
            root: 60,
            ..Default::default()
        },
    })
    .unwrap();
    // Not armed: a live note is not heard, an audition is.
    c.send(Command::NoteOn {
        track: 0,
        pitch: 72,
        velocity: 1.0,
    })
    .unwrap();
    let (l, _) = run(&mut e, 512);
    assert!(l.iter().all(|x| *x == 0.0));
    c.send(Command::Audition {
        track: 0,
        pitch: 72,
        velocity: 1.0,
    })
    .unwrap();
    let mut out = Vec::new();
    for _ in 0..40 {
        out.extend(run(&mut e, 600).0);
    }
    let crossings = out[2400..]
        .windows(2)
        .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
        .count() as f32;
    let hz = crossings * 48_000.0 / (out.len() - 2400) as f32;
    assert!((hz - 960.0).abs() < 8.0, "an octave up: {hz}");
    c.send(Command::Audition {
        track: 0,
        pitch: 72,
        velocity: 0.0,
    })
    .unwrap();
    for _ in 0..40 {
        run(&mut e, 600);
    }
    let (l, _) = run(&mut e, 600);
    assert!(l.iter().all(|x| *x == 0.0), "let go, it stops");
    // An audio track can't audition.
    c.send(Command::Audition {
        track: 3,
        pitch: 60,
        velocity: 1.0,
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 1);
}

// ---- Return tracks ----

/// A click at `at` on `track`, `frames` long sample.
fn click_on(c: &mut Controller, track: usize, id: u32, at: u64) {
    let mut click = vec![0.0; 200];
    click[0] = 1.0;
    c.send(Command::AddClip {
        track,
        clip: Clip::whole(id, at, Arc::new(Sample::new(click.clone(), click))),
    })
    .unwrap();
}

/// Return `r` passes what it is sent straight through (no devices).
fn plain_return(c: &mut Controller, r: usize) {
    c.send(Command::SetTrackChain {
        track: RETURN_LANE + r,
        chain: devices::Chain::new(&[]).unwrap(),
    })
    .unwrap();
}

fn hits(l: &[f32]) -> Vec<usize> {
    (0..l.len()).filter(|&i| l[i].abs() > 1e-6).collect()
}

#[test]
fn eight_returns_each_hear_their_sends_before_or_after_the_fader() {
    let (mut e, mut c) = small();
    assert_eq!(RETURNS, 8);
    let g = pan_gains(1.0, 0.0)[0];
    for r in 0..RETURNS {
        plain_return(&mut c, r);
    }
    click_on(&mut c, 0, 1, 100);
    // The track's own sound is silent (fader at zero): a post-fader send hears nothing, a
    // pre-fader one hears the click.
    c.send(Command::SetTrackGain {
        track: 0,
        gain: 0.0,
    })
    .unwrap();
    for (send, pre) in [(5, true), (7, false)] {
        c.send(Command::SetTrackSend {
            track: 0,
            send,
            amount: 0.5,
        })
        .unwrap();
        c.send(Command::SetSendPre {
            track: 0,
            send,
            pre,
        })
        .unwrap();
    }
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 256);
    assert_eq!(hits(&l), [100]);
    // Pre-fader: before the pan too, so the return's own centre pan is all that applies.
    assert!(approx(l[100], 0.5 * g), "{}", l[100]);
    assert!(c.status().take_track_peak(RETURN_LANE + 5) > 0.0);
    assert_eq!(c.status().take_return_peak(7), 0.0, "post-fader: silent");
    // With the fader up, the post-fader send hears the faded, panned sound.
    c.send(Command::SetTrackGain {
        track: 0,
        gain: 1.0,
    })
    .unwrap();
    c.send(Command::SetSendPre {
        track: 0,
        send: 5,
        pre: false,
    })
    .unwrap();
    c.send(Command::Seek(0)).unwrap();
    run(&mut e, 64);
    let (l, _) = run(&mut e, 192);
    // Dry g, plus two post-fader sends of g * 0.5 each through a centred return.
    assert!(approx(l[36], g + 2.0 * 0.5 * g * g), "{}", l[36]);
    assert!(c.status().take_return_peak(7) > 0.0);
}

#[test]
fn returns_send_only_to_later_returns() {
    let (mut e, mut c) = small();
    let g = pan_gains(1.0, 0.0)[0];
    for r in 0..RETURNS {
        plain_return(&mut c, r);
    }
    click_on(&mut c, 0, 1, 100);
    c.send(Command::SetTrackGain {
        track: 0,
        gain: 0.0,
    })
    .unwrap();
    c.send(Command::SetTrackSend {
        track: 0,
        send: 2,
        amount: 1.0,
    })
    .unwrap();
    c.send(Command::SetSendPre {
        track: 0,
        send: 2,
        pre: true,
    })
    .unwrap();
    // C is silent itself but sends everything, before its fader, to F.
    c.send(Command::SetTrackGain {
        track: RETURN_LANE + 2,
        gain: 0.0,
    })
    .unwrap();
    for (from, to, refused) in [(2, 5, 0), (5, 2, 1), (5, 5, 2)] {
        c.send(Command::SetTrackSend {
            track: RETURN_LANE + from,
            send: to,
            amount: 1.0,
        })
        .unwrap();
        c.send(Command::SetSendPre {
            track: RETURN_LANE + from,
            send: to,
            pre: true,
        })
        .unwrap();
        run(&mut e, 1);
        assert_eq!(c.status().refused(), refused, "{from} -> {to}");
    }
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 256);
    assert_eq!(hits(&l), [100], "through C into F, and no further");
    assert!(approx(l[100], g), "{}", l[100]);
    assert_eq!(c.status().take_return_peak(2), 0.0);
    assert!(c.status().take_return_peak(5) > 0.0);
}

#[test]
fn soloing_a_return_keeps_its_tracks_feeding_it() {
    let (mut e, mut c) = small();
    let g = pan_gains(1.0, 0.0)[0];
    plain_return(&mut c, 0);
    plain_return(&mut c, 1);
    click_on(&mut c, 0, 1, 100);
    for send in [0, 1] {
        c.send(Command::SetTrackSend {
            track: 0,
            send,
            amount: 1.0,
        })
        .unwrap();
    }
    c.send(Command::SetTrackSolo {
        track: RETURN_LANE,
        solo: true,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 64);
    let (l, _) = run(&mut e, 64);
    // Only return A: the track's own sound and return B are silent, its send still goes.
    assert!(approx(l[36], g * g), "{}", l[36]);
    // Soloing a track leaves the returns playing (solo in place).
    c.send(Command::SetTrackSolo {
        track: RETURN_LANE,
        solo: false,
    })
    .unwrap();
    c.send(Command::SetTrackSolo {
        track: 0,
        solo: true,
    })
    .unwrap();
    c.send(Command::Seek(0)).unwrap();
    run(&mut e, 64);
    let (l, _) = run(&mut e, 64);
    assert!(approx(l[36], g + 2.0 * g * g), "{}", l[36]);
}

#[test]
fn an_old_song_still_hears_reverb_on_a_and_delay_on_b() {
    // The defaults: A is the reverb, B the delay, as the two fixed returns were.
    let (mut e, mut c) = small();
    impulse_on_track_0(&mut c);
    c.send(Command::SetTrackSend {
        track: 0,
        send: 1,
        amount: 1.0,
    })
    .unwrap();
    c.send(Command::SetTrackEffect {
        track: RETURN_LANE + 1,
        effect: effects::Effect::Delay(effects::DelayFxSettings {
            beats: 0.25,
            feedback: 0.0,
            ping_pong: false,
            tone: 20_000.0,
            ..effects::DelayFxSettings::send()
        }),
    })
    .unwrap();
    c.send(Command::SetTempo {
        bpm: 120.0,
        beats: 4,
        unit: 4,
        offset: 0,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 12_288);
    // Dry at 128, one echo a sixteenth (6000 frames) later.
    assert!(l[128] > 0.4);
    assert!(l[6128..6140].iter().any(|x| x.abs() > 0.05), "the echo");
    assert_eq!(c.status().take_return_peak(0), 0.0, "nothing went to A");
}

#[test]
fn a_returns_delay_has_dry_wet_and_its_automation_like_a_tracks() {
    // Track 0 sends a steady 0.5 to B before its (closed) fader; B's delay, the same device a
    // track has, is half wet: half the sound at once, and from a sixteenth (6000 frames) on half
    // the echo too. Automating its dry/wet to 0 leaves only the sound itself.
    let g = pan_gains(1.0, 0.0)[0];
    for automated in [false, true] {
        let (mut e, mut c) = small();
        let mut cmds = vec![
            Command::AddClip {
                track: 0,
                clip: Clip::whole(1, 0, constant(12_288, 0.5)),
            },
            Command::SetTrackGain {
                track: 0,
                gain: 0.0,
            },
            Command::SetTrackSend {
                track: 0,
                send: 1,
                amount: 1.0,
            },
            Command::SetSendPre {
                track: 0,
                send: 1,
                pre: true,
            },
            Command::SetTrackEffect {
                track: RETURN_LANE + 1,
                effect: effects::Effect::Delay(effects::DelayFxSettings {
                    beats: 0.25,
                    feedback: 0.0,
                    ping_pong: false,
                    tone: 20_000.0,
                    mix: 0.5,
                    ..effects::DelayFxSettings::send()
                }),
            },
            Command::SetTempo {
                bpm: 120.0,
                beats: 4,
                unit: 4,
                offset: 0,
            },
            Command::Play,
        ];
        if automated {
            cmds.push(Command::SetAutomation {
                track: RETURN_LANE + 1,
                param: Param::Device(params::DeviceParam::DelayMix),
                envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0)]))),
            });
        }
        for cmd in cmds {
            c.send(cmd).unwrap();
        }
        let (l, _) = run(&mut e, 12_288);
        let (before, after) = if automated { (1.0, 1.0) } else { (0.5, 1.0) };
        assert!(
            (l[3000] - 0.5 * before * g).abs() < 1e-3,
            "{automated}: {}",
            l[3000]
        );
        assert!(
            (l[9000] - 0.5 * after * g).abs() < 1e-2,
            "{automated}: {}",
            l[9000]
        );
    }
}

fn pdc_config() -> Config {
    Config {
        max_block: 64,
        tracks: 4,
        clips_per_track: 2,
        queue: 128,
        record_buffer: 1024,
        max_latency: 4096,
        returns: crate::RETURNS,
        voices: 16,
        workers: 0,
    }
}

#[test]
fn sends_from_a_delayed_group_reach_the_returns_with_the_dry_sound() {
    let (mut e, mut c) = new(pdc_config());
    let g = pan_gains(1.0, 0.0)[0];
    plain_return(&mut c, 0);
    // Track 0 is in group 3, which has a 200-frame plug-in; track 0 sends to A.
    click_on(&mut c, 0, 1, 100);
    c.send(Command::SetTrackOutput {
        track: 0,
        output: Some(3),
    })
    .unwrap();
    c.send(Command::SetPlugin {
        track: 3,
        slot: Slot::Insert(0),
        plugin: Some(Late::boxed(200)),
    })
    .unwrap();
    c.send(Command::SetTrackSend {
        track: 0,
        send: 0,
        amount: 1.0,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 1024);
    assert_eq!(c.status().latency(), 200);
    // The dry click (through the group) and the return's land together.
    assert_eq!(hits(&l), [300]);
    assert!(approx(l[300], 2.0 * g * g), "{}", l[300]);
}

#[test]
fn a_delayed_return_holds_the_song_back_to_meet_it_and_feeds_later_returns_in_time() {
    let (mut e, mut c) = new(pdc_config());
    let g = pan_gains(1.0, 0.0)[0];
    // A has a 100-frame plug-in and feeds B (before its fader); the track feeds both.
    c.send(Command::SetTrackChain {
        track: RETURN_LANE,
        chain: devices::Chain::new(&[devices::Device::Plugins]).unwrap(),
    })
    .unwrap();
    c.send(Command::SetPlugin {
        track: RETURN_LANE,
        slot: Slot::Insert(0),
        plugin: Some(Late::boxed(100)),
    })
    .unwrap();
    plain_return(&mut c, 1);
    click_on(&mut c, 0, 1, 100);
    for send in [0, 1] {
        c.send(Command::SetTrackSend {
            track: 0,
            send,
            amount: 1.0,
        })
        .unwrap();
    }
    c.send(Command::SetTrackSend {
        track: RETURN_LANE,
        send: 1,
        amount: 1.0,
    })
    .unwrap();
    c.send(Command::SetSendPre {
        track: RETURN_LANE,
        send: 1,
        pre: true,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 1024);
    assert_eq!(c.status().latency(), 100);
    // Dry g; A's g * g; B hears the track (g) and A's sound (g): 2g * g. All at once.
    assert_eq!(hits(&l), [200]);
    assert!(approx(l[200], g + 3.0 * g * g), "{}", l[200]);
}

/// A tone on track 1 ducked by a compressor keyed from a muted click on track 0 (before its
/// fader); with `late`, track 2 has a plug-in of that many frames. Track 1's output.
fn ducked(late: usize) -> Vec<f32> {
    let (mut e, mut c) = new(pdc_config());
    click_on(&mut c, 0, 1, 300);
    c.send(Command::SetTrackMute {
        track: 0,
        mute: true,
    })
    .unwrap();
    c.send(Command::AddClip {
        track: 1,
        clip: Clip::whole(2, 0, constant(4096, 0.25)),
    })
    .unwrap();
    c.send(Command::SetTrackComp {
        track: 1,
        comp: fx::CompSettings {
            on: true,
            threshold_db: -40.0,
            ratio: 20.0,
            attack_ms: 0.1,
            release_ms: 20.0,
            knee_db: 0.0,
            makeup_db: 0.0,
        },
    })
    .unwrap();
    c.send(Command::SetSidechain {
        track: 1,
        device: devices::Device::Comp,
        source: Some(0),
        pre: true,
    })
    .unwrap();
    if late > 0 {
        c.send(Command::SetPlugin {
            track: 2,
            slot: Slot::Insert(0),
            plugin: Some(Late::boxed(late)),
        })
        .unwrap();
    }
    c.send(Command::Play).unwrap();
    run(&mut e, 2048 + late).0[late..].to_vec()
}

#[test]
fn sidechain_keys_line_up_with_the_track_they_key_whatever_the_latency() {
    let on_time = ducked(0);
    let dip = on_time[300..400].iter().fold(1.0f32, |m, &x| m.min(x));
    assert!(dip < 0.5 * on_time[200], "the click ducks the tone: {dip}");
    // A latent plug-in elsewhere delays the whole song, the ducking with it, by exactly that.
    // (Past the first block, where the faders come up from silence.)
    let late = ducked(700);
    let worst = on_time[64..]
        .iter()
        .zip(&late[64..])
        .fold(0.0f32, |w, (a, b)| w.max((a - b).abs()));
    assert!(worst < 1e-6, "{worst}");
}

/// An insert whose latency can change while it plays, as a VST3 tells its host.
struct Shifty {
    d: dsp::Delay,
    frames: Arc<std::sync::atomic::AtomicU32>,
}

impl Plugin for Shifty {
    fn process(&mut self, _: &Transport, _: &[NoteEvent], left: &mut [f32], right: &mut [f32]) {
        self.d.set_now(self.frames.load(Ordering::Relaxed) as usize);
        self.d.process(left, right, true);
    }
    fn latency(&self) -> u32 {
        self.frames.load(Ordering::Relaxed)
    }
}

#[test]
fn a_latency_change_is_compensated_again() {
    let (mut e, mut c) = new(pdc_config());
    let frames = Arc::new(std::sync::atomic::AtomicU32::new(50));
    let mut d = dsp::Delay::new(4096);
    d.set(50);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Box::new(Shifty {
            d,
            frames: frames.clone(),
        })),
    })
    .unwrap();
    click_on(&mut c, 0, 1, 100);
    click_on(&mut c, 1, 2, 100);
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 512);
    assert_eq!(c.status().latency(), 50);
    assert_eq!(hits(&l), [150]);
    // The plug-in now adds 400 frames: until told, the tracks part; then they meet again.
    frames.store(400, Ordering::Relaxed);
    c.send(Command::LatencyChanged).unwrap();
    c.send(Command::Seek(0)).unwrap();
    let (l, _) = run(&mut e, 1024);
    assert_eq!(c.status().latency(), 400);
    assert_eq!(hits(&l), [500]);
}

#[test]
fn a_latency_change_between_sounds_hears_no_old_sound_again() {
    // Mid-play, while every track is silent, a plug-in's latency grows (a tempo-synced
    // look-ahead after a tempo change): the next click is heard once, aligned, and nothing from
    // before the silence comes back out of the longer delay.
    let (mut e, mut c) = new(pdc_config());
    let frames = Arc::new(std::sync::atomic::AtomicU32::new(50));
    let mut d = dsp::Delay::new(4096);
    d.set(50);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Box::new(Shifty {
            d,
            frames: frames.clone(),
        })),
    })
    .unwrap();
    click_on(&mut c, 0, 1, 100);
    click_on(&mut c, 1, 2, 100);
    click_on(&mut c, 0, 3, 3000);
    click_on(&mut c, 1, 4, 3000);
    c.send(Command::Play).unwrap();
    let mut l = Vec::new();
    for _ in 0..24 {
        l.extend(run(&mut e, 64).0);
    }
    frames.store(1200, Ordering::Relaxed);
    c.send(Command::LatencyChanged).unwrap();
    for _ in 0..48 {
        l.extend(run(&mut e, 64).0);
    }
    assert_eq!(c.status().latency(), 1200);
    assert_eq!(hits(&l), [150, 4200]);
}

#[test]
fn the_limiters_look_ahead_and_the_oversampled_saturator_are_compensated() {
    let (mut e, mut c) = new(pdc_config());
    click_on(&mut c, 0, 1, 100);
    click_on(&mut c, 1, 2, 100);
    c.send(Command::SetTrackEffect {
        track: 0,
        effect: effects::Effect::Limiter(master::LimiterSettings {
            on: true,
            ceiling_db: 0.0,
            ..Default::default()
        }),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 512);
    assert_eq!(c.status().latency(), master::LOOKAHEAD as u32);
    assert_eq!(hits(&l), [100 + master::LOOKAHEAD]);
    // The Saturator at 4x, all dry (the dry part waits for the filters): 37 frames more.
    c.send(Command::SetTrackSaturator {
        track: 0,
        saturator: devices::SaturatorSettings {
            on: true,
            mix: 0.0,
            oversample: 4,
            ..Default::default()
        },
    })
    .unwrap();
    c.send(Command::Seek(0)).unwrap();
    let (l, _) = run(&mut e, 512);
    let late = master::LOOKAHEAD + inserts::OVERSAMPLE_LATENCY[1];
    assert_eq!(c.status().latency(), late as u32);
    assert_eq!(hits(&l), [100 + late]);
}

// ---- MIDI controllers ----

/// The pitch of `x` by upward zero crossings, Hz.
fn crossing_hz(x: &[f32]) -> f32 {
    let n = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    n as f32 * SAMPLE_RATE as f32 / x.len() as f32
}

fn ctl(at: u64, kind: EventKind, number: u8, value: f32) -> Control {
    Control {
        at,
        kind,
        number,
        value,
    }
}

fn synth_track(c: &mut Controller) {
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine_synth()),
    })
    .unwrap();
}

#[test]
fn a_clips_bend_lane_bends_the_synth_and_a_seek_chases_it() {
    let (mut e, mut c) = small();
    synth_track(&mut c);
    let note = Note {
        start: 0,
        len: 96_000,
        pitch: 69,
        velocity: 1.0,
    };
    // Up a whole tone from half a second in.
    let notes = Notes::with_controls(vec![note], vec![ctl(24_000, EventKind::Bend, 0, 1.0)]);
    c.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 96_000,
            notes: Arc::new(notes),
        },
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 48_000);
    let before = crossing_hz(&l[2400..24_000]);
    let after = crossing_hz(&l[26_400..]);
    let up = 440.0 * 2f32.powf(2.0 / 12.0);
    assert!((before - 440.0).abs() < 4.0, "{before}");
    assert!((after - up).abs() < 4.0, "{after} for {up}");
    // Stopped: the bend goes back to rest. Played again from inside the clip, past the step:
    // the lane is chased, so the note sounds bent at once.
    c.send(Command::Stop).unwrap();
    run(&mut e, 4800);
    c.send(Command::Seek(40_000)).unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 24_000);
    // The note itself started before the seek, so it is not heard: only a lane is chased.
    assert!(l.iter().all(|x| x.abs() < 1e-6), "notes aren't chased");
    let s = e.tracks[0].inst.synth.controls();
    assert_eq!(s.bend, 1.0, "the bend chased");
}

#[test]
fn a_sustain_lane_holds_notes_past_their_end() {
    let (mut e, mut c) = small();
    synth_track(&mut c);
    let note = Note {
        start: 0,
        len: 4800,
        pitch: 69,
        velocity: 1.0,
    };
    let notes = Notes::with_controls(
        vec![note],
        vec![
            ctl(0, EventKind::Cc, 64, 1.0),
            ctl(24_000, EventKind::Cc, 64, 0.0),
        ],
    );
    c.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 48_000,
            notes: Arc::new(notes),
        },
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 48_000);
    assert!(
        l[12_000..23_900].iter().any(|x| x.abs() > 0.3),
        "held by the pedal after its end"
    );
    assert!(
        l[25_000..].iter().all(|x| x.abs() < 1e-3),
        "let go with the pedal"
    );
}

#[test]
fn live_controllers_bend_a_listening_track() {
    let (mut e, mut c) = small();
    synth_track(&mut c);
    c.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    c.send(Command::NoteOn {
        track: 0,
        pitch: 69,
        velocity: 1.0,
    })
    .unwrap();
    c.send(Command::Control {
        track: 0,
        kind: EventKind::Bend,
        number: 0,
        value: -1.0,
    })
    .unwrap();
    let (l, _) = run(&mut e, 24_000);
    let down = 440.0 * 2f32.powf(-2.0 / 12.0);
    let hz = crossing_hz(&l[2400..]);
    assert!((hz - down).abs() < 4.0, "{hz} for {down}");
    // Not listening: a bend is not heard, but the pedal coming up always is.
    c.send(Command::SetTrackArm {
        track: 0,
        arm: false,
    })
    .unwrap();
    c.send(Command::Control {
        track: 0,
        kind: EventKind::Cc,
        number: 64,
        value: 1.0,
    })
    .unwrap();
    c.send(Command::Control {
        track: 0,
        kind: EventKind::Bend,
        number: 0,
        value: 0.0,
    })
    .unwrap();
    run(&mut e, 64);
    let s = *e.tracks[0].inst.synth.controls();
    assert_eq!(s.bend, -1.0, "unheard");
    assert!(!s.sustain, "the pedal going down is not heard either");
    // An audio track refuses controllers.
    c.send(Command::Control {
        track: 1,
        kind: EventKind::Cc,
        number: 1,
        value: 1.0,
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 1);
}

#[test]
fn a_player_hears_a_clips_controllers_in_time_order_with_its_notes() {
    let (mut e, mut c) = small();
    synth_track(&mut c);
    let (p, heard, _) = probe(0.0);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Instrument,
        plugin: Some(p),
    })
    .unwrap();
    let note = Note {
        start: 100,
        len: 50,
        pitch: 60,
        velocity: 1.0,
    };
    let notes = Notes::with_controls(
        vec![note],
        vec![
            ctl(100, EventKind::Cc, 1, 0.5),
            ctl(10, EventKind::Bend, 0, -0.25),
            ctl(120, EventKind::Pressure, 0, 2.0),
            // Not controllers: dropped.
            ctl(0, EventKind::Note, 1, 1.0),
            ctl(0, EventKind::Cc, 200, 1.0),
        ],
    );
    c.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 1,
            start: 1000,
            len: 1000,
            notes: Arc::new(notes),
        },
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 2048);
    let got: Vec<(u64, EventKind, u8, f32)> = heard
        .lock()
        .unwrap()
        .iter()
        .map(|(t, e)| (*t, e.kind, e.pitch, e.velocity))
        .collect();
    assert_eq!(
        got,
        vec![
            (1010, EventKind::Bend, 0, -0.25),
            (1100, EventKind::Cc, 1, 0.5), // before the note-on on the same frame
            (1100, EventKind::Note, 60, 1.0),
            (1120, EventKind::Pressure, 0, 1.0), // clamped
            (1150, EventKind::Note, 60, 1.0),
        ]
    );
}

/// Where each click of the metronome starts (its first frame is silent: a sine from zero).
fn click_starts(l: &[f32]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut quiet = 1000;
    for (i, x) in l.iter().enumerate() {
        if x.abs() > 1e-6 {
            if quiet >= 1000 {
                out.push(i - 1);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    out
}

fn metronome_with_latency(frames: u32) -> Vec<usize> {
    let (mut e, mut c) = new(pdc_config());
    // 960 bpm: a beat every 3000 frames.
    c.send(Command::SetTempo {
        bpm: 960.0,
        beats: 4,
        unit: 4,
        offset: 0,
    })
    .unwrap();
    if frames > 0 {
        let mut d = dsp::Delay::new(4096);
        d.set(frames as usize);
        c.send(Command::SetPlugin {
            track: 0,
            slot: Slot::Insert(0),
            plugin: Some(Box::new(Shifty {
                d,
                frames: Arc::new(std::sync::atomic::AtomicU32::new(frames)),
            })),
        })
        .unwrap();
    }
    c.send(Command::SetMetronome(true)).unwrap();
    c.send(Command::Play).unwrap();
    let (l, _) = run(&mut e, 7000);
    assert_eq!(c.status().latency(), frames);
    click_starts(&l)
}

#[test]
fn the_metronome_is_as_late_as_the_compensated_song() {
    assert_eq!(metronome_with_latency(0), [0, 3000, 6000]);
    // The song comes out 400 frames late (a clip on beat two is heard at 3400): so do the
    // clicks.
    assert_eq!(metronome_with_latency(400), [400, 3400, 6400]);
}

fn chased_and_stepped(notes_in_block: u64, lanes: u8) -> Vec<f32> {
    let (mut e, mut c) = new(Config {
        max_block: 4096,
        ..small_config()
    });
    synth_track(&mut c);
    let notes: Vec<Note> = (0..notes_in_block)
        .map(|k| Note {
            start: 1000 + k,
            len: 1,
            pitch: 40 + (k % 40) as u8,
            velocity: 0.5,
        })
        .collect();
    // Each lane: a step at 0 and the step that replaces it exactly where the playhead lands.
    let mut controls = Vec::new();
    for n in 0..lanes {
        controls.push(ctl(0, EventKind::Cc, 20 + n, 0.25));
        controls.push(ctl(1000, EventKind::Cc, 20 + n, 0.75));
    }
    controls.push(ctl(0, EventKind::Cc, 1, 0.25));
    controls.push(ctl(1000, EventKind::Cc, 1, 0.75));
    c.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 48_000,
            notes: Arc::new(Notes::with_controls(notes, controls)),
        },
    })
    .unwrap();
    c.send(Command::Seek(1000)).unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 1024);
    vec![e.tracks[0].inst.synth.controls().modulation]
}

#[test]
fn a_step_on_the_frame_a_jump_lands_on_wins_over_the_chased_value() {
    // A seek onto a lane's step: the lane is chased (its value before) and the step itself
    // follows on the same frame, so the step must win, however busy the block is (here 112
    // notes in it: the sort used to swap equal frames once a block held a couple of hundred
    // events).
    for notes in [0, 3, 112, 196, 300] {
        assert_eq!(chased_and_stepped(notes, 1), [0.75], "{notes} notes");
    }
}

#[test]
fn the_loop_coming_round_lets_the_sustain_pedal_up() {
    let (mut e, mut c) = small();
    synth_track(&mut c);
    // A note at 100, the pedal pressed at 500: the loop is 0..1000.
    let note = Note {
        start: 100,
        len: 50,
        pitch: 69,
        velocity: 1.0,
    };
    let notes = Notes::with_controls(vec![note], vec![ctl(500, EventKind::Cc, 64, 1.0)]);
    c.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 48_000,
            notes: Arc::new(notes),
        },
    })
    .unwrap();
    c.send(Command::SetLoop(Some((0, 1000)))).unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 900);
    assert!(
        e.tracks[0].inst.synth.controls().sustain,
        "pressed in the first pass"
    );
    // Round again: before 500 the pedal is up, so the note at 100 ends on time.
    run(&mut e, 400);
    assert!(
        !e.tracks[0].inst.synth.controls().sustain,
        "up after the loop came round"
    );
}

type EarNotes = Arc<std::sync::Mutex<Vec<(u64, bool, u8)>>>;

/// An instrument for tests that writes down each note it is given: (timeline frame, on, pitch).
struct Ear(EarNotes);

impl Plugin for Ear {
    fn process(&mut self, t: &Transport, events: &[NoteEvent], _: &mut [f32], _: &mut [f32]) {
        let mut h = self.0.lock().unwrap();
        for e in events.iter().filter(|e| e.is_note()) {
            h.push((t.position + e.at as u64, e.on, e.pitch));
        }
    }
}

fn arp_settings() -> midifx::MidiFxSettings {
    let mut s = midifx::MidiFxSettings::default().with_order(&[midifx::Kind::Arp]);
    s.arp.on = true;
    s.arp.rate = 0.25;
    s
}

#[test]
fn an_arpeggiator_plays_a_clips_chord_at_its_rate() {
    let (mut e, mut c) = small();
    let heard: EarNotes = Default::default();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(synth::SynthSettings::default()),
    })
    .unwrap();
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Instrument,
        plugin: Some(Box::new(Ear(heard.clone()))),
    })
    .unwrap();
    // A chord held for a bar at 120 bpm (a sixteenth is 6000 frames).
    let chord = [60, 64, 67].map(|pitch| Note {
        start: 0,
        len: 96_000,
        pitch,
        velocity: 0.8,
    });
    c.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 96_000,
            notes: Arc::new(Notes::new(chord.to_vec())),
        },
    })
    .unwrap();
    c.send(Command::SetMidiFx {
        track: 0,
        settings: arp_settings(),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    for _ in 0..(48_000 / 64) {
        run(&mut e, 64);
    }
    let ons: Vec<_> = heard
        .lock()
        .unwrap()
        .iter()
        .filter(|h| h.1)
        .map(|h| (h.0, h.2))
        .collect();
    assert_eq!(
        &ons[..4],
        &[(0, 60), (6000, 64), (12_000, 67), (18_000, 60)],
        "{ons:?}"
    );
    assert_eq!(ons.len(), 8, "a sixteenth each for half a second");
    // Stopped, with the track armed, a key played live arpeggiates at once.
    c.send(Command::Stop).unwrap();
    c.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    run(&mut e, 64);
    heard.lock().unwrap().clear();
    c.send(Command::NoteOn {
        track: 0,
        pitch: 50,
        velocity: 0.8,
    })
    .unwrap();
    for _ in 0..(13_000 / 64) {
        run(&mut e, 64);
    }
    let live: Vec<_> = heard
        .lock()
        .unwrap()
        .iter()
        .filter(|h| h.1)
        .map(|h| h.2)
        .collect();
    assert_eq!(live, [50, 50, 50], "now, and a sixteenth and two later");
}

// ---- Stems (taps) and clip shapes ----

#[test]
fn stems_in_one_pass_add_up_to_the_master() {
    let (mut e, mut c) = small();
    // Track 1 and 2 into group 0; track 3 to the master and to return A (its reverb).
    clip_on(&mut c, 1, 0.5);
    clip_on(&mut c, 2, 0.25);
    clip_on(&mut c, 3, 0.125);
    route(&mut c, 1, Some(0));
    route(&mut c, 2, Some(0));
    c.send(Command::SetTrackGain {
        track: 2,
        gain: 0.5,
    })
    .unwrap();
    c.send(Command::SetTrackSend {
        track: 3,
        send: 0,
        amount: 0.7,
    })
    .unwrap();
    // Taps on the group, its tracks, track 3 and return A.
    let lanes = [0, 1, 2, 3, RETURN_LANE];
    c.send(Command::SetTaps(Some(Box::new(Taps::new(&lanes, 64)))))
        .unwrap();
    c.send(Command::Play).unwrap();
    let mut worst = 0.0f32;
    let mut heard = [0.0f32; 5];
    for block in 0..40 {
        let (l, r) = run(&mut e, 64);
        let taps = e.taps.as_deref().unwrap();
        for i in 0..64 {
            if block == 0 {
                break; // the master's fader ramps up from silence over the first block
            }
            // What reaches the master: the group, track 3 and the return.
            let sum_l = taps.channel(0, 0)[i] + taps.channel(3, 0)[i] + taps.channel(4, 0)[i];
            let sum_r = taps.channel(0, 1)[i] + taps.channel(3, 1)[i] + taps.channel(4, 1)[i];
            worst = worst.max((sum_l - l[i]).abs()).max((sum_r - r[i]).abs());
            for (k, h) in heard.iter_mut().enumerate() {
                *h = h.max(taps.channel(k, 0)[i].abs());
            }
        }
    }
    assert!(worst < 1e-5, "stems differ from the master by {worst}");
    assert!(
        heard.iter().all(|&h| h > 0.0),
        "every stem sounded: {heard:?}"
    );
    // Track 2 is at half gain: its stem is half of what its clip alone would give.
    let g = pan_gains(1.0, 0.0)[0];
    let t2 = e.taps.as_deref().unwrap().channel(2, 0)[10];
    assert!(approx(t2, 0.25 * 0.5 * g), "{t2}");
    // Off again: the taps go back to be freed.
    c.send(Command::SetTaps(None)).unwrap();
    run(&mut e, 64);
    assert!(e.taps.is_none());
}

#[test]
fn a_clip_follows_its_gain_and_pan_envelopes_and_loops_them_in_the_session() {
    let (mut e, mut c) = small();
    c.send(Command::SetTrackPan {
        track: 0,
        pan: -1.0,
    })
    .unwrap();
    let mut clip = Clip::whole(1, 64, constant(1000, 1.0));
    // Down from 1 to 0 over the first 100 frames, then 0.5 on.
    clip.shape = ClipShape::make(false, false, vec![(0, 1.0), (100, 0.0), (101, 0.5)], vec![]);
    c.send(Command::AddClip { track: 0, clip }).unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 64); // the faders ramp up from silence over the first block
    let (l, _) = run(&mut e, 200);
    assert!(approx(l[0], 1.0), "{}", l[0]);
    assert!(approx(l[50], 0.5), "{}", l[50]);
    assert!(approx(l[100], 0.0), "{}", l[100]);
    assert!(approx(l[150], 0.5), "{}", l[150]);
}

#[test]
fn a_crossfade_keeps_the_power_with_equal_power_fades() {
    // Two clips of noise-free constants crossfading over 100 frames: equal-power fades sum to
    // a gain of sin + cos, whose square adds to one.
    let (mut e, mut c) = small();
    c.send(Command::SetTrackPan {
        track: 0,
        pan: -1.0,
    })
    .unwrap();
    let mut a = Clip::whole(1, 64, constant(200, 1.0));
    a.fade_out = 100;
    a.shape = ClipShape::make(false, true, vec![], vec![]);
    let mut b = Clip::whole(2, 164, constant(200, 1.0));
    b.fade_in = 100;
    b.shape = ClipShape::make(true, false, vec![], vec![]);
    c.send(Command::AddClip { track: 0, clip: a }).unwrap();
    c.send(Command::AddClip { track: 0, clip: b }).unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 64);
    let (l, _) = run(&mut e, 300);
    for (i, &got) in l.iter().enumerate().take(200).skip(100) {
        let x = (i - 100) as f32 / 100.0;
        let want = (x * std::f32::consts::FRAC_PI_2).sin()
            + ((1.0 - x) * std::f32::consts::FRAC_PI_2).sin();
        assert!((got - want).abs() < 1e-3, "{i}: {got} vs {want}");
    }
}

#[test]
fn commands_stay_small_in_the_queue() {
    // Every slot of the command queue is as big as the biggest command, and every command is
    // copied in and out of it: big settings travel boxed (and the box comes back to be freed).
    assert!(
        std::mem::size_of::<Command>() <= 160,
        "a command is {} bytes",
        std::mem::size_of::<Command>()
    );
}

mod plugbuses;
mod routing;

/// M25: plug-ins that can run together ([`Plugin::process_run`]) are handed their runs, empty
/// slots between them skipped and any other plug-in ending a run; the sound is what one after
/// another makes, and a run that declines goes one by one.
#[test]
fn inserts_next_to_each_other_run_together() {
    use std::sync::atomic::AtomicUsize;
    struct Scale {
        by: f32,
        joins: bool,
        decline: bool,
        runs: Arc<AtomicUsize>,
    }
    impl Plugin for Scale {
        fn process(&mut self, _: &Transport, _: &[NoteEvent], l: &mut [f32], r: &mut [f32]) {
            l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= self.by);
        }
        fn run_member(&mut self) -> Option<&mut dyn std::any::Any> {
            self.joins.then_some(self as &mut dyn std::any::Any)
        }
        fn process_run(
            &mut self,
            rest: &mut [Option<&mut (dyn Plugin + 'static)>],
            t: &Transport,
            l: &mut [f32],
            r: &mut [f32],
        ) -> bool {
            if self.decline {
                return false;
            }
            self.runs.fetch_add(rest.len(), Ordering::Relaxed);
            self.process(t, &[], l, r);
            for p in rest.iter_mut().flatten() {
                let s = p.run_member().unwrap().downcast_mut::<Scale>().unwrap();
                l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= s.by);
            }
            true
        }
    }
    let runs = Arc::new(AtomicUsize::new(0));
    let scale = |by: f32, joins: bool, decline: bool| -> Option<Box<dyn Plugin>> {
        Some(Box::new(Scale {
            by,
            joins,
            decline,
            runs: runs.clone(),
        }))
    };
    let t = Transport::steady(true, 0, 120.0, 4, 0);
    // 2 and 3 together (the empty slot between doesn't count), then 5 alone.
    let mut inserts: [Option<Box<dyn Plugin>>; INSERTS] = [
        scale(2.0, true, false),
        None,
        scale(3.0, true, false),
        scale(5.0, false, false),
    ];
    let (mut l, mut r) = (vec![1.0f32; 8], vec![-1.0f32; 8]);
    let row: Vec<AtomicU64> = (0..64).map(|_| AtomicU64::new(0)).collect();
    run_inserts(&mut inserts, &[0, 1, 2, 3], &t, &mut l, &mut r, Some(&row));
    assert_eq!((l[0], r[7]), (30.0, -30.0));
    assert_eq!(runs.load(Ordering::Relaxed), 1, "one run of two");
    // In another order (a free chain's), the plain one between: no run.
    let (mut l, mut r) = (vec![1.0f32; 8], vec![-1.0f32; 8]);
    run_inserts(&mut inserts, &[0, 3, 2], &t, &mut l, &mut r, None);
    assert_eq!(l[0], 30.0);
    assert_eq!(runs.load(Ordering::Relaxed), 1);
    // A run that declines goes one by one.
    inserts[0] = scale(7.0, true, true);
    let (mut l, mut r) = (vec![1.0f32; 8], vec![-1.0f32; 8]);
    run_inserts(&mut inserts, &[0, 1, 2, 3], &t, &mut l, &mut r, None);
    assert_eq!((l[0], r[0]), (105.0, -105.0));
    assert_eq!(runs.load(Ordering::Relaxed), 1);
}

/// M25 referee: the control side's per-lane bookkeeping follows a renumbering
/// ([`Controller::relane`]): insert buffers handed over, rack chains' and registered
/// instruments made (by track and by chain lane), devices' buffers made for; returns stay. A
/// renumbering that isn't one, or names lanes past the engine's tracks, sends nothing.
#[test]
fn the_controller_renumbers_its_own_bookkeeping() {
    let (mut e, mut ctl) = small();
    let ret = ctl.tracks; // return 0's index on this side
    ctl.fx_memory = vec![1, 2, 3, 0, 9];
    ctl.chain_made.insert(racks::chain_lane(0, 3));
    ctl.units_made.insert((1, 4));
    ctl.units_made.insert((racks::chain_lane(2, 1), 7));
    ctl.unit_renewals.insert((2, 4), 11);
    ctl.renewals.insert((0, 5), (3, 12));
    ctl.renewals.insert((ret, 5), (3, 13));
    assert!(!ctl.relane(&[0, 0, 1]).unwrap());
    assert!(
        !ctl.relane(&[1, 2, 3, 4, 0]).unwrap(),
        "past the engine's tracks"
    );
    assert!(ctl.relane(&[2, 0, 1]).unwrap());
    assert_eq!(ctl.fx_memory, vec![2, 3, 1, 0, 9]);
    assert!(ctl.chain_made.contains(&racks::chain_lane(2, 3)));
    assert_eq!(ctl.chain_made.len(), 1);
    assert!(ctl.units_made.contains(&(0, 4)));
    assert!(ctl.units_made.contains(&(racks::chain_lane(1, 1), 7)));
    assert_eq!(ctl.unit_renewals.get(&(1, 4)), Some(&11));
    assert_eq!(ctl.renewals.get(&(2, 5)), Some(&(3, 12)));
    assert_eq!(ctl.renewals.get(&(ret, 5)), Some(&(3, 13)));
    // The engine's side: track 0's gain is on lane 2 now, and comes back with the garbage.
    let (mut e2, mut ctl2) = small();
    ctl2.send(Command::SetTrackGain {
        track: 0,
        gain: 0.25,
    })
    .unwrap();
    assert!(ctl2.relane(&[2, 0, 1]).unwrap());
    run(&mut e2, 64);
    assert_eq!(e2.tracks[2].gain, 0.25);
    assert_eq!(e2.tracks[0].gain, 1.0);
    run(&mut e, 64);
}
