//! Effects round six (M22) through the engine's commands: Auto Shift's MIDI sidechain on an
//! audio track hearing another track's notes (MIDI From), and MPE Control's slide mapped to a
//! parameter of another device.

use ripple_engine::chain::{MacroMap, Order, RackLayout};
use ripple_engine::kinds::{auto_shift, mpe_control};
use ripple_engine::synth::SynthSettings;
use ripple_engine::{
    new, Clip, Command, Config, Controller, Engine, EventKind, MidiClip, Monitor, Note, Notes,
    Sample,
};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 4,
        clips_per_track: 4,
        max_block: 256,
        ..Config::default()
    })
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

/// The left channel of the master for `frames`, in blocks of 256.
fn play(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    while out.len() < frames {
        e.process(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

fn crossings_hz(x: &[f32]) -> f32 {
    let ups: Vec<usize> = (1..x.len())
        .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
        .collect();
    (ups.len() - 1) as f32 * 48_000.0 / (ups[ups.len() - 1] - ups[0]) as f32
}

#[test]
fn auto_shift_follows_the_notes_of_another_track() {
    let (mut e, mut c) = engine();
    // Track 0: a voice at 452 Hz (A4 + 47 cents), Auto Shift with its MIDI sidechain.
    let v: Vec<f32> = (0..96_000)
        .map(|i| 0.4 * (std::f32::consts::TAU * 452.0 * i as f32 / 48_000.0).sin())
        .collect();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, Arc::new(Sample::new(v.clone(), v))),
    })
    .unwrap();
    let s = auto_shift::AutoShiftSettings {
        retune_ms: 0.0,
        midi: true,
        ..Default::default()
    };
    put(&mut c, 0, 0, auto_shift::CODE, &s.to_floats());
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0]),
    })
    .unwrap();
    // Track 1: G4 (392 Hz) held through the second; muted, so only its notes count.
    c.send(Command::SetInstrument {
        track: 1,
        synth: Some(SynthSettings::default()),
    })
    .unwrap();
    c.send(Command::AddMidiClip {
        track: 1,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 96_000,
            notes: Arc::new(Notes::new(vec![Note {
                start: 0,
                len: 90_000,
                pitch: 67,
                velocity: 0.8,
            }])),
        },
    })
    .unwrap();
    c.send(Command::SetTrackMute {
        track: 1,
        mute: true,
    })
    .unwrap();
    c.send(Command::SetMidiFrom {
        track: 0,
        from: Some(1),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let out = play(&mut e, 72_000);
    let hz = crossings_hz(&out[24_000..72_000]);
    assert!((hz - 392.0).abs() < 4.0, "follows G4: {hz}");
}

#[test]
fn mpe_control_maps_a_slide_to_a_parameter() {
    // A held synth note with an MPE Control whose slide drives a Utility's gain (-30..0 dB).
    let level = |slide: f32| {
        let (mut e, mut c) = engine();
        c.send(Command::SetInstrument {
            track: 0,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        c.send(Command::SetTrackMonitor {
            track: 0,
            monitor: Monitor::In,
        })
        .unwrap();
        let mpe = mpe_control::MpeSettings {
            smooth_ms: 0.0,
            ..Default::default()
        };
        put(&mut c, 0, 0, mpe_control::CODE, &mpe.to_floats());
        // Utility: on, gain (dB), then the rest at rest.
        put(&mut c, 0, 1, 5, &[1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        c.send(Command::SetDeviceOrder {
            track: 0,
            order: Order::new(&[0, 1]),
        })
        .unwrap();
        let mut maps = RackLayout::default();
        maps.maps[0] = MacroMap {
            macro_index: 0,
            target: 1,
            param: 1,
            min: -30.0,
            max: 0.0,
            log: false,
            ..MacroMap::default()
        };
        maps.map_count = 1;
        c.send(Command::SetRackLayout {
            track: 0,
            slot: 0,
            layout: Box::new(maps),
        })
        .unwrap();
        c.send(Command::NoteOn {
            track: 0,
            pitch: 60,
            velocity: 0.8,
        })
        .unwrap();
        c.send(Command::Control {
            track: 0,
            kind: EventKind::NoteSlide,
            number: 60,
            value: slide,
        })
        .unwrap();
        let out = play(&mut e, 24_000);
        let tail = &out[12_000..];
        (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt()
    };
    let (up, down) = (level(1.0), level(0.0));
    let db = 20.0 * (up / down.max(1e-9)).log10();
    assert!(
        (db - 30.0).abs() < 2.0,
        "the slide moves the gain 30 dB: {db}"
    );
}
