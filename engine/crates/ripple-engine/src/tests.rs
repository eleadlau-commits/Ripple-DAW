use super::*;

fn small() -> (Engine, Controller) {
    new(Config {
        max_block: 64,
        tracks: 4,
        clips_per_track: 4,
        queue: 64,
    })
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
