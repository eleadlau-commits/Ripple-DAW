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
        workers: 0,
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
        unit: 4,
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
            env: None,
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
                    env: None,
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

// ---- Notes across tempo changes (Live never cuts a note when the tempo changes) ----

fn pad_synth() -> ripple_engine::synth::SynthSettings {
    use ripple_engine::synth;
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

fn pad_track(c: &mut Controller, track: usize) {
    c.send(Command::SetInstrument {
        track,
        synth: Some(pad_synth()),
    })
    .unwrap();
}

fn held(id: u32, start: u64, len: u64, note_len: u64) -> ripple_engine::MidiClip {
    use ripple_engine::{MidiClip, Note, Notes};
    MidiClip {
        id,
        start,
        len,
        notes: Arc::new(Notes::new(vec![Note {
            start: 0,
            len: note_len,
            pitch: 57,
            velocity: 1.0,
        }])),
    }
}

/// The loudest frame of each 128-frame block.
fn peaks(l: &[f32]) -> Vec<f32> {
    l.chunks(128)
        .map(|b| b.iter().fold(0.0f32, |m, x| m.max(x.abs())))
        .collect()
}

#[test]
fn a_held_note_sounds_across_a_header_tempo_change_and_ends_on_its_beat() {
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    pad_track(&mut c, 0);
    // Six beats long at 120 bpm.
    c.send(Command::AddMidiClip {
        track: 0,
        clip: held(1, 0, 4 * BAR, 6 * 24_000),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let before = run(&mut e, 48_000); // two beats
    assert!(peaks(&before[1000..]).iter().all(|&p| p > 0.3));
    // 90 bpm: the note has four beats to go, 128000 frames now.
    tempo(&mut c, 90.0, None, true, None);
    let after = run(&mut e, 64_000 + 1_280);
    assert_eq!(c.status().position(), 64_000 + 64_000 + 1_280);
    assert!(
        peaks(&after).iter().all(|&p| p > 0.3),
        "the note never stops through the change"
    );
    // The page sends the clip again at the new tempo, mid-note: it carries on.
    c.send(Command::RemoveMidiClip { track: 0, id: 1 }).unwrap();
    c.send(Command::AddMidiClip {
        track: 0,
        clip: held(1, 0, 4 * 128_000, 6 * 32_000),
    })
    .unwrap();
    let pos = c.status().position() as usize;
    let end = 6 * 32_000; // beat 6 at 90 bpm
    let rest = run(&mut e, end - pos + 4_800);
    let p = peaks(&rest[..end - pos - 256]);
    assert!(p.iter().all(|&x| x > 0.3), "still sounding until beat 6");
    assert!(
        rest[end - pos + 1_000..].iter().all(|x| x.abs() < 1e-3),
        "and let go on beat 6"
    );
}

#[test]
fn a_held_note_ends_on_its_beat_when_the_page_has_not_sent_the_clip_again() {
    // Faster this time: the note's old end frame is now past its beat.
    let (mut e, mut c) = engine();
    tempo(&mut c, 90.0, None, false, None);
    pad_track(&mut c, 0);
    c.send(Command::AddMidiClip {
        track: 0,
        clip: held(1, 0, 4 * 128_000, 3 * 32_000),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 32_000); // one beat
    tempo(&mut c, 120.0, None, true, None);
    // Beat 1 at 120 is frame 24000; the note ends at beat 3, frame 72000.
    let l = run(&mut e, 52_000);
    let p = peaks(&l[..72_000 - 24_000 - 256]);
    assert!(p.iter().all(|&x| x > 0.3), "sounds to beat 3");
    assert!(l[72_000 - 24_000 + 1_000..].iter().all(|x| x.abs() < 1e-3));
}

#[test]
fn a_held_note_sounds_across_a_scene_tempo_landing_on_a_track_the_scene_leaves_alone() {
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    pad_track(&mut c, 0);
    // Track 0 holds a note through bar 3 to beat 10 (frame 240000 at 120).
    c.send(Command::AddMidiClip {
        track: 0,
        clip: held(1, 2 * BAR - 9_600, 4 * BAR, 10 * 24_000 - (2 * BAR - 9_600)),
    })
    .unwrap();
    // Track 1 launches a scene at bar 3 with 90 bpm.
    slot(&mut c, 1, 0, 0.25, 4.0, Follow::default());
    c.send(Command::Seek(2 * BAR - 9_600)).unwrap();
    c.send(Command::Play).unwrap();
    c.send(Command::LaunchSlot {
        track: 1,
        scene: 0,
        at: 2 * BAR,
        origin: None,
    })
    .unwrap();
    tempo(&mut c, 90.0, None, true, Some(2 * BAR));
    let mut r = vec![0.0; 128];
    let mut left = Vec::new();
    // Track 0's own peak, block by block, from the status meters.
    let mut meter = Vec::new();
    let bar3 = 8 * 32_000;
    let end = 10 * 32_000; // beat 10 at 90 bpm
    while (c.status().position() as usize) < end - 512 {
        let mut l = vec![0.0; 128];
        e.process(&mut l, &mut r);
        meter.push(c.status().take_track_peak(0));
        left.extend_from_slice(&l);
    }
    assert_eq!(c.status().retimed(), 1);
    assert!(c.status().position() > bar3);
    assert!(
        meter.iter().skip(2).all(|&p| p > 0.3),
        "track 0's pad never drops across the scene's tempo: {:?}",
        meter
            .iter()
            .enumerate()
            .filter(|(_, &p)| p <= 0.3)
            .take(5)
            .collect::<Vec<_>>()
    );
    // It ends on beat 10 under the new tempo.
    let mut tail = Vec::new();
    for _ in 0..40 {
        let mut l = vec![0.0; 128];
        e.process(&mut l, &mut r);
        tail.push(c.status().take_track_peak(0));
    }
    assert!(tail.iter().skip(20).all(|&p| p < 1e-3), "{tail:?}");
}

#[test]
fn a_session_note_made_at_the_old_tempo_ends_on_its_beat_not_never() {
    use ripple_engine::{MidiClip, Note, Notes};
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    pad_track(&mut c, 0);
    // A one-bar loop with a note from beat 0 to 1.5, made at 120 bpm.
    let midi = MidiClip {
        id: 1,
        start: 0,
        len: BAR,
        notes: Arc::new(Notes::new(vec![Note {
            start: 0,
            len: 36_000,
            pitch: 57,
            velocity: 1.0,
        }])),
    };
    c.send(Command::SetSlot {
        track: 0,
        scene: 0,
        slot: Some(Box::new(SlotEntry {
            env: None,
            clip: SessionClip {
                audio: None,
                midi: Some(midi),
                len: BAR,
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
    c.send(Command::Play).unwrap();
    c.send(Command::LaunchSlot {
        track: 0,
        scene: 0,
        at: 0,
        origin: None,
    })
    .unwrap();
    run(&mut e, 28_800); // beat 1.2
                         // 60 bpm: beat 1.2 is frame 57600, where the note's old end (36000) is long past.
    tempo(&mut c, 60.0, None, true, None);
    let l = run(&mut e, 48_000);
    // Beat 1.5 at 60 bpm: frame 72000, 14400 frames on.
    assert!(
        peaks(&l[..14_400 - 256]).iter().all(|&p| p > 0.3),
        "sounds to beat 1.5"
    );
    assert!(
        l[14_400 + 1_000..].iter().all(|x| x.abs() < 1e-3),
        "and ends there (not left hanging)"
    );
}

#[test]
fn notes_after_a_tempo_change_land_on_their_beats_once_each() {
    use ripple_engine::{MidiClip, Note, Notes};
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    pad_track(&mut c, 0);
    // A short note on each of 8 beats, at 120 bpm.
    let notes = (0..8)
        .map(|b| Note {
            start: b * 24_000,
            len: 4_000,
            pitch: 57,
            velocity: 1.0,
        })
        .collect();
    c.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 2 * BAR,
            notes: Arc::new(Notes::new(notes)),
        },
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let mut l = run(&mut e, 60_000); // beat 2.5
                                     // 180 bpm (16000 a beat): the playhead goes back to frame 40000. Beats 3..7 follow.
    tempo(&mut c, 180.0, None, true, None);
    l.extend(run(&mut e, 90_000));
    // A note starts where the output wakes from silence (64 quiet frames before it).
    let onsets: Vec<usize> = (1..l.len() - 64)
        .filter(|&i| {
            l[i].abs() > 0.0
                && l[i.saturating_sub(64)..i].iter().all(|x| *x == 0.0)
                && l[i..i + 64].iter().any(|x| x.abs() > 0.1)
        })
        .collect();
    // Before: beats 0, 1, 2 at 0, 24000, 48000. After: beats 3..7 at 48000 + k·16000 in
    // frames heard (the playhead went from 60000 to 40000 when 60000 frames were heard).
    let heard = |beat: usize| 60_000 + beat * 16_000 - 40_000;
    let want: Vec<usize> = [0, 24_000, 48_000]
        .into_iter()
        .chain((3..8).map(heard))
        .collect();
    assert_eq!(onsets.len(), want.len(), "{onsets:?}");
    for (o, w) in onsets.iter().zip(&want) {
        assert!(o.abs_diff(*w) <= 2, "{onsets:?} against {want:?}");
    }
}

#[test]
fn a_rendered_warped_clip_keeps_its_beat_and_the_one_playing_carries_on() {
    use ripple_engine::stretch::ClipWarp;
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    // A ramp, so where it plays from can be read off what it plays.
    let ramp: Vec<f32> = (0..400_000).map(|i| i as f32 * 1e-6).collect();
    let sample = Arc::new(Sample::new(ramp.clone(), ramp));
    c.send(Command::AddWarpedClip {
        track: 0,
        clip: Clip::whole(1, 0, sample.clone()),
        warp: Box::new(ClipWarp::rendered()),
    })
    .unwrap();
    // On another track, one from beat 8 (frame 192000 at 120 bpm).
    let mut later = Clip::whole(2, 192_000, sample);
    later.len = 10_000;
    c.send(Command::AddWarpedClip {
        track: 1,
        clip: later,
        warp: Box::new(ClipWarp::rendered()),
    })
    .unwrap();
    c.send(Command::SetTrackMute {
        track: 1,
        mute: true,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let a = run(&mut e, 48_000);
    tempo(&mut c, 90.0, None, true, None);
    let b = run(&mut e, 1_280);
    // The playing one carries on where it was: no jump in its audio.
    assert!(
        (b[0] - a[47_999]).abs() < 3e-6,
        "{} then {}",
        a[47_999],
        b[0]
    );
    // The later one is at beat 8 under 90 bpm: frame 256000.
    c.send(Command::SetTrackMute {
        track: 0,
        mute: true,
    })
    .unwrap();
    c.send(Command::SetTrackMute {
        track: 1,
        mute: false,
    })
    .unwrap();
    let pos = c.status().position() as usize;
    let quiet = run(&mut e, 256_000 - pos - 256);
    assert!(quiet[2_000..].iter().all(|x| *x == 0.0));
    let on = run(&mut e, 1_024);
    assert!(on[256..].iter().any(|x| *x != 0.0), "it starts on beat 8");
}

#[test]
fn a_new_render_swaps_in_on_the_next_bar_with_a_crossfade() {
    use ripple_engine::stretch::ClipWarp;
    let (mut e, mut c) = engine();
    tempo(&mut c, 120.0, None, false, None);
    let old = Arc::new(Sample::new(vec![0.5; 400_000], vec![0.5; 400_000]));
    let new_ = Arc::new(Sample::new(vec![0.25; 400_000], vec![0.25; 400_000]));
    c.send(Command::AddWarpedClip {
        track: 0,
        clip: Clip::whole(7, 0, old),
        warp: Box::new(ClipWarp::rendered()),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    run(&mut e, 30_000);
    // Its new render arrives mid-bar: the old one plays on to bar 2 (frame 96000).
    c.send(Command::AddWarpedClip {
        track: 0,
        clip: Clip::whole(7, 0, new_),
        warp: Box::new(ClipWarp::rendered().swapping()),
    })
    .unwrap();
    let l = run(&mut e, 70_000);
    // Levels against the old one's alone (the track's centre pan takes 3 dB off both).
    let unit = l[1_000] / 0.5;
    let at = |f: usize| l[f - 30_000] / unit;
    assert!((at(95_000) - 0.5).abs() < 1e-4, "the old one until the bar");
    let mid = at(96_000 + 1024);
    assert!(
        mid > 0.5 && mid < 0.6,
        "both through the crossfade (equal power): {mid}"
    );
    assert!((at(99_000) - 0.25).abs() < 1e-4, "the new one after it");
    // The old one is let go of; removing the clip takes the new one off.
    c.send(Command::RemoveClip { track: 0, id: 7 }).unwrap();
    let l = run(&mut e, 256);
    assert!(l[1..].iter().all(|x| *x == 0.0));
    assert_eq!(c.status().refused(), 0);
}
