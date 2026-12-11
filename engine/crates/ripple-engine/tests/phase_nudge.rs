//! [`Command::NudgePhase`]: the playhead moved by a few frames while it plays, to bring the
//! beat into phase with MIDI clock in or Ableton Link, without a seek.

use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Sample};
use ripple_engine::{NUDGE_EVERY, NUDGE_STEP};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        max_block: 128,
        tracks: 2,
        clips_per_track: 2,
        queue: 64,
        record_buffer: 1024,
        max_latency: 0,
        voices: 4,
        returns: 1,
        workers: 0,
    })
}

fn blocks(e: &mut Engine, n: usize) {
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    for _ in 0..n {
        e.process(&mut l, &mut r);
    }
}

#[test]
fn a_small_nudge_slews_and_a_large_one_goes_at_once() {
    let (mut e, mut c) = engine();
    let pos = |c: &Controller| c.status().position();
    c.send(Command::NudgePhase(500)).unwrap();
    blocks(&mut e, 2);
    assert_eq!(pos(&c), 0, "stopped: ignored");
    c.send(Command::Play).unwrap();
    blocks(&mut e, 10);
    assert_eq!(pos(&c), 1280);
    // A step at once, then one every NUDGE_EVERY frames.
    c.send(Command::NudgePhase(10)).unwrap();
    blocks(&mut e, 1);
    let step = NUDGE_STEP as u64;
    let steps_in = |frames: u64| (frames / NUDGE_EVERY as u64 + 1).min(10 / step);
    assert_eq!(pos(&c), 1280 + 128 + step * steps_in(127));
    blocks(&mut e, 10);
    assert_eq!(pos(&c), 1280 + 11 * 128 + 10, "all of it, slewed");
    c.send(Command::NudgePhase(-6)).unwrap();
    blocks(&mut e, 10);
    assert_eq!(pos(&c), 1280 + 21 * 128 + 4);
    // A beat ahead (Link aligning on start): at once.
    let at = pos(&c);
    c.send(Command::NudgePhase(24_000)).unwrap();
    blocks(&mut e, 1);
    assert_eq!(pos(&c), at + 128 + 24_000);
}

/// The largest step from one sample to the next in the left channel.
fn largest_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// A 1 kHz sine clip at 0.5, played for `frames` with `nudge` sent about 0.1 s in.
fn nudged_sine(nudge: i64, frames: usize) -> Vec<f32> {
    let (mut e, mut c) = engine();
    let v: Vec<f32> = (0..96_000)
        .map(|i| 0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin())
        .collect();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, Arc::new(Sample::new(v.clone(), v))),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let mut out = Vec::with_capacity(frames);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    while out.len() < frames {
        if out.len() == 38 * 128 && nudge != 0 {
            c.send(Command::NudgePhase(nudge)).unwrap();
        }
        e.process(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    assert_eq!(c.status().position(), (out.len() as i64 + nudge) as u64);
    out
}

#[test]
fn a_nudged_sine_shows_no_step_above_its_normal_largest() {
    // N1 (referee M18): NudgePhase(37) moved the playhead 37 frames in one go and the steepest
    // step rose 2.4 times, a click. Slewed in declicked steps, it stays within 3% of its own
    // steepest (dsp::NUDGE_STEP).
    let frames = 4864 + 37 * NUDGE_EVERY / NUDGE_STEP as usize + 4800;
    let plain = largest_step(&nudged_sine(0, frames + 37)[1000..]);
    for n in [37, -37, 5, 1] {
        let out = nudged_sine(n, frames);
        let worst = largest_step(&out[1000..]);
        assert!(
            worst <= plain * 1.03,
            "nudge {n}: {worst} against {plain} without"
        );
    }
}

#[test]
fn nudges_wait_while_recording_and_a_seek_drops_them() {
    let (mut e, mut c) = engine();
    let pos = |c: &Controller| c.status().position();
    c.send(Command::Play).unwrap();
    c.send(Command::SetRecording(true)).unwrap();
    blocks(&mut e, 1);
    c.send(Command::NudgePhase(40)).unwrap();
    blocks(&mut e, 3);
    assert_eq!(pos(&c), 4 * 128, "held while recording");
    c.send(Command::SetRecording(false)).unwrap();
    blocks(&mut e, 40);
    assert_eq!(pos(&c), 44 * 128 + 40, "then applied");
    c.send(Command::NudgePhase(40)).unwrap();
    c.send(Command::Seek(10_000)).unwrap();
    blocks(&mut e, 1);
    assert_eq!(pos(&c), 10_128, "the seek dropped it");
}
