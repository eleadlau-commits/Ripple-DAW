//! The beat-locked transport and the engine's session clock: tempo changes keep the song
//! position on its beat (now, or on a scene's launch frame), and follow actions, Repeat and
//! edited slots run in the engine with nobody sending anything.

use ripple_engine::{
    new, Clip, Command, Config, Controller, Engine, Follow, FollowAction, Quant, Sample,
    SessionClip, SlotEntry, SlotInfo, TempoMap,
};
use std::sync::Arc;

const BAR: u64 = 96_000; // 4/4 at 120 bpm

fn engine() -> (Engine, Controller) {
    new(Config {
        max_block: 128,
        tracks: 4,
        clips_per_track: 4,
        queue: 256,
        record_buffer: 1024,
        max_latency: 0,
        voices: 16,
        returns: 2,
    })
}

/// Runs `frames` frames in blocks of 128; returns the left channel.
fn run(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    let mut r = vec![0.0; 128];
    for c in out.chunks_mut(128) {
        let n = c.len();
        e.process(c, &mut r[..n]);
    }
    out
}

fn tempo(c: &mut Controller, bpm: f32, map: Option<TempoMap>, keep: bool, at: Option<u64>) {
    c.send(Command::Retime {
        bpm,
        beats: 4,
        offset: 0,
        map: map.map(Arc::new),
        keep,
        at,
    })
    .unwrap();
}

/// A slot whose audio is a constant `level`, looping every `beats` beats (at 120 bpm).
fn slot(c: &mut Controller, track: usize, scene: usize, level: f32, beats: f64, follow: Follow) {
    let len = (beats * 24_000.0) as u64;
    let sample = Arc::new(Sample::new(vec![level; 400_000], vec![level; 400_000]));
    let mut audio = Clip::whole(1, 0, sample);
    audio.len = len;
    c.send(Command::SetSlot {
        track,
        scene,
        slot: Some(Box::new(SlotEntry {
            clip: SessionClip {
                audio: Some(audio),
                midi: None,
                len,
                origin: None,
            },
            info: SlotInfo {
                follow,
                legato: false,
                beats,
            },
        })),
    })
    .unwrap();
}

fn next_after(times: u32) -> Follow {
    Follow {
        on: true,
        linked: true,
        times,
        actions: [FollowAction::Next, FollowAction::None],
        chances: [1.0, 0.0],
        ..Default::default()
    }
}

#[test]
fn a_tempo_change_while_playing_keeps_the_song_on_its_beat() {
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    c.send(Command::SetLoop(Some((4 * BAR, 8 * BAR)))).unwrap();
    c.send(Command::Seek(124_928)).unwrap(); // bar 2, beat 2 and a bit
    c.send(Command::Play).unwrap();
    run(&mut e, 128);
    let at = c.status().position();
    assert_eq!(at, 124_928 + 128);
    // 60 bpm: the same beat is twice as far from the start.
    tempo(&mut c, 60.0, None, true, None);
    run(&mut e, 128);
    assert_eq!(c.status().position(), 2 * at + 128, "bar 2.2 stays bar 2.2");
    // Without keeping the beat (opening a song), the frame stays.
    tempo(&mut c, 90.0, None, false, None);
    run(&mut e, 128);
    assert_eq!(c.status().position(), 2 * at + 256);
    // A tempo map: a frame after its change keeps its beat through it.
    tempo(&mut c, 120.0, None, true, None);
    run(&mut e, 128);
    let p = c.status().position();
    let map = TempoMap::new(0, &[(0.0, 120.0, false), (2.0, 60.0, false)], &[]);
    let beat = p as f64 / 24_000.0;
    let want = map.frame_at(beat).round() as u64;
    tempo(&mut c, 120.0, Some(map), true, None);
    run(&mut e, 128);
    assert_eq!(c.status().position(), want + 128);
}

#[test]
fn a_session_launch_waiting_keeps_its_bar_through_a_tempo_change() {
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    slot(&mut c, 0, 0, 0.5, 4.0, Follow::default());
    c.send(Command::Play).unwrap();
    c.send(Command::LaunchSlot {
        track: 0,
        scene: 0,
        at: 2 * BAR,
        origin: None,
    })
    .unwrap();
    run(&mut e, 1280);
    tempo(&mut c, 60.0, None, true, None);
    run(&mut e, 128);
    let v = c.status().session(0);
    assert_eq!(v.next.unwrap().at, 4 * BAR, "bar 3 at 60 bpm");
    assert_eq!(v.launches, 1);
}

