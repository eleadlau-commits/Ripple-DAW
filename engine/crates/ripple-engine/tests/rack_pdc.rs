//! Delay compensation inside racks: a chain whose effects are late (a look-ahead limiter) and
//! the chains beside it still sum sample-aligned, in an Audio Effect Rack and an Instrument
//! Rack, as in Live.

use ripple_engine::chain::{self, Order, RackLayout, INSTRUMENT_RACK, RACK, RACK_FLOATS};
use ripple_engine::racks::{chain_lane, ChainLayout};
use ripple_engine::synth::{Adsr, SynthSettings, Wave};
use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Sample};
use std::sync::Arc;

/// The Limiter's numbers: on, no drive, a 0 dB ceiling (nothing here reaches it), release.
const LIMITER: [f32; 4] = [1.0, 0.0, 0.0, 100.0];

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 2,
        clips_per_track: 2,
        max_block: 128,
        // Room for the limiter to look ahead (master::LOOKAHEAD).
        max_latency: 256,
        ..Config::default()
    })
}

fn play(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    while out.len() < frames {
        e.process(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

fn put(c: &mut Controller, slot: usize, code: u16, floats: &[f32]) {
    let device = c.device(code, true, floats);
    assert!(device.is_some(), "kind {code}");
    c.send(Command::SetDevice {
        track: 0,
        slot,
        device,
    })
    .unwrap();
}

fn order(c: &mut Controller, entries: &[u16]) {
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(entries),
    })
    .unwrap();
}

/// Frames louder than a whisper, and where the loudest is.
fn heard(x: &[f32]) -> (usize, usize) {
    let n = x.iter().filter(|v| v.abs() > 1e-5).count();
    let at = (0..x.len())
        .max_by(|&a, &b| x[a].abs().total_cmp(&x[b].abs()))
        .unwrap();
    (n, at)
}

#[test]
fn an_audio_effect_rack_with_a_limiter_in_one_chain_stays_aligned() {
    // A click at 0.2 s through a rack of two chains: a limiter, and nothing (dry).
    let render = |limiter: bool| {
        let (mut e, mut c) = engine();
        let mut v = vec![0.0f32; 48_000];
        v[9600] = 0.25;
        c.send(Command::AddClip {
            track: 0,
            clip: Clip::whole(1, 0, Arc::new(Sample::new(v.clone(), v))),
        })
        .unwrap();
        let mut floats = [0.0; RACK_FLOATS];
        chain::rack_defaults(&mut floats);
        put(&mut c, 0, RACK, &floats);
        put(&mut c, 1, 13, &LIMITER);
        let mut layout = RackLayout {
            count: 2,
            ..Default::default()
        };
        layout.chains[0] = Order::new(if limiter { &[1] } else { &[] });
        layout.chains[1] = Order::new(&[]);
        c.send(Command::SetRackLayout {
            track: 0,
            slot: 0,
            layout: Box::new(layout),
        })
        .unwrap();
        order(&mut c, &[0]);
        c.send(Command::Play).unwrap();
        play(&mut e, 24_000)
    };
    let dry = render(false);
    let (dry_n, dry_at) = heard(&dry);
    assert_eq!(dry_n, 1, "the click alone");
    let out = render(true);
    let (n, at) = heard(&out);
    assert_eq!(n, 1, "one click, not two a limiter's look-ahead apart");
    assert_eq!(
        at,
        dry_at + 64,
        "the whole rack late by the look-ahead (the track compensates)"
    );
    assert!(
        (out[at] - dry[dry_at]).abs() < 1e-6,
        "both chains in it, at full"
    );
}

fn sine() -> SynthSettings {
    SynthSettings {
        osc1: Wave::Sine,
        osc2_mix: 0.0,
        cutoff: 18_000.0,
        filter_env: 0.0,
        gain_db: 0.0,
        amp: Adsr {
            attack_ms: 0.1,
            decay_ms: 10.0,
            sustain: 1.0,
            release_ms: 5.0,
        },
        ..SynthSettings::default()
    }
}

#[test]
fn an_instrument_rack_with_a_limiter_in_one_chain_stays_aligned() {
    // Two chains play the same sine; the first runs a limiter. Aligned, both together are
    // twice the first alone (the second muted); unaligned they comb.
    let render = |mute_second: bool| {
        let (mut e, mut c) = engine();
        c.send(Command::SetInstrument {
            track: 0,
            synth: Some(sine()),
        })
        .unwrap();
        c.send(Command::SetTrackArm {
            track: 0,
            arm: true,
        })
        .unwrap();
        put(&mut c, 0, INSTRUMENT_RACK, &[]);
        put(&mut c, 1, 13, &LIMITER);
        order(&mut c, &[0]);
        for ch in 0..2 {
            c.send(Command::SetInstrument {
                track: chain_lane(0, ch),
                synth: Some(sine()),
            })
            .unwrap();
        }
        let mut l = ChainLayout {
            count: 2,
            ..Default::default()
        };
        l.chains[0].order = Order::new(&[1]);
        l.chains[1].mute = mute_second;
        c.send(Command::SetChainLayout {
            track: 0,
            slot: 0,
            layout: Box::new(l),
        })
        .unwrap();
        c.send(Command::NoteOn {
            track: 0,
            pitch: 69,
            velocity: 0.3,
        })
        .unwrap();
        play(&mut e, 8192)
    };
    let one = render(true);
    let both = render(false);
    let peak = one.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.02 && peak < 0.9, "{peak}");
    let worst = one
        .iter()
        .zip(&both)
        .map(|(a, b)| (2.0 * a - b).abs())
        .fold(0.0, f32::max);
    assert!(
        worst < 1e-4 * peak.max(1.0),
        "the chains comb: {worst} off (peak {peak})"
    );
}
