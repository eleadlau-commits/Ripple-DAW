//! The CV set on a simulated interface (`ripple_native::sim`): the app's own audio callbacks,
//! the engine's CV devices writing through the interface's channels for devices
//! (`ripple_engine::external`), what came out captured per channel.
//!
//! - **DC accuracy**: CV Utility's offset alone, on a track with nothing else, holds output 3 at
//!   the voltage asked for within 0.1%; an input's DC passes to output 4 the same.
//! - **Clock**: CV Clock Out pulses on output 3 at 24 PPQN at 120 bpm (every 1000 frames), with
//!   the run gate on output 4.
//! - **CV Instrument**: a note held is its pitch volts (1 V an octave) and an open gate.

use ripple_engine::kinds::cv_io::VOLTS_FULL_SCALE;
use ripple_engine::kinds::{cv_clock, cv_instrument, cv_utility};
use ripple_native::sim::{self, Loopback, Options};
use ripple_native::{config, Backend, Msg};
use serde_json::json;

fn msg(v: serde_json::Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

fn options(out_channels: usize, frames: usize) -> Options {
    Options {
        block: 128,
        out_channels,
        in_channels: 2,
        real_time: false,
        capture: frames,
        ..Default::default()
    }
}

/// Plays `msgs` on a fresh backend through a simulated interface for `frames` device frames.
fn play(msgs: &[serde_json::Value], sources: Vec<Vec<f32>>, frames: usize) -> Vec<Vec<f32>> {
    let _one = sim::exclusive();
    let (mut b, engine) = Backend::new(config(512));
    for m in msgs {
        b.handle(msg(m.clone()));
    }
    let dev = Loopback::start(engine, options(6, frames), sources);
    dev.run_until(frames as u64, || b.collect());
    let (_engine, cap, _) = dev.stop();
    cap.output
}

#[test]
fn cv_utility_holds_a_dc_level_within_a_tenth_of_a_percent() {
    let s = cv_utility::CvUtilitySettings {
        offset_a: 2.5,
        out_a: 3,
        in_b: 1,
        offset_b: 0.0,
        out_b: 4,
        ..Default::default()
    };
    // Input 1 holds 0.3 (3 V) the whole time.
    let out = play(
        &[
            json!({ "type": "devices", "track": 0, "units": [{ "slot": 0, "code": cv_utility::CODE, "on": true, "floats": s.to_floats().to_vec() }], "order": [0] }),
        ],
        vec![vec![0.3; 48_000]],
        24_000,
    );
    let want = 2.5 / VOLTS_FULL_SCALE;
    let tail = &out[2][12_000..24_000];
    assert!(
        tail.iter().all(|&x| ((x - want) / want).abs() < 0.001),
        "output 3 holds {want}: {:?}",
        &tail[..4]
    );
    let tail = &out[3][12_000..24_000];
    assert!(
        tail.iter().all(|&x| ((x - 0.3) / 0.3).abs() < 0.001),
        "input 1's DC on output 4: {:?}",
        &tail[..4]
    );
    // Nothing on the main pair: CV goes only where it is sent.
    assert!(out[0][12_000..].iter().all(|&x| x == 0.0));
}

#[test]
fn cv_clock_out_pulses_at_24_ppqn_at_120_bpm() {
    let s = cv_clock::ClockOutSettings {
        out: 3,
        run: 4,
        ..Default::default()
    };
    let out = play(
        &[
            json!({ "type": "devices", "track": 0, "units": [{ "slot": 0, "code": cv_clock::CLOCK_OUT, "on": true, "floats": s.to_floats().to_vec() }], "order": [0] }),
            json!({ "type": "tempo", "bpm": 120, "beats": 4, "offset": 0 }),
            json!({ "type": "play" }),
        ],
        vec![],
        48_000,
    );
    let c = &out[2];
    let rises: Vec<usize> = (1..c.len())
        .filter(|&i| c[i] > 0.25 && c[i - 1] < 0.25)
        .collect();
    assert!(rises.len() > 40, "{} pulses", rises.len());
    assert!(
        rises.windows(2).all(|w| w[1] - w[0] == 1000),
        "a pulse every 1000 frames: {rises:?}"
    );
    // High for half of each: 500 frames at 5 V.
    let r = rises[3];
    assert!(c[r..r + 500].iter().all(|&x| (x - 0.5).abs() < 1e-6));
    assert!(c[r + 500..r + 1000].iter().all(|&x| x == 0.0));
    // The run gate is open while it plays.
    assert!((out[3][r] - 0.5).abs() < 1e-6);
}

#[test]
fn cv_instrument_holds_a_notes_pitch_and_gate() {
    let s = cv_instrument::CvInstrumentSettings {
        pitch_out: 3,
        gate_out: 4,
        ..Default::default()
    };
    let synth = json!({ "osc1": "sine", "osc2": "sine", "semis": 0, "cents": 0, "mix": 0, "sub": 0,
        "cutoff": 18000, "resonance": 0, "filterEnv": 0, "velocityFilter": 0,
        "amp": { "attack": 0, "decay": 1, "sustain": 1, "release": 1 },
        "filter": { "attack": 0, "decay": 1, "sustain": 1, "release": 1 }, "gain": 0 });
    let out = play(
        &[
            json!({ "type": "instrument", "track": 0, "synth": synth, "kind": "cvInstrument" }),
            json!({ "type": "synth3", "track": 0, "kind": cv_instrument::CODE, "floats": s.to_floats().to_vec() }),
            json!({ "type": "monitor", "track": 0, "mode": "in" }),
            // C2 (48): one octave over the zero note (C1, 36) is 1 V.
            json!({ "type": "note", "track": 0, "pitch": 48, "velocity": 0.8 }),
        ],
        vec![],
        24_000,
    );
    let want = 1.0 / VOLTS_FULL_SCALE;
    assert!(
        out[2][12_000..]
            .iter()
            .all(|&x| (x - want).abs() < want * 0.001),
        "{:?}",
        &out[2][12_000..12_004]
    );
    assert!(out[3][12_000..].iter().all(|&x| (x - 0.5).abs() < 1e-6));
}
