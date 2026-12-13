//! The CPU meters (`ripple_engine::cpu`): a heavy device reads more than a light one, a track
//! with heavy devices more than one with light ones, the engine's meter covers its tracks, and
//! a track with nothing to do reads almost nothing.

use ripple_engine::chain::{self, Order};
use ripple_engine::cpu::{self, Meters};
use ripple_engine::synth::SynthSettings;
use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Sample, MASTER_TRACK};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 4,
        clips_per_track: 4,
        max_block: 128,
        ..Config::default()
    })
}

fn noise(frames: usize) -> Arc<Sample> {
    let mut x = 1u32;
    let v: Vec<f32> = (0..frames)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 - 0.5) * 0.2
        })
        .collect();
    Arc::new(Sample::new(v.clone(), v))
}

/// The Modal Resonator at its bench settings (64 modes): a heavy device.
fn heavy() -> (u16, Vec<f32>) {
    let k = chain::kind_named("modalFx").expect("the Modal Resonator");
    (k.code, (k.bench.expect("a bench row").1)())
}

fn put(c: &mut Controller, track: usize, slot: usize, code: u16, floats: &[f32]) {
    let device = c.device(code, true, floats);
    assert!(device.is_some(), "kind {code}");
    c.send(Command::SetDevice {
        track,
        slot,
        device,
    })
    .unwrap();
}

fn order(c: &mut Controller, track: usize, entries: &[u16]) {
    c.send(Command::SetDeviceOrder {
        track,
        order: Order::new(entries),
    })
    .unwrap();
}

/// Plays `blocks` blocks of 128 frames, looking at the meters every 8 (as the page does).
fn run(e: &mut Engine, c: &Controller, m: &mut Meters, blocks: usize) {
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    for b in 0..blocks {
        e.process(&mut l, &mut r);
        if b % 8 == 7 {
            m.update(c.status());
        }
    }
}

#[test]
fn a_heavy_device_reads_more_than_a_light_one() {
    let (mut e, mut c) = engine();
    let (code, floats) = heavy();
    let utility = chain::kind_named("utility").unwrap().code;
    // Track 0: a Utility, then the Modal Resonator. Track 1: two Utilities.
    for t in 0..2 {
        c.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1 + t as u32, 0, noise(48_000 * 12)), // playing through all the rounds
        })
        .unwrap();
    }
    put(&mut c, 0, 0, utility, &[]);
    put(&mut c, 0, 1, code, &floats);
    order(&mut c, 0, &[0, 1]);
    put(&mut c, 1, 0, utility, &[]);
    put(&mut c, 1, 3, utility, &[]);
    order(&mut c, 1, &[0, 3]);
    c.send(Command::Play).unwrap();
    // The meters time the blocks by the wall clock, so on a busy machine (other builds, other
    // tests) a block the scheduler interrupts reads long. Five rounds, each with fresh meters,
    // and the medians compared: one interrupted round can't decide the outcome (the M28
    // referee saw a single run fail under load).
    let mut rounds = Vec::new();
    let mut m = Meters::new(c.status());
    for _ in 0..5 {
        m = Meters::new(c.status());
        m.watch(c.status(), Some(0));
        run(&mut e, &c, &mut m, 800);
        let row = m.row();
        // Nothing runs in the other slots (exactly, in every round).
        assert_eq!(row[cpu::device(2)], 0.0);
        assert_eq!(row[cpu::INSTRUMENT], 0.0);
        rounds.push([
            row[cpu::device(0)],
            row[cpu::device(1)],
            m.lane(0, c.status()),
            m.lane(1, c.status()),
            m.load(),
            m.lane(3, c.status()),
        ]);
    }
    let median = |i: usize| {
        let mut v: Vec<f32> = rounds.iter().map(|r| r[i]).collect();
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let (light, heavy, t0, t1, load, idle) = (
        median(0),
        median(1),
        median(2),
        median(3),
        median(4),
        median(5),
    );
    assert!(heavy > 0.0, "{rounds:?}");
    assert!(
        heavy > 3.0 * light,
        "heavy {heavy}, light {light}: {rounds:?}"
    );
    // The track's Performance Impact covers its devices, and is more than the light track's.
    assert!(t0 >= heavy * 0.9, "track {t0}, device {heavy}: {rounds:?}");
    assert!(
        t0 > 2.0 * t1,
        "heavy track {t0}, light track {t1}: {rounds:?}"
    );
    // The engine's meter covers its tracks (it times every block, the tracks a sample of them,
    // so the two agree only roughly on a busy machine); idle tracks cost next to nothing.
    assert!(load >= t0 * 0.5, "engine {load}, track {t0}: {rounds:?}");
    assert!(idle < t0 / 10.0, "idle {idle}, track {t0}: {rounds:?}");
    // Outside the lanes there is nothing.
    assert_eq!(m.lane(99, c.status()), 0.0);

    // Watching another lane starts its row over: the light track's devices.
    m.watch(c.status(), Some(1));
    run(&mut e, &c, &mut m, 160);
    let row = m.row();
    assert!(
        row[cpu::device(0)] > 0.0 && row[cpu::device(3)] > 0.0,
        "{row:?}"
    );
    assert!(row[cpu::device(1)] == 0.0);
}

#[test]
fn the_master_and_an_instrument_have_meters() {
    let (mut e, mut c) = engine();
    let (code, floats) = heavy();
    put(&mut c, MASTER_TRACK, 0, code, &floats);
    order(&mut c, MASTER_TRACK, &[0]);
    let mut m = Meters::new(c.status());
    m.watch(c.status(), Some(MASTER_TRACK));
    run(&mut e, &c, &mut m, 200);
    assert!(m.row()[cpu::device(0)] > 0.0, "{:?}", m.row());
    assert!(m.lane(MASTER_TRACK, c.status()) >= m.row()[cpu::device(0)] * 0.9);
    // No instrument played.
    assert_eq!(m.instrument(0, c.status()), 0.0);

    // An armed synth holding a chord: its instrument has a reading, within its track's.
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
    for pitch in [48, 52, 55, 59] {
        c.send(Command::NoteOn {
            track: 0,
            pitch,
            velocity: 1.0,
        })
        .unwrap();
    }
    run(&mut e, &c, &mut m, 200);
    let inst = m.instrument(0, c.status());
    assert!(inst > 0.0);
    assert!(m.lane(0, c.status()) >= inst * 0.9);
}

#[test]
fn nothing_played_reads_nothing_new() {
    let (_e, c) = engine();
    let mut m = Meters::new(c.status());
    m.update(c.status());
    assert_eq!(m.load(), 0.0);
    assert!(m.row().iter().all(|&x| x == 0.0));
}
