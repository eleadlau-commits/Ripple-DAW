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
    // The output's spectrum (the device faces' backdrop): every band, some of them loud.
    let bands = b.spectrum().expect("the native engine analyses its output");
    assert_eq!(bands.len(), ripple_bridge::SPECTRUM_BANDS);
    assert!(
        bands.iter().any(|v| *v > -60.0),
        "the song is in the spectrum: {bands:?}"
    );
    assert_eq!(b.device_spectrum("no-such-device"), None);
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
fn a_device_moved_live_is_heard_and_let_go_of() {
    use ripple_bridge::LiveTarget;
    let mut song = demo();
    ripple_bridge::registry::install();
    // A gain stage on the master: Utility.
    let cmd = ripple_song::json::parse(r#"{"cmd":"insertDevice","lane":65535,"kind":"utility"}"#);
    song.apply(&cmd.unwrap()).unwrap();
    let on = r#"{"cmd":"setDevice","lane":65535,"id":"utility","changes":{"on":true}}"#;
    song.apply(&ripple_song::json::parse(on).unwrap()).unwrap();
    let mut b = manual();
    b.open_song(&song);
    let quiet = LiveTarget::Device {
        lane: ripple_bridge::sync::MASTER_TRACK,
        device: "utility".into(),
        field: "gain".into(),
    };
    let a = play_from_start(&mut b, 48_000 * 3);
    assert!(
        b.live(&quiet, -60.0),
        "the device's chain went with it moved"
    );
    let muted = play_from_start(&mut b, 48_000 * 3);
    assert!(
        rms(&muted.left) < rms(&a.left),
        "the song is heard no more: {} {}",
        rms(&muted.left),
        rms(&a.left)
    );
    assert!(!b.live(
        &LiveTarget::Device {
            lane: 2,
            device: "nothing".into(),
            field: "gain".into()
        },
        1.0
    ));
    // Let go of: the song's own setting again, as a fresh open has it.
    b.end_live(&song, &quiet);
    let mut fresh = manual();
    fresh.open_song(&song);
    assert_eq!(b.sync_state().memory(), fresh.sync_state().memory());
    let again = play_from_start(&mut b, 48_000 * 3);
    assert_eq!(
        first_difference(&again, &play_from_start(&mut fresh, 48_000 * 3)),
        None
    );
}

/// The FLAC port writes what the page's encoder (flac.js) writes for the same samples: the
/// demo rendered, rounded without dither to 16 and 24 bits (node runs flac.js; skipped
/// without node).
#[test]
fn flac_is_the_pages() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("no node: skipped");
        return;
    }
    let song = demo();
    let mut b = manual();
    b.open_song(&song);
    let r = b
        .render(
            &song,
            &RenderRequest {
                start: 0,
                frames: 48_000 * 3 + 1234,
            },
        )
        .unwrap();
    let dir = std::env::temp_dir().join(format!("ripple-flac-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for bits in [16, 24] {
        let mut d = ripple_bridge::encode::Dither::new(false);
        let l = ripple_bridge::encode::quantise(&r.audio.left, bits, &mut d);
        let rr = ripple_bridge::encode::quantise(&r.audio.right, bits, &mut d);
        let mut raw = (l.len() as u32).to_le_bytes().to_vec();
        for x in l.iter().chain(&rr) {
            raw.extend_from_slice(&x.to_le_bytes());
        }
        let (inp, out) = (dir.join("in.bin"), dir.join("out.flac"));
        std::fs::write(&inp, raw).unwrap();
        let ok = std::process::Command::new("node")
            .arg(format!("{root}/scripts/flac-of.mjs"))
            .args([&inp, &out])
            .arg(bits.to_string())
            .status()
            .unwrap();
        assert!(ok.success());
        let page = std::fs::read(&out).unwrap();
        let ours = ripple_bridge::encode::flac(&l, &rr, bits);
        assert_eq!(ours.len(), page.len(), "{bits} bit");
        assert!(ours == page, "{bits} bit: the same bytes");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Session view: a MIDI slot synced into the engine's table, launched on the first beat,
/// plays its notes as the same notes in an arrangement clip do.
#[test]
fn a_launched_slot_plays_as_its_notes_in_the_arrangement() {
    use ripple_song::json::parse;
    let notes =
        r#"[{"p":60,"t":0,"d":1,"v":100},{"p":64,"t":1,"d":1,"v":90},{"p":67,"t":2,"d":2,"v":80}]"#;
    // A MIDI track of its own (lane 0, moved down), in the session and in the arrangement.
    let base = || {
        let mut s = demo();
        let cmd = parse(r#"{"cmd":"insertTrack","lane":0,"midi":true}"#).unwrap();
        s.apply(&cmd).unwrap();
        for id in ["i-m-kick", "i-m-bass", "i-m-pad", "i-m-idea"] {
            let _ = s.apply(&parse(&format!(r#"{{"cmd":"removeClip","id":"{id}"}}"#)).unwrap());
        }
        s
    };
    let mut slot = base();
    let cmd = format!(
        r#"{{"cmd":"setSlot","lane":0,"scene":"scene-1","slot":{{"kind":"midi","notes":{notes},"loop":4}}}}"#
    );
    slot.apply(&parse(&cmd).unwrap()).unwrap();
    assert_eq!(ripple_bridge::SongSync::scene_rows(&slot)[0], "scene-1");
    let mut b = manual();
    b.open_song(&slot);
    assert!(b.skipped().is_empty(), "{:?}", b.skipped());
    b.process(256);
    b.locate(0);
    b.launch_slot(0, 0, 0);
    b.play();
    let launched = b.process(48_000 * 2);
    assert!(rms(&launched.left) > 1e-3, "the slot is heard");

    let mut arr = base();
    let cmd = format!(r#"{{"cmd":"addMidiClip","lane":0,"at":0,"len":2,"notes":{notes}}}"#);
    arr.apply(&parse(&cmd).unwrap()).unwrap();
    let mut a = manual();
    a.open_song(&arr);
    a.process(256);
    a.locate(0);
    a.play();
    let played = a.process(48_000 * 2);
    assert!(rms(&played.left) > 1e-3);
    assert_eq!(first_difference(&launched, &played), None);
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

/// A take recorded while the UI asks for takes every frame comes back whole once recording
/// ends (the bridge ends it with `Backend::finish_takes`), not cut into pieces.
#[test]
fn a_take_asked_for_every_frame_comes_back_whole() {
    use ripple_bridge::TrackInput;
    let _one = ripple_native::sim::exclusive();
    let tone: Vec<f32> = (0..48_000 * 10)
        .map(|i| 0.25 * (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin())
        .collect();
    let options = ripple_native::sim::Options::at(256);
    let mut b = NativeBridge::simulated_with_inputs(config(), options, vec![tone]);
    b.arm(
        1,
        Some(TrackInput {
            channel: 0,
            stereo: false,
        }),
    );
    b.record(true);
    b.play();
    let started = b.sim_frames();
    let mut early = 0;
    while b.sim_frames() < started + 48_000 {
        b.poll();
        early += b.take_recordings().len();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(early, 0, "no takes handed out while recording");
    b.record(false);
    let takes = b.take_recordings();
    b.stop();
    assert_eq!(takes.len(), 1, "one take");
    let t = &takes[0];
    assert_eq!(t.lane, 1);
    assert!(
        t.audio.left.len() >= 48_000 * 9 / 10,
        "the whole take: {} frames",
        t.audio.left.len()
    );
    assert!(rms(&t.audio.left) > 0.05, "with the input's sound");
    assert!(b.take_recordings().is_empty(), "handed out once");
    b.stop_sim();
}

#[test]
fn a_preview_is_heard_on_the_cue_bus_and_stops() {
    let mut b = NativeBridge::manual();
    b.open_song(&demo());
    // A second of a 440 Hz tone, the song stopped: only the preview sounds.
    let tone: Vec<f32> = (0..48_000)
        .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
        .collect();
    b.preview(
        Some(ripple_bridge::Audio {
            left: tone.clone(),
            right: tone,
        }),
        1.0,
    );
    let out = b.process(4_800);
    let peak = out.left.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.2, "the preview is heard: {peak}");
    b.preview(None, 0.0);
    let _fade = b.process(1_024);
    let out = b.process(4_800);
    let peak = out.left.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak < 1e-4, "and stops: {peak}");
}

#[test]
fn a_track_renders_at_unity_as_a_freeze_hears_it() {
    let mut song = demo();
    // Its fader, pan and mute stay out of a freeze's render; the others' solo too.
    for c in [
        r#"{"cmd":"setTrack","lane":0,"changes":{"gain":0.2,"pan":-1,"mute":true}}"#,
        r#"{"cmd":"setTrack","lane":1,"changes":{"solo":true}}"#,
    ] {
        song.apply(&ripple_song::json::parse(c).unwrap()).unwrap();
    }
    let mut b = NativeBridge::manual_with(config());
    b.open_song(&song);
    let req = RenderRequest {
        start: 0,
        frames: 48_000 * 2,
    };
    let kick = b.render_track(&song, &req, 0).expect("it renders");
    assert_eq!(kick.audio.frames(), 48_000 * 2);
    let (l, r) = (rms(&kick.audio.left), rms(&kick.audio.right));
    assert!(
        l > 0.01 && (l - r).abs() < 1e-3 * l,
        "centred and heard: {l} {r}"
    );
    // An empty track renders silence.
    let none = b.render_track(&song, &req, 6).expect("it renders");
    assert!(rms(&none.audio.left) == 0.0);
    // Unmuted at full level: louder than the track's own fader would let it be.
    let mut plain = demo();
    plain
        .apply(
            &ripple_song::json::parse(r#"{"cmd":"setTrack","lane":0,"changes":{"gain":1}}"#)
                .unwrap(),
        )
        .unwrap();
    let same = b.render_track(&plain, &req, 0).expect("it renders");
    assert_eq!(rms(&same.audio.left), l, "the fader isn't in the render");
}
