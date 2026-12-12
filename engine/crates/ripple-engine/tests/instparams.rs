//! The built-in instruments' parameters as parameters (M19, referee gap G1): a holder in the
//! free chain's parameter slots moves the track's instrument or a rack chain's, by automation,
//! by a rack's macro, and by the page's numbers; taking it away gives the instrument back its
//! own settings.

use ripple_engine::chain::{FreeChain, MacroMap, Order, RackLayout, INSTRUMENT_RACK, SLOTS};
use ripple_engine::instparams::{self as ip, SYNTH, SYNTH_FIELDS};
use ripple_engine::racks::{chain_lane, ChainLayout};
use ripple_engine::synth::{Adsr, SynthSettings, Wave};
use ripple_engine::{new, Command, Config, Controller, Engine, Envelope, Param};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 4,
        clips_per_track: 4,
        max_block: 256,
        ..Config::default()
    })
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

/// The synth's numbers as its holder takes them (SYNTH_FIELDS' order).
fn numbers(s: &SynthSettings) -> Vec<f32> {
    vec![
        s.cutoff,
        s.resonance,
        s.filter_env,
        s.osc2_mix,
        s.sub,
        s.osc2_cents,
        s.amp.attack_ms,
        s.amp.decay_ms,
        s.amp.sustain,
        s.amp.release_ms,
        s.filter.attack_ms,
        s.filter.decay_ms,
        s.gain_db,
    ]
}

fn play(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = Vec::new();
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    while out.len() < frames {
        e.process(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

fn db(x: &[f32]) -> f32 {
    let r = (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt();
    20.0 * r.max(1e-9).log10()
}

const GAIN: u16 = 12;

/// An armed instrument track 0 playing the sine synth, holding A3.
fn synth_track(c: &mut Controller) {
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
}

fn holder(c: &mut Controller, track: usize, slot: usize, v: &[f32]) {
    let device = c.device(SYNTH, true, v);
    assert!(device.is_some());
    c.send(Command::SetDevice {
        track,
        slot,
        device,
    })
    .unwrap();
}

#[test]
fn the_fields_match_the_holders_numbers() {
    assert_eq!(SYNTH_FIELDS[GAIN as usize], "gain");
    assert_eq!(numbers(&sine()).len(), ip::count(SYNTH));
    let chain = FreeChain::new(SLOTS);
    assert_eq!(chain.params_slot(None), SLOTS);
    assert_eq!(chain.params_slot(Some(3)), SLOTS + 4);
}

#[test]
fn automation_moves_the_tracks_synth_and_stops_cleanly() {
    let (mut e, mut c) = engine();
    synth_track(&mut c);
    let slot = SLOTS; // the track's instrument's holder
    holder(&mut c, 0, slot, &numbers(&sine()));
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[]),
    })
    .unwrap();
    c.send(Command::NoteOn {
        track: 0,
        pitch: 57,
        velocity: 1.0,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let before = db(&play(&mut e, 4096)[2048..]);
    // The synth's gain automated to -24 dB.
    let env = Arc::new(Envelope::new(vec![(0, -24.0), (480_000, -24.0)]));
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Unit {
            slot: slot as u16,
            index: GAIN,
        },
        envelope: Some(env),
    })
    .unwrap();
    let automated = db(&play(&mut e, 4096)[2048..]);
    assert!(
        (before - automated - 24.0).abs() < 0.5,
        "{before} dB, automated {automated} dB"
    );
    // New settings from the page (another knob) keep the automated gain over them.
    let mut s = sine();
    s.sub = 0.0;
    s.osc2_cents = 3.0;
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(s),
    })
    .unwrap();
    let still = db(&play(&mut e, 4096)[2048..]);
    assert!(
        (still - automated).abs() < 0.5,
        "{still} against {automated}"
    );
    // Automation off: the set gain again.
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Unit {
            slot: slot as u16,
            index: GAIN,
        },
        envelope: None,
    })
    .unwrap();
    let back = db(&play(&mut e, 4096)[2048..]);
    assert!((back - before).abs() < 0.5, "{back} against {before}");
    // Numbers set from the page are the settings' own (it sends both): set alone, they move
    // nothing over the settings.
    let mut v = numbers(&sine());
    v[GAIN as usize] = -12.0;
    c.send(Command::SetDeviceParams {
        track: 0,
        slot,
        params: Box::new(ripple_engine::chain::DeviceParams::new(true, &v)),
    })
    .unwrap();
    let set = db(&play(&mut e, 4096)[2048..]);
    assert!((set - before).abs() < 0.5, "{set}");
    // A knob dragged: the settings come alone, and are heard.
    let mut s = sine();
    s.gain_db = -6.0;
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(s),
    })
    .unwrap();
    let dragged = db(&play(&mut e, 4096)[2048..]);
    assert!((before - dragged - 6.0).abs() < 0.5, "{dragged}");
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine()),
    })
    .unwrap();
    // The holder goes: the synth's own settings.
    c.send(Command::SetDevice {
        track: 0,
        slot,
        device: None,
    })
    .unwrap();
    let gone = db(&play(&mut e, 4096)[2048..]);
    assert!((gone - before).abs() < 0.5, "{gone}");
}

#[test]
fn a_racks_macro_moves_a_chains_synth() {
    let (mut e, mut c) = engine();
    synth_track(&mut c);
    let device = c.device(INSTRUMENT_RACK, true, &[0.0; 9]);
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
    c.send(Command::SetInstrument {
        track: chain_lane(0, 0),
        synth: Some(sine()),
    })
    .unwrap();
    c.send(Command::SetChainLayout {
        track: 0,
        slot: 0,
        layout: Box::new(ChainLayout {
            count: 1,
            ..Default::default()
        }),
    })
    .unwrap();
    // Chain 0's synth's holder; macro 1 sweeps its gain from 0 to -30 dB.
    let slot = SLOTS + 1;
    holder(&mut c, 0, slot, &numbers(&sine()));
    let mut maps = RackLayout::default();
    maps.maps[0] = MacroMap {
        macro_index: 0,
        target: slot as u16,
        param: GAIN as u32,
        min: 0.0,
        max: -30.0,
        log: false,
        ..Default::default()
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
        pitch: 57,
        velocity: 1.0,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let at0 = db(&play(&mut e, 4096)[2048..]);
    let mut v = [0.0f32; 9];
    v[0] = 1.0;
    c.send(Command::SetDeviceParams {
        track: 0,
        slot: 0,
        params: Box::new(ripple_engine::chain::DeviceParams::new(true, &v)),
    })
    .unwrap();
    let at1 = db(&play(&mut e, 4096)[2048..]);
    assert!(at0 > -40.0, "the chain sounds: {at0}");
    assert!((at0 - at1 - 30.0).abs() < 0.5, "{at0} -> {at1}");
}

#[test]
fn holders_go_only_in_their_slots() {
    let (mut e, mut c) = engine();
    synth_track(&mut c);
    let before = c.status().refused();
    // A holder among the devices' slots, and a device among the holders', are refused.
    holder(&mut c, 0, 3, &numbers(&sine()));
    let device = c.device(5, true, &[1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    c.send(Command::SetDevice {
        track: 0,
        slot: SLOTS + 2,
        device,
    })
    .unwrap();
    play(&mut e, 256);
    assert_eq!(c.status().refused(), before + 2);
}
