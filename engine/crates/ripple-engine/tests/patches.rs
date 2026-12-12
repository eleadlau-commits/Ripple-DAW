//! Patch devices (Pure Data patches through libpd) in a song: an effect whose parameter is
//! automated, an instrument made and given its patch by the controller (with its holder's
//! automation), and a MIDI effect between a clip and the synth.

use ripple_engine::chain::{Order, SLOTS};
use ripple_engine::kinds::{pd_effect, pd_instrument, pd_midi};
use ripple_engine::sampler::Kind;
use ripple_engine::synth::{Adsr, SynthSettings, Wave};
use ripple_engine::{
    new, Clip, Command, Config, Controller, Engine, Envelope, MidiClip, Note, Notes, Param, Sample,
};
use ripple_pd::patch::hash_floats;
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 4,
        clips_per_track: 4,
        max_block: 256,
        ..Config::default()
    })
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

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

/// Rising zero crossings a second.
fn pitch(x: &[f32]) -> f32 {
    let ups = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f32 * 48_000.0 / x.len() as f32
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

#[test]
fn a_patchs_gain_automated_to_zero_silences_the_render() {
    let (mut e, mut c) = engine();
    let v: Vec<f32> = (0..96_000)
        .map(|i| 0.25 * (std::f32::consts::TAU * 500.0 * i as f32 / 48_000.0).sin())
        .collect();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, Arc::new(Sample::new(v.clone(), v))),
    })
    .unwrap();
    let mut f = vec![0.0; pd_effect::FLOATS];
    f[0] = 1.0;
    f[1..5].copy_from_slice(&hash_floats(ripple_pd::register(pd_effect::GAIN_PATCH)));
    f[5] = 0.5; // gain 1
    put(&mut c, 0, 0, pd_effect::CODE, &f);
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0]),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let before = play(&mut e, 24_000);
    // (The pan law takes the centre 3 dB down: 0.25 plays at 0.177.)
    assert!(peak(&before[4_000..]) > 0.17, "{}", peak(&before[4_000..]));
    // Its `gain` parameter (number 5) automated to 0 from half a second on.
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Unit { slot: 0, index: 5 },
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0), (480_000, 0.0)]))),
    })
    .unwrap();
    let after = play(&mut e, 24_000);
    assert!(peak(&after[1024..]) == 0.0, "{}", peak(&after[1024..]));
    // Back up to 2 (the top of its range).
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Unit { slot: 0, index: 5 },
        envelope: Some(Arc::new(Envelope::new(vec![(0, 1.0), (480_000, 1.0)]))),
    })
    .unwrap();
    let louder = play(&mut e, 12_000);
    assert!(peak(&louder[1024..]) > 0.34, "{}", peak(&louder[1024..]));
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

fn clip_of(c: &mut Controller, pitch: u8) {
    c.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 480_000,
            notes: Arc::new(Notes::new(vec![Note {
                start: 0,
                len: 470_000,
                pitch,
                velocity: 1.0,
            }])),
        },
    })
    .unwrap();
}

#[test]
fn a_patch_instrument_plays_its_notes_and_its_holder_moves_it() {
    let (mut e, mut c) = engine();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine()),
    })
    .unwrap();
    c.send(Command::SetInstrumentKind {
        track: 0,
        kind: Kind::named("pdInstrument"),
    })
    .unwrap();
    let mut f = Box::new([0.0f32; ripple_engine::instrument::SYNTH3_FLOATS]);
    f[..4].copy_from_slice(&hash_floats(ripple_pd::register(pd_instrument::SINE_PATCH)));
    f[4] = 0.5;
    c.send(Command::SetSynth3 {
        track: 0,
        kind: pd_instrument::CODE,
        floats: f.clone(),
    })
    .unwrap();
    clip_of(&mut c, 69);
    c.send(Command::Play).unwrap();
    let out = play(&mut e, 9_600);
    let tail = &out[2_400..];
    // Level 0.5, 3 dB down at the centre.
    assert!((peak(tail) - 0.354).abs() < 0.01, "{}", peak(tail));
    assert!((pitch(tail) - 440.0).abs() < 15.0, "{}", pitch(tail));
    // Its holder (the instrument's parameters) automates `level` to 0.
    let holder = c.device(pd_instrument::PARAMS, true, &f[..pd_instrument::FLOATS]);
    c.send(Command::SetDevice {
        track: 0,
        slot: SLOTS,
        device: holder,
    })
    .unwrap();
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[]),
    })
    .unwrap();
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Unit {
            slot: SLOTS as u16,
            index: 4,
        },
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0), (480_000, 0.0)]))),
    })
    .unwrap();
    let out = play(&mut e, 4_800);
    assert_eq!(peak(&out[1024..]), 0.0);
    // Settings that name a patch nobody registered play nothing.
    f[0] += 1.0;
    c.send(Command::SetSynth3 {
        track: 0,
        kind: pd_instrument::CODE,
        floats: f,
    })
    .unwrap();
    c.send(Command::SetAutomation {
        track: 0,
        param: Param::Unit {
            slot: SLOTS as u16,
            index: 4,
        },
        envelope: None,
    })
    .unwrap();
    let out = play(&mut e, 2_400);
    assert_eq!(peak(&out), 0.0);
}

#[test]
fn a_patch_midi_effect_moves_the_notes_on_their_way_to_the_synth() {
    let (mut e, mut c) = engine();
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine()),
    })
    .unwrap();
    let mut f = vec![0.0; pd_midi::FLOATS];
    f[0] = 1.0;
    f[1..5].copy_from_slice(&hash_floats(ripple_pd::register(pd_midi::SHIFT_PATCH)));
    f[5] = 0.5; // up an octave
    put(&mut c, 0, 0, pd_midi::CODE, &f);
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0]),
    })
    .unwrap();
    clip_of(&mut c, 57); // A3, 220 Hz
    c.send(Command::Play).unwrap();
    let out = play(&mut e, 9_600);
    let p = pitch(&out[2_400..]);
    assert!((p - 440.0).abs() < 15.0, "{p}");
}
