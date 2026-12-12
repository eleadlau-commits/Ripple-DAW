//! A grid controller's pad pressure through the desktop app's own MIDI input path
//! ([`MidiInputs::feed`]): Push sends polyphonic aftertouch numbered by the pad, and a pad held
//! down plays a note of the page's table (`surfacepads`), so its pressure goes to that note.

use ripple_engine::SAMPLE_RATE;
use ripple_native::audio::Shared;
use ripple_native::midi::MidiInputs;
use ripple_native::sim::{self, Loopback, MidiPort, Options, Timed};
use ripple_native::{config, Backend, Msg};
use serde_json::json;
use std::sync::{Arc, Mutex};

fn msg(v: serde_json::Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

#[test]
fn a_held_pads_pressure_reaches_the_note_it_plays() {
    use ripple_engine::EventKind;
    let _one = sim::exclusive();
    let (mut b, engine) = Backend::new(config(512));
    let output = "MIDIOUT2 (Ableton Push 2)";
    let input = "MIDIIN2 (Ableton Push 2)";
    let taken: Vec<_> = (36..100)
        .map(|n| json!({ "type": "note", "channel": -1, "number": n, "device": input }))
        .collect();
    for m in [
        json!({ "type": "arm", "track": 0, "on": true }),
        json!({ "type": "miditargets", "tracks": [] }),
        json!({ "type": "midimapped", "ccs": [], "notes": [], "maps": taken }),
        json!({ "type": "surfacepads", "device": output, "pads": [[36, 48], [37, 50]], "tracks": [0] }),
    ] {
        b.handle(msg(m));
    }
    let shared = Arc::new(Shared::default());
    type Controls = Arc<Mutex<Vec<(EventKind, u8, f32)>>>;
    let controls: Controls = Default::default();
    let c = controls.clone();
    let midi = MidiInputs::new(
        b.live_input().expect("the live input"),
        b.midi_targets(),
        b.midi_mapped(),
        shared.clone(),
        Box::new(|_, _, _, _, _| {}),
        Box::new(move |_, _, kind, number, value| c.lock().unwrap().push((kind, number, value))),
    );
    midi.set_pads(b.surface_pads());
    let o = Options {
        in_channels: 0,
        capture: SAMPLE_RATE as usize,
        ..Options::at(128)
    };
    let dev = Loopback::start_with(engine, o, vec![], shared.clone());
    dev.run_until(SAMPLE_RATE as u64 / 20, || b.collect());
    // Pad 36 (the note 48) pressed, then pressed harder; pad 37 pressed without being held.
    let script = [
        Timed::new(0, &[0x90, 36, 100]),
        Timed::new(50_000, &[0xa0, 36, 90]),
        Timed::new(100_000, &[0xa0, 37, 40]),
        Timed::new(150_000, &[0x80, 36, 0]),
    ];
    let start = dev.frames();
    MidiPort::open(input).play(&midi, &script);
    dev.run_until(start + SAMPLE_RATE as u64 / 4, || b.collect());
    dev.stop();
    let got = controls.lock().unwrap().clone();
    let pressure: Vec<_> = got
        .iter()
        .filter(|x| x.0 == EventKind::NotePressure)
        .collect();
    assert_eq!(pressure.len(), 2, "{got:?}");
    assert_eq!(pressure[0].1, 48, "the held pad's pressure is its note's");
    assert!((pressure[0].2 - 90.0 / 127.0).abs() < 1e-6);
    assert_eq!(pressure[1].1, 37, "a pad not held stays its own number");
}
