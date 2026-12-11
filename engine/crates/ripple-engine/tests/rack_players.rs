//! VST3 instruments in an Instrument Rack's chains: an engine plug-in set on a chain's lane
//! plays that chain's notes (in its zones, at its play note) in place of the built-in
//! instrument, with the chain's effects, volume and pan after it.

use ripple_engine::chain::{Order, INSTRUMENT_RACK};
use ripple_engine::racks::{chain_lane, ChainLayout, Zone};
use ripple_engine::{new, Command, Config, Controller, Engine, NoteEvent, Plugin, Slot, Transport};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Sounds 0.25 from each note-on (at its frame) until its note-off, and keeps the last pitch
/// it was given.
struct Organ {
    on: bool,
    pitch: Arc<AtomicU32>,
}

impl Plugin for Organ {
    fn process(
        &mut self,
        _: &Transport,
        events: &[NoteEvent],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let mut from = 0;
        let mut fill = |to: usize, on: bool, l: &mut [f32], r: &mut [f32]| {
            let v = if on { 0.25 } else { 0.0 };
            l[from..to].fill(v);
            r[from..to].fill(v);
            from = to;
        };
        for e in events.iter().filter(|e| e.is_note()) {
            let at = (e.at as usize).min(left.len());
            fill(at, self.on, left, right);
            self.on = e.on;
            if e.on {
                self.pitch.store(e.pitch as u32, Ordering::Relaxed);
            }
        }
        fill(left.len(), self.on, left, right);
    }
    fn sounding(&self) -> bool {
        self.on
    }
    fn release_all(&mut self) {
        self.on = false;
    }
}

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 2,
        clips_per_track: 2,
        max_block: 128,
        ..Config::default()
    })
}

fn play(e: &mut Engine, frames: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut ol, mut or) = (Vec::new(), Vec::new());
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    while ol.len() < frames {
        e.process(&mut l, &mut r);
        ol.extend_from_slice(&l);
        or.extend_from_slice(&r);
    }
    (ol, or)
}

#[test]
fn a_chains_vst3_instrument_plays_its_notes() {
    let (mut e, mut c) = engine();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(Default::default()),
    })
    .unwrap();
    c.send(Command::SetTrackArm {
        track: 0,
        arm: true,
    })
    .unwrap();
    let device = c.device(INSTRUMENT_RACK, true, &[]);
    c.send(Command::SetDevice {
        track: 0,
        slot: 0,
        device,
    })
    .unwrap();
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0]),
    })
    .unwrap();
    let pitch = Arc::new(AtomicU32::new(0));
    c.send(Command::SetPlugin {
        track: chain_lane(0, 1),
        slot: Slot::Instrument,
        plugin: Some(Box::new(Organ {
            on: false,
            pitch: pitch.clone(),
        })),
    })
    .unwrap();
    // Chain 0: nothing in it. Chain 1 (the plug-in): hard left, from C3 up, playing at C1.
    let mut l = ChainLayout {
        count: 2,
        ..Default::default()
    };
    l.chains[1].key = Zone::new(60.0, 127.0, 0.0, 0.0);
    l.chains[1].pan = -1.0;
    l.chains[1].play = 36;
    c.send(Command::SetChainLayout {
        track: 0,
        slot: 0,
        layout: Box::new(l),
    })
    .unwrap();
    let note = |c: &mut Controller, pitch, on: bool| {
        let cmd = if on {
            Command::NoteOn {
                track: 0,
                pitch,
                velocity: 1.0,
            }
        } else {
            Command::NoteOff { track: 0, pitch }
        };
        c.send(cmd).unwrap();
    };
    // Below its zone: silence.
    note(&mut c, 48, true);
    let (left, _) = play(&mut e, 1024);
    assert!(left.iter().all(|&x| x == 0.0), "not its note");
    note(&mut c, 48, false);
    // In its zone: it sounds, hard left, at its play note.
    note(&mut c, 64, true);
    let (left, right) = play(&mut e, 1024);
    // (0.25 through the track's centred fader: its pan law.)
    let level = left[600];
    assert!(level > 0.1, "{level}");
    assert!(
        left[512..].iter().all(|&x| (x - level).abs() < 1e-6),
        "steady"
    );
    assert!(right[512..].iter().all(|&x| x == 0.0), "panned left");
    assert_eq!(pitch.load(Ordering::Relaxed), 36);
    // Its note-off reaches it.
    note(&mut c, 64, false);
    let (left, _) = play(&mut e, 1024);
    assert!(left[512..].iter().all(|&x| x == 0.0), "let go");
    // Taken out: handed back to be freed, and the chain is quiet.
    c.send(Command::SetPlugin {
        track: chain_lane(0, 1),
        slot: Slot::Instrument,
        plugin: None,
    })
    .unwrap();
    note(&mut c, 64, true);
    let (left, _) = play(&mut e, 1024);
    assert!(left.iter().all(|&x| x == 0.0));
    assert!(c.collect() >= 1, "the plug-in came back");
}
