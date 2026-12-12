//! Deactivation (`Command::SetTrackActive`): a track switched off makes no sound and costs
//! nothing (its plug-ins and instrument are not run, its latency no longer delays the song), its
//! voices are let go of, and switched back on it plays as before.

use ripple_engine::synth::SynthSettings;
use ripple_engine::{
    new, Clip, Command, Config, Controller, Engine, Plugin, Sample, Slot, Transport,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// A plug-in that counts the blocks it runs and adds a delay of `lag` frames (reported only).
struct Counter(Arc<AtomicU64>, u32);

impl Plugin for Counter {
    fn process(
        &mut self,
        _: &Transport,
        _: &[ripple_engine::NoteEvent],
        _: &mut [f32],
        _: &mut [f32],
    ) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
    fn latency(&self) -> u32 {
        self.1
    }
}

const BLOCK: usize = 256;

fn engine() -> (Engine, Controller) {
    new(Config {
        max_block: BLOCK,
        tracks: 2,
        clips_per_track: 4,
        queue: 256,
        record_buffer: 4096,
        max_latency: 1024,
        returns: 2,
        voices: 8,
        workers: 0,
    })
}

/// Blocks of output, as one stereo pair.
fn run(e: &mut Engine, c: &mut Controller, blocks: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let (mut bl, mut br) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..blocks {
        e.process(&mut bl, &mut br);
        l.extend_from_slice(&bl);
        r.extend_from_slice(&br);
        c.collect();
    }
    (l, r)
}

/// Track 0: the synth (armed, so notes reach it) and a counting plug-in 300 frames late.
fn instrument_track(c: &mut Controller, count: &Arc<AtomicU64>) {
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(SynthSettings::default()),
    })
    .unwrap();
    c.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Box::new(Counter(count.clone(), 300))),
    })
    .unwrap();
}

/// Track 1: a steady clip from the start.
fn clip_track(c: &mut Controller) {
    let sample = Arc::new(Sample::new(vec![0.25; 96_000], vec![-0.25; 96_000]));
    c.send(Command::AddClip {
        track: 1,
        clip: Clip::whole(1, 0, sample),
    })
    .unwrap();
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

#[test]
fn a_track_switched_off_runs_nothing_and_the_rest_sounds_as_if_it_were_not_there() {
    // The same song with track 0 off, and with nothing on track 0 at all.
    let count = Arc::new(AtomicU64::new(0));
    let (mut a, mut ca) = engine();
    instrument_track(&mut ca, &count);
    clip_track(&mut ca);
    ca.send(Command::SetTrackActive {
        track: 0,
        active: false,
        rings: None,
    })
    .unwrap();
    let (mut b, mut cb) = engine();
    clip_track(&mut cb);
    for c in [&mut ca, &mut cb] {
        c.send(Command::Play).unwrap();
    }
    ca.send(Command::NoteOn {
        track: 0,
        pitch: 60,
        velocity: 1.0,
    })
    .unwrap();
    let (al, ar) = run(&mut a, &mut ca, 40);
    let (bl, br) = run(&mut b, &mut cb, 40);
    assert_eq!(count.load(Ordering::Relaxed), 0, "its plug-in never ran");
    assert_eq!(
        a.latency(),
        0,
        "its plug-in's delay makes the song no later"
    );
    assert!(peak(&bl) > 0.1);
    assert_eq!(al, bl, "bit for bit the song without it");
    assert_eq!(ar, br);
}

#[test]
fn switched_off_mid_note_it_goes_quiet_lets_its_voices_go_and_comes_back_clean() {
    let count = Arc::new(AtomicU64::new(0));
    let (mut e, mut c) = engine();
    instrument_track(&mut c, &count);
    c.send(Command::Play).unwrap();
    c.send(Command::NoteOn {
        track: 0,
        pitch: 60,
        velocity: 1.0,
    })
    .unwrap();
    let (on, _) = run(&mut e, &mut c, 40);
    assert!(peak(&on[20 * BLOCK..]) > 0.01, "it sounds");
    assert_eq!(e.latency(), 300);
    let ran = count.load(Ordering::Relaxed);
    assert!(ran >= 40);
    // Off while the note is held: one block ramps it out, then nothing runs.
    c.send(Command::SetTrackActive {
        track: 0,
        active: false,
        rings: None,
    })
    .unwrap();
    let (off, _) = run(&mut e, &mut c, 400);
    assert!(peak(&off[BLOCK..]) == 0.0, "silent after the ramp");
    assert!(
        count.load(Ordering::Relaxed) <= ran + 1,
        "its plug-in stopped running"
    );
    assert_eq!(e.latency(), 0, "nothing waits for its plug-in");
    // Notes played to it meanwhile are dropped, not saved up.
    c.send(Command::NoteOn {
        track: 0,
        pitch: 64,
        velocity: 1.0,
    })
    .unwrap();
    run(&mut e, &mut c, 4);
    // Back on: the held note was let go of while it was off (it does not sound on), and new
    // notes play.
    c.send(Command::SetTrackActive {
        track: 0,
        active: true,
        rings: None,
    })
    .unwrap();
    let (back, _) = run(&mut e, &mut c, 20);
    assert!(peak(&back) < 1e-4, "nothing rings on: {}", peak(&back));
    assert_eq!(e.latency(), 300, "its delay counts again");
    let before = count.load(Ordering::Relaxed);
    assert!(before > ran + 1, "its plug-in runs again");
    c.send(Command::NoteOn {
        track: 0,
        pitch: 67,
        velocity: 1.0,
    })
    .unwrap();
    let (again, _) = run(&mut e, &mut c, 40);
    assert!(peak(&again[20 * BLOCK..]) > 0.01, "it plays again");
}

#[test]
fn an_instrument_switched_off_mid_note_lets_its_voices_go() {
    let count = Arc::new(AtomicU64::new(0));
    let (mut e, mut c) = engine();
    instrument_track(&mut c, &count);
    c.send(Command::Play).unwrap();
    c.send(Command::NoteOn {
        track: 0,
        pitch: 60,
        velocity: 1.0,
    })
    .unwrap();
    let (on, _) = run(&mut e, &mut c, 40);
    assert!(peak(&on[20 * BLOCK..]) > 0.01);
    // The instrument device switched off (the page sends no instrument), then on again.
    c.send(Command::SetInstrument {
        track: 0,
        synth: None,
    })
    .unwrap();
    run(&mut e, &mut c, 400);
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(SynthSettings::default()),
    })
    .unwrap();
    let (back, _) = run(&mut e, &mut c, 20);
    assert!(peak(&back) < 1e-4, "nothing rings on: {}", peak(&back));
}