#[test]
fn a_scene_tempo_lands_on_its_frame_and_later_bars_meet_its_loops() {
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    // The scene's clip, made at its 90 bpm: a bar of 4 beats.
    slot(&mut c, 0, 0, 0.5, 4.0, next_after(1));
    slot(&mut c, 0, 1, 0.25, 4.0, next_after(1));
    c.send(Command::Seek(2 * BAR - 10_000)).unwrap();
    c.send(Command::Play).unwrap();
    // Launched for bar 3 (frame 192000 at 120), with the scene's tempo on the same frame.
    c.send(Command::LaunchSlot {
        track: 0,
        scene: 0,
        at: 2 * BAR,
        origin: None,
    })
    .unwrap();
    tempo(&mut c, 90.0, None, true, Some(2 * BAR));
    run(&mut e, 9_984);
    assert_eq!(c.status().position(), 2 * BAR - 16, "nothing yet");
    assert_eq!(c.status().retimed(), 0);
    run(&mut e, 128);
    assert_eq!(c.status().retimed(), 1);
    // Bar 3 at 90 bpm: 8 beats of 32000 frames.
    let bar3 = 8 * 32_000;
    let v = c.status().session(0);
    let p = v.playing.expect("launched on the tempo's frame");
    assert_eq!((p.scene, p.base, p.start), (Some(0), bar3, bar3));
    assert_eq!(c.status().position(), bar3 + 112);
    // Its follow action waits for its next bar under the new tempo (4 beats of 32000).
    let n = v.next.unwrap();
    assert_eq!(
        (n.scene, n.at, n.auto, n.follow),
        (Some(1), bar3 + 128_000, true, true)
    );
}

#[test]
fn a_follow_chain_goes_on_with_nobody_sending_anything() {
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    let levels = [0.1f32, 0.2, 0.3];
    for (i, &l) in levels.iter().enumerate() {
        slot(&mut c, 0, i, l, 4.0, next_after(1));
    }
    c.send(Command::Play).unwrap();
    c.send(Command::LaunchSlot {
        track: 0,
        scene: 0,
        at: 0,
        origin: None,
    })
    .unwrap();
    // Seven bars, read once a bar: 0, 1, 2, 0, 1, 2, 0, each from its bar line.
    let mut seen = vec![];
    let out = run(&mut e, 7 * BAR as usize);
    let g = out[(BAR / 2) as usize] / levels[0]; // the track's fader and pan
    for k in 0..7u64 {
        let x = out[(k * BAR + BAR / 2) as usize] / g;
        seen.push(levels.iter().position(|&l| (x - l).abs() < 1e-4));
    }
    assert_eq!(seen, [0, 1, 2, 0, 1, 2, 0].map(Some));
    // The switch is on the bar line: the frame before still the last clip.
    let (a, b) = (out[BAR as usize - 1], out[BAR as usize]);
    assert!((b / a - 2.0).abs() < 1e-3, "{a} {b}");
    let p = c.status().session(0).playing.unwrap();
    // At the bar line the next one has not yet taken over: its loop has come round.
    assert_eq!(
        (p.scene, p.start, p.loop_start, p.loop_len),
        (Some(0), 6 * BAR, 7 * BAR, BAR)
    );
}

#[test]
fn a_follow_chain_under_a_tempo_map_stays_on_the_maps_bars() {
    let (mut e, mut c) = engine();
    // 120 for two bars, then 60.
    let map = TempoMap::new(0, &[(0.0, 120.0, false), (8.0, 60.0, false)], &[]);
    tempo(&mut c, 120.0, Some(map), false, None);
    for i in 0..2 {
        slot(&mut c, 0, i, 0.1 * (i + 1) as f32, 4.0, next_after(1));
    }
    c.send(Command::Play).unwrap();
    c.send(Command::LaunchSlot {
        track: 0,
        scene: 0,
        at: 0,
        origin: None,
    })
    .unwrap();
    run(&mut e, 2 * BAR as usize + 128);
    // Bar 3 starts at 192000; at 60 a bar is 192000 frames, so bar 4 at 384000.
    let v = c.status().session(0);
    assert_eq!(v.playing.unwrap().start, 2 * BAR);
    assert_eq!(v.playing.unwrap().loop_len, 2 * BAR);
    assert_eq!(v.next.unwrap().at, 4 * BAR);
}

