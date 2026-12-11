//! [`Command::NudgePhase`]: the playhead moved by a few frames while it plays, to bring the
//! beat into phase with MIDI clock in or Ableton Link, without a seek.

use ripple_engine::{new, Command, Config, Controller, Engine};

/// dsp::NUDGE_STEP: a millisecond a block.
const STEP: u64 = 48;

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
fn a_small_nudge_goes_a_step_a_block_and_a_large_one_at_once() {
    let (mut e, mut c) = engine();
    let pos = |c: &Controller| c.status().position();
    c.send(Command::NudgePhase(500)).unwrap();
    blocks(&mut e, 2);
    assert_eq!(pos(&c), 0, "stopped: ignored");
    c.send(Command::Play).unwrap();
    blocks(&mut e, 10);
    assert_eq!(pos(&c), 1280);
    c.send(Command::NudgePhase(100)).unwrap();
    blocks(&mut e, 1);
    assert_eq!(pos(&c), 1280 + 128 + STEP);
    blocks(&mut e, 2);
    assert_eq!(
        pos(&c),
        1280 + 3 * 128 + 100,
        "all of it within three blocks"
    );
    c.send(Command::NudgePhase(-60)).unwrap();
    blocks(&mut e, 2);
    assert_eq!(pos(&c), 1280 + 5 * 128 + 40);
    // A beat ahead (Link aligning on start): at once.
    let at = pos(&c);
    c.send(Command::NudgePhase(24_000)).unwrap();
    blocks(&mut e, 1);
    assert_eq!(pos(&c), at + 128 + 24_000);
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
    blocks(&mut e, 1);
    assert_eq!(pos(&c), 5 * 128 + 40, "then applied");
    c.send(Command::NudgePhase(40)).unwrap();
    c.send(Command::Seek(10_000)).unwrap();
    blocks(&mut e, 1);
    assert_eq!(pos(&c), 10_128, "the seek dropped it");
}
