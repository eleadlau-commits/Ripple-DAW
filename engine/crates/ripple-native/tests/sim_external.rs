//! The External Audio Effect and External Instrument on simulated hardware:
//!
//! - **The effect's ping** on the virtual interface (`sim::Loopback`, the app's own callback)
//!   with a cable from outputs 3/4 through outboard gear back into inputs 3/4: the round trip it
//!   measures is the driver's two latencies plus the gear's, to the frame.
//! - **Delay compensation**: with that latency saved, a click through the hardware and the same
//!   click inverted on a dry track cancel on the master (they land on one frame).
//! - **The instrument's ping**: a simulated hardware synth answers each note-on a set number of
//!   frames later; the ping finds that time, and a clip's note goes out stamped with its frame.
//!
//! The bus is one per process, so the tests take turns (`sim::exclusive`).

use ripple_engine::external::{self, key_floats, key_of, port_key, Io, PING_FAILED};
use ripple_native::external::Interface;
use ripple_native::sim::{self, Cable, Loopback, Options};
use ripple_native::{config, Backend, Msg};
use serde_json::{json, Value};

fn msg(v: Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

/// An External Audio Effect's numbers: out 3/4, back from 3/4.
fn fx_floats(latency: usize, key: u32) -> Vec<f32> {
    let k = key_floats(key);
    vec![
        1.0,
        2.0,
        1.0,
        2.0,
        1.0,
        0.0,
        0.0,
        1.0,
        0.0,
        latency as f32,
        k[0],
        k[1],
    ]
}

fn fx_message(track: usize, floats: Vec<f32>) -> Value {
    json!({ "type": "devices", "track": track, "units": [{ "slot": 0, "code": 69, "on": true, "floats": floats }], "order": [0] })
}

/// Waits for the meter of `key` to report ping `ping`; its result.
fn ping_result(dev: &Loopback, b: &mut Backend, key: u32, ping: u32) -> i32 {
    let until = dev.frames() + 96_000;
    loop {
        let bus = external::bus().expect("the interface opened the bus");
        if let Some(m) = bus.find_meter(key) {
            let (p, r) = m.last_ping();
            if p == ping {
                return r;
            }
        }
        assert!(dev.frames() < until, "the ping finished");
        dev.run_until(dev.frames() + 1024, || b.collect());
    }
}

#[test]
fn the_effects_ping_measures_the_round_trip_and_delay_compensation_lines_it_up() {
    let _one = sim::exclusive();
    let gear = 500; // the outboard gear's own delay, frames
    let (block, lin, lout) = (128u32, 128 + 37, 128 + 61);
    let want = (gear + lin + lout) as i32;
    let key = key_of("fx-sim");
    let (mut b, engine) = Backend::new(config(512));
    // A click on track 0 (through the hardware) and the same click inverted on track 1 (dry).
    let click = 60_000u64;
    let mut pos = vec![0.0f32; 4800];
    pos[0] = 0.5;
    let neg: Vec<f32> = pos.iter().map(|x| -x).collect();
    let a = b.add_sample(pos.clone(), pos);
    let c = b.add_sample(neg.clone(), neg);
    for m in [
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": a, "start": click, "len": 4800 }),
        json!({ "type": "clip", "track": 1, "clip": 2, "sample": c, "start": click, "len": 4800 }),
        fx_message(0, fx_floats(0, key)),
    ] {
        b.handle(msg(m));
    }
    let o = Options {
        block,
        in_latency: lin,
        out_latency: lout,
        out_channels: 4,
        in_channels: 4,
        real_time: false,
        capture: 200_000,
        cables: vec![
            Cable {
                out: 2,
                inp: 2,
                delay: gear as usize,
                gain: 1.0,
            },
            Cable {
                out: 3,
                inp: 3,
                delay: gear as usize,
                gain: 1.0,
            },
        ],
        ..Default::default()
    };
    let dev = Loopback::start(engine, o, vec![]);
    dev.run_until(4096, || b.collect());
    // Ping, stopped (the device hears its return whether the song plays or not).
    b.handle(msg(
        json!({ "type": "externalping", "key": key, "ping": 1 }),
    ));
    let got = ping_result(&dev, &mut b, key, 1);
    println!("ping: {got} frames (want {want})");
    assert!((got - want).abs() <= 1, "measured {got}, set {want}");

    // Saved as its latency, the click through the hardware lands with the dry one.
    b.handle(msg(fx_message(0, fx_floats(got as usize, key))));
    dev.run_until(dev.frames() + 4096, || b.collect());
    let start = dev.frames();
    b.handle(msg(json!({ "type": "seek", "frame": 0 })));
    b.handle(msg(json!({ "type": "play" })));
    dev.run_until(start + click + 3 * want as u64 + 8192, || b.collect());
    b.handle(msg(json!({ "type": "stop" })));
    let (_, cap, _) = dev.stop();
    let master = &cap.output[0];
    let sent = &cap.output[2];
    let s_at = sim::onset(sent, start as usize, 0.2).expect("the click went out to 3/4");
    let loud = master[start as usize..]
        .iter()
        .fold(0.0f32, |m, x| m.max(x.abs()));
    println!("sent at device frame {s_at}; master's loudest after: {loud}");
    assert!(
        loud < 1e-3,
        "the hardware's click and the dry one cancel ({loud})"
    );
}

/// A synth on the bus: answers each note-on on input channel 2 `delay` frames after the frame
/// it was stamped with. Drives the engine and the bus by hand (sample-exact, no driver).
#[test]
fn the_instruments_ping_times_the_attack_and_notes_go_out_on_their_frames() {
    let _one = sim::exclusive();
    let delay = 777u64;
    let n = 128usize;
    let port = port_key("Sim Synth");
    let key = key_of("inst-sim");
    let (mut b, mut engine) = Backend::new(config(512));
    engine.set_interface(true);
    let io = Interface::open(4, 2);
    let synth = json!({ "osc1": "saw", "osc2": "square", "semis": 0, "cents": 0, "mix": 0.5, "sub": 0, "cutoff": 2000, "resonance": 0.2, "filterEnv": 0.5, "velocityFilter": 0.3, "amp": { "attack": 1, "decay": 200, "sustain": 0.7, "release": 300 }, "filter": { "attack": 5, "decay": 300, "sustain": 0.3, "release": 300 }, "gain": -6 });
    let floats = |latency: u64| {
        let p = key_floats(port);
        let k = key_floats(key);
        json!([p[0], p[1], 3, 2, 1, 0, latency, k[0], k[1]])
    };
    b.handle(msg(
        json!({ "type": "instrument", "track": 0, "synth": synth, "kind": "externalInstrument" }),
    ));
    b.handle(msg(
        json!({ "type": "synth3", "track": 0, "kind": 18, "floats": floats(0) }),
    ));
    let mut planar = vec![0.0f32; 4 * n];
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut clicks: Vec<u64> = Vec::new();
    let mut notes: Vec<(u64, Vec<u8>)> = Vec::new();
    let bus = io.bus();
    let mut step = |engine: &mut ripple_engine::Engine,
                    b: &mut Backend,
                    clicks: &mut Vec<u64>,
                    notes: &mut Vec<(u64, Vec<u8>)>| {
        let f0 = engine.clock();
        planar.fill(0.0);
        for &c in clicks.iter() {
            for ch in 2..4 {
                if (f0..f0 + n as u64).contains(&c) {
                    planar[ch * n + (c - f0) as usize] = 0.5;
                }
            }
        }
        io.before(f0, &planar, 4, n);
        let input = ripple_engine::Input {
            data: &planar,
            channels: 4,
            frames: n,
        };
        engine.process_with_input(input, &mut l, &mut r);
        while let Some(m) = bus.pop_midi() {
            assert_eq!(m.port, port);
            if m.bytes[0] & 0xF0 == 0x90 && m.bytes[2] > 0 {
                clicks.push(m.frame + delay);
            }
            notes.push((m.frame, m.bytes().to_vec()));
        }
        b.collect();
    };
    for _ in 0..8 {
        step(&mut engine, &mut b, &mut clicks, &mut notes);
    }
    b.handle(msg(
        json!({ "type": "externalping", "key": key, "ping": 1 }),
    ));
    let mut got = None;
    for _ in 0..400 {
        step(&mut engine, &mut b, &mut clicks, &mut notes);
        if let Some(m) = bus.find_meter(key) {
            let (p, r) = m.last_ping();
            if p == 1 {
                got = Some(r);
                break;
            }
        }
    }
    let got = got.expect("the ping finished");
    assert_ne!(got, PING_FAILED);
    assert_eq!(
        got as u64, delay,
        "the attack came back {delay} frames after its note"
    );
    // The ping's note on channel 4 (status 0x93), then its note-off.
    assert_eq!(notes[0].1, vec![0x93, 60, 100]);
    assert!(notes.iter().any(|(_, m)| m == &vec![0x83, 60, 0]));

    // A clip's note goes out stamped with the engine frame it plays on.
    notes.clear();
    b.handle(msg(
        json!({ "type": "midi", "track": 0, "clip": 3, "start": 1000, "len": 48000, "notes": [[0, 4800, 64, 0.5]] }),
    ));
    b.handle(msg(json!({ "type": "seek", "frame": 0 })));
    step(&mut engine, &mut b, &mut clicks, &mut notes);
    let played_from = engine.clock();
    b.handle(msg(json!({ "type": "play" })));
    for _ in 0..40 {
        step(&mut engine, &mut b, &mut clicks, &mut notes);
    }
    let on = notes
        .iter()
        .find(|(_, m)| m[0] == 0x93 && m[1] == 64)
        .expect("the clip's note went out");
    assert_eq!(on.1[2], 64, "velocity 0.5");
    assert_eq!(on.0, played_from + 1000, "on its frame");
    // Its latency saved: delay compensation counts it.
    b.handle(msg(
        json!({ "type": "synth3", "track": 0, "kind": 18, "floats": floats(delay) }),
    ));
    for _ in 0..4 {
        step(&mut engine, &mut b, &mut clicks, &mut notes);
    }
    assert_eq!(b.engine_status().latency(), delay as u32);
    drop(io);
    assert!(Io::at(0, true).bus().is_none(), "closed with the interface");
}
