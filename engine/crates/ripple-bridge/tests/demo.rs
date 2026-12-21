//! The demo song on the native bridge: it opens, plays and is heard, on the simulated
//! interface and on an engine run by hand; and it renders.

mod common;
use common::*;
use ripple_bridge::{EngineBridge, NativeBridge, RenderRequest};

#[test]
fn the_demo_plays_on_the_simulated_interface() {
    let _one = ripple_native::sim::exclusive();
    let song = demo();
    let options = ripple_native::sim::Options {
        capture: 48_000 * 4,
        ..ripple_native::sim::Options::at(256)
    };
    let mut b = NativeBridge::simulated(config(), options);
    b.open_song(&song);
    assert!(
        b.skipped().is_empty(),
        "the demo is played whole: {:?}",
        b.skipped()
    );
    let setup = b.audio_setup().expect("the interface runs");
    assert_eq!(setup.buffer, 256);
    b.play();
    let started = b.sim_frames();
    let mut moved = 0.0;
    while b.sim_frames() < started + 48_000 * 3 / 2 {
        b.poll();
        moved = b.transport().position;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let t = b.transport();
    assert!(t.playing, "it plays");
    assert!(moved > 48_000.0, "the playhead moves: {moved}");
    let meters = b.meters();
    assert!(
        meters.master[0] > 0.01,
        "the master meter shows sound: {:?}",
        meters.master
    );
    assert!(
        meters.tracks[0] > 0.01,
        "the kick's track meter: {:?}",
        &meters.tracks[..3]
    );
    let out = b.stop_sim().expect("what it played");
    let played = &out.left[started as usize..];
    assert!(rms(played) > 0.01, "sound comes out: rms {}", rms(played));
}

#[test]
fn the_demo_plays_on_an_engine_run_by_hand() {
    let song = demo();
    let mut b = manual();
    b.open_song(&song);
    b.process(256);
    assert_eq!(b.transport().position, 0.0);
    b.play();
    // The kick from 0 s, the bass from 2 s, the pad from 4 s (each 4 s long).
    let out = b.process(48_000 * 5);
    let t = b.transport();
    assert!(t.playing);
    assert!(
        (t.position - 48_000.0 * 5.0).abs() < 512.0,
        "the playhead: {}",
        t.position
    );
    for (from, to) in [(0, 2), (2, 4), (4, 5)] {
        let s = &out.left[from * 48_000..to * 48_000];
        assert!(rms(s) > 0.01, "sound from {from} s to {to} s: {}", rms(s));
    }
    // Muting the kick's track by a live change takes it away at once; ending the change
    // brings back what the song says.
    b.stop();
    b.locate(0);
    b.play();
    assert!(b.live(&ripple_bridge::LiveTarget::Gain(0), 0.0));
    let quiet = b.process(48_000);
    // (After the fader's short glide down.)
    let q = &quiet.left[4800..];
    assert!(rms(q) < 1e-4, "the kick's fader down live: {}", rms(q));
    b.end_live(&song, &ripple_bridge::LiveTarget::Gain(0));
    let back = b.process(24_000);
    assert!(rms(&back.left) > 0.01, "the song's fader back");
}

#[test]
fn the_demo_renders() {
    let song = demo();
    let mut b = manual();
    b.open_song(&song);
    let r = b
        .render(
            &song,
            &RenderRequest {
                start: 0,
                frames: 48_000 * 6,
            },
        )
        .expect("it renders");
    assert_eq!(r.audio.frames(), 48_000 * 6);
    assert!(rms(&r.audio.left[..48_000]) > 0.01);
    assert!(rms(&r.audio.left[4 * 48_000..]) > 0.01);
    let wav = r.wav();
    assert_eq!(&wav[0..4], b"RIFF");
    let back = ripple_bridge::media::decode_wav(&wav).unwrap();
    assert_eq!(back.frames(), r.audio.frames());
    assert_eq!(back.left[48_000], r.audio.left[48_000]);
    // The same as the live engine plays it.
    let live = play_from_start(&mut b, 48_000 * 6);
    let (a, b) = (rms(&live.left), rms(&r.audio.left));
    assert!(
        (a - b).abs() < 0.02 * a,
        "the render is what plays live: {a} and {b}"
    );
}

#[test]
fn stop_all_sound_stops_and_silences() {
    let song = demo();
    let mut b = manual();
    b.open_song(&song);
    b.play();
    let out = b.process(48_000 * 5);
    assert!(rms(&out.left[48_000 * 4..]) > 0.01, "it plays");
    b.stop_all_sound();
    let after = b.process(48_000);
    assert!(!b.transport().playing, "the transport stopped");
    // Notes released and the effects made afresh: past the instruments' short release,
    // nothing rings on.
    let tail = rms(&after.left[24_000..]);
    assert!(tail < 1e-4, "still sounding after stop all sound: {tail}");
    // The song plays again afterwards.
    b.locate(0);
    b.play();
    let again = b.process(48_000 * 5);
    assert!(rms(&again.left[48_000 * 4..]) > 0.01, "it plays again");
}
