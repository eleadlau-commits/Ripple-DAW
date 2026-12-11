//! External outputs (Live's Audio To "Ext. Out" and Cue Out): a track or return played to
//! another stereo pair of the interface instead of the master, and the cue (previews) and the
//! metronome to a pair of their own.

use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Input, Sample, EXT_PAIRS};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 3,
        clips_per_track: 2,
        max_block: 128,
        returns: 1,
        ..Config::default()
    })
}

fn dc(level: f32) -> Arc<Sample> {
    Arc::new(Sample::new(vec![level; 48_000], vec![level; 48_000]))
}

/// Plays `blocks` callbacks of 300 frames (several engine blocks each) with every pair given
/// out; the main pair and the pairs, from the last callback.
fn run(e: &mut Engine, blocks: usize) -> (Vec<f32>, Vec<[Vec<f32>; 2]>) {
    let mut main = [vec![0.0f32; 300], vec![0.0f32; 300]];
    let mut pairs: Vec<[Vec<f32>; 2]> = (0..EXT_PAIRS)
        .map(|_| [vec![9.0; 300], vec![9.0; 300]])
        .collect();
    for _ in 0..blocks {
        let mut outs: Vec<[&mut [f32]; 2]> = pairs
            .iter_mut()
            .map(|[l, r]| [&mut l[..], &mut r[..]])
            .collect();
        let [ml, mr] = &mut main;
        e.process_outputs(Input::NONE, ml, mr, &mut outs);
    }
    (main[0].clone(), pairs)
}

#[test]
fn a_track_played_to_an_external_pair_leaves_the_master() {
    let (mut e, mut c) = engine();
    for (t, level) in [(0, 0.1), (1, 0.2)] {
        c.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1 + t as u32, 0, dc(level)),
        })
        .unwrap();
    }
    c.send(Command::Play).unwrap();
    let (main, pairs) = run(&mut e, 4);
    let both = main[200];
    assert!(
        pairs
            .iter()
            .all(|[l, r]| l.iter().chain(r).all(|&x| x == 0.0)),
        "silence where nothing plays"
    );
    // Track 1 to outputs 5/6 (pair 2).
    c.send(Command::SetTrackExtOut { track: 1, pair: 2 })
        .unwrap();
    let (main, pairs) = run(&mut e, 4);
    let one = main[200];
    let ext = pairs[1][0][200];
    assert!(one > 0.0 && ext > 0.0, "{one} {ext}");
    assert!(
        (one + ext - both).abs() < 1e-6,
        "split, nothing lost: {one} + {ext} = {both}"
    );
    assert!(
        (ext / one - 2.0).abs() < 1e-4,
        "track 1 (0.2) out there, track 0 (0.1) in the master"
    );
    assert!(
        pairs[0][0].iter().all(|&x| x == 0.0),
        "the other pairs silent"
    );
    assert!(
        pairs[1][0].iter().all(|&x| (x - ext).abs() < 1e-6),
        "the whole callback, across blocks"
    );
    // Back to the master; a pair past the last is clamped to it, not refused.
    c.send(Command::SetTrackExtOut { track: 1, pair: 0 })
        .unwrap();
    let (main, pairs) = run(&mut e, 4);
    assert!((main[200] - both).abs() < 1e-6);
    assert!(pairs[1][0].iter().all(|&x| x == 0.0));
    // Plain process() hears the master alone (a render).
    c.send(Command::SetTrackExtOut { track: 1, pair: 1 })
        .unwrap();
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    for _ in 0..4 {
        e.process(&mut l, &mut r);
    }
    assert!((l[100] - one).abs() < 1e-6, "the master without track 1");
}

#[test]
fn the_cue_and_the_metronome_play_to_the_cue_pair() {
    let (mut e, mut c) = engine();
    c.send(Command::SetMetronome(true)).unwrap();
    c.send(Command::SetCueOutput(1)).unwrap();
    c.send(Command::Play).unwrap();
    let (main, pairs) = run(&mut e, 1);
    assert!(main.iter().all(|&x| x == 0.0), "no click in the main out");
    assert!(
        pairs[0][0].iter().any(|&x| x.abs() > 0.01),
        "the click on the cue pair"
    );
    c.send(Command::SetCueOutput(0)).unwrap();
    c.send(Command::Seek(0)).unwrap();
    let (main, pairs) = run(&mut e, 1);
    assert!(main.iter().any(|&x| x.abs() > 0.01), "back in the main out");
    assert!(pairs[0][0].iter().all(|&x| x == 0.0));
}