#[test]
fn random_follow_actions_repeat_from_their_seed() {
    let chain = |seed: u64| {
        let (mut e, mut c) = engine();
        tempo(&mut c, 120.0, None, false, None);
        c.send(Command::SeedSession(seed)).unwrap();
        let any = Follow {
            on: true,
            linked: false,
            time: 1.0,
            actions: [FollowAction::Any, FollowAction::Other],
            chances: [1.0, 1.0],
            ..Default::default()
        };
        for i in 0..4 {
            slot(&mut c, 0, i, 0.1, 1.0, any);
        }
        c.send(Command::Play).unwrap();
        c.send(Command::LaunchSlot {
            track: 0,
            scene: 0,
            at: 0,
            origin: None,
        })
        .unwrap();
        (0..24)
            .map(|_| {
                run(&mut e, 24_000);
                c.status().session(0).playing.unwrap().scene.unwrap()
            })
            .collect::<Vec<_>>()
    };
    let a = chain(5);
    assert_eq!(a, chain(5));
    assert_ne!(a, chain(6));
    let mut kinds = a.clone();
    kinds.sort();
    kinds.dedup();
    assert!(kinds.len() >= 3, "{a:?}");
}

#[test]
fn repeat_launches_the_held_slot_on_each_line_and_an_edit_takes_over_at_the_loop() {
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    slot(&mut c, 0, 0, 0.5, 4.0, Follow::default());
    c.send(Command::Play).unwrap();
    c.send(Command::LaunchSlot {
        track: 0,
        scene: 0,
        at: 0,
        origin: None,
    })
    .unwrap();
    c.send(Command::Repeat {
        track: 0,
        repeat: Some((0, Quant::Beats(1.0))),
    })
    .unwrap();
    run(&mut e, 30_000);
    let v = c.status().session(0);
    assert_eq!(v.playing.unwrap().start, 24_000, "again on beat 2");
    assert_eq!(v.next.unwrap().at, 48_000);
    c.send(Command::Repeat {
        track: 0,
        repeat: None,
    })
    .unwrap();
    run(&mut e, 30_000);
    assert_eq!(c.status().session(0).playing.unwrap().start, 48_000);
    assert!(c.status().session(0).next.is_none(), "let go: no more");
    // An edit of the playing slot: its new clip at its next loop (4 beats from 48000).
    slot(&mut c, 0, 0, 0.25, 4.0, Follow::default());
    run(&mut e, 128);
    let n = c.status().session(0).next.unwrap();
    assert_eq!((n.at, n.auto, n.scene), (48_000 + BAR, true, Some(0)));
    let out = run(
        &mut e,
        (48_000 + BAR - c.status().position()) as usize + 128,
    );
    let k = out.len() - 128;
    assert!(
        (out[k] / out[k - 1] - 0.5).abs() < 1e-3,
        "the new clip from its loop"
    );
}

#[test]
fn a_tempo_change_that_keeps_the_beat_does_not_click() {
    // A scene's tempo moves the song under a playing clip; its audio jumps with the playhead.
    // The jump bends over (a couple of milliseconds) instead of stepping: no frame-to-frame
    // step bigger than the wave's own steepest.
    let x: Vec<f32> = (0..400_000)
        .map(|i| 0.5 * (std::f32::consts::TAU * 437.0 * i as f32 / 48_000.0).sin())
        .collect();
    let sample = Arc::new(Sample::new(x.clone(), x));
    for session in [false, true] {
        let (mut e, mut c) = engine();
        tempo(&mut c, 120.0, None, false, None);
        if session {
            let len = 4 * 24_000;
            let mut audio = Clip::whole(1, 0, sample.clone());
            audio.len = len;
            c.send(Command::SetSlot {
                track: 0,
                scene: 0,
                slot: Some(Box::new(SlotEntry {
                    clip: SessionClip {
                        audio: Some(audio),
                        midi: None,
                        len,
                        origin: None,
                    },
                    info: SlotInfo {
                        follow: Follow::default(),
                        legato: false,
                        beats: 4.0,
                    },
                })),
            })
            .unwrap();
        } else {
            c.send(Command::AddClip {
                track: 0,
                clip: Clip::whole(1, 0, sample.clone()),
            })
            .unwrap();
        }
        c.send(Command::Play).unwrap();
        if session {
            c.send(Command::LaunchSlot {
                track: 0,
                scene: 0,
                at: 0,
                origin: None,
            })
            .unwrap();
        }
        let mut out = run(&mut e, 48_000);
        tempo(&mut c, 100.0, None, true, Some(60_013));
        out.extend(run(&mut e, 48_000));
        assert_eq!(c.status().retimed(), 1);
        let steepest = 0.5 * std::f32::consts::TAU * 437.0 / 48_000.0;
        let (at, step) = out[1000..]
            .windows(2)
            .enumerate()
            .map(|(i, w)| (i + 1001, (w[1] - w[0]).abs()))
            .fold((0, 0.0f32), |a, b| if b.1 > a.1 { b } else { a });
        assert!(
            step < 1.2 * steepest,
            "session {session}: a step of {step} at frame {at} (the wave's steepest is {steepest})"
        );
    }
}
