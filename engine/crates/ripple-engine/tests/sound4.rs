//! Round four through the engine: modulators moving another device by their mappings, a
//! Hybrid Reverb's own impulse response, and the new instruments playing from a MIDI clip.

use ripple_engine::chain::{MacroMap, Order, RackLayout};
use ripple_engine::hybrid::{HybridSettings, IrKind};
use ripple_engine::instrument::SYNTH3_FLOATS;
use ripple_engine::modulators::{LfoSettings, LFO};
use ripple_engine::sampler::Kind;
use ripple_engine::{
    kinds::hybrid, new, Clip, Command, Config, Controller, Engine, MidiClip, Note, Notes, Sample,
    RETURNS,
};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        max_block: 128,
        tracks: 2,
        clips_per_track: 2,
        queue: 256,
        record_buffer: 4096,
        max_latency: 0,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    })
}

/// Runs `blocks` blocks; each block's peak (left).
fn peaks(engine: &mut Engine, ctl: &mut Controller, blocks: usize) -> Vec<f32> {
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    (0..blocks)
        .map(|_| {
            engine.process(&mut l, &mut r);
            ctl.collect();
            l.iter().fold(0.0f32, |m, x| m.max(x.abs()))
        })
        .collect()
}

fn dc(level: f32) -> Arc<Sample> {
    Arc::new(Sample::new(vec![level; 480_000], vec![level; 480_000]))
}

#[test]
fn an_lfo_moves_a_utilitys_gain_through_its_mapping() {
    for on in [true, false] {
        let (mut engine, mut ctl) = engine();
        ctl.send(Command::AddClip {
            track: 0,
            clip: Clip::whole(1, 0, dc(0.25)),
        })
        .unwrap();
        let lfo = LfoSettings {
            on,
            wave: 1,
            hz: 4.0,
            ..Default::default()
        };
        let utility = [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        for (slot, code, v) in [(0, LFO, &lfo.to_floats()[..]), (1, 5, &utility[..])] {
            let device = ctl.device(code, true, v);
            ctl.send(Command::SetDevice {
                track: 0,
                slot,
                device,
            })
            .unwrap();
        }
        ctl.send(Command::SetDeviceOrder {
            track: 0,
            order: Order::new(&[0, 1]),
        })
        .unwrap();
        // The LFO sweeps the utility's gain between -24 and +6 dB.
        let mut layout = RackLayout::default();
        layout.maps[0] = MacroMap {
            macro_index: 0,
            target: 1,
            param: 1,
            min: -24.0,
            max: 6.0,
            log: false,
            ..Default::default()
        };
        layout.map_count = 1;
        ctl.send(Command::SetRackLayout {
            track: 0,
            slot: 0,
            layout: Box::new(layout),
        })
        .unwrap();
        ctl.send(Command::Play).unwrap();
        let p = peaks(&mut engine, &mut ctl, 375);
        let (lo, hi) = p[20..]
            .iter()
            .fold((f32::MAX, 0.0f32), |(a, b), x| (a.min(*x), b.max(*x)));
        if on {
            // 30 dB between its ends (the utility glides, so a little less).
            assert!(hi > 20.0 * lo && hi > 0.1, "it swings: {lo}..{hi}");
        } else {
            // Off, it moves nothing: the utility's own 0 dB.
            assert!(hi - lo < 0.01 * hi, "{lo}..{hi}");
        }
    }
}

#[test]
fn a_hybrid_reverb_plays_its_own_impulse_response() {
    let (mut engine, mut ctl) = engine();
    let mut click = vec![0.0f32; 48_000];
    click[0] = 1.0;
    ctl.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, Arc::new(Sample::new(click.clone(), click))),
    })
    .unwrap();
    let v = hybrid::hybrid_floats(&HybridSettings {
        on: true,
        kind: IrKind::User,
        predelay_ms: 0.0,
        mix: 1.0,
        ..Default::default()
    });
    let device = ctl.device(hybrid::CODE, true, &v);
    ctl.send(Command::SetDevice {
        track: 0,
        slot: 0,
        device,
    })
    .unwrap();
    ctl.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0]),
    })
    .unwrap();
    // Before its response comes it is silent; a response with a tap at 50 ms.
    let mut ir = vec![0.0f32; 9600];
    ir[2400] = 1.0;
    ctl.device_ir(0, 0, &Sample::new(ir.clone(), ir)).unwrap();
    ctl.send(Command::Play).unwrap();
    let p = peaks(&mut engine, &mut ctl, 60);
    let at = p
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap()
        .0;
    // 50 ms is block 18 (and a hop late, with no pre-delay to take it from).
    assert!((18..=20).contains(&at), "the tap lands in block {at}");
    // New settings that don't leave User keep the response.
    let v2 = hybrid::hybrid_floats(&HybridSettings {
        on: true,
        kind: IrKind::User,
        decay: 4.0,
        mix: 1.0,
        ..Default::default()
    });
    ctl.send(Command::SetDeviceParams {
        track: 0,
        slot: 0,
        params: Box::new(ripple_engine::chain::DeviceParams::new(true, &v2)),
    })
    .unwrap();
    ctl.send(Command::Seek(0)).unwrap();
    let p = peaks(&mut engine, &mut ctl, 60);
    assert!(p[10..30].iter().any(|x| *x > 0.01), "still its response");
}

#[test]
fn the_new_instruments_play_from_a_clip() {
    for (kind, k) in [
        (6u8, Kind::named("analog")),
        (7, Kind::named("electric")),
        (1, Kind::Sampler),
    ] {
        let (mut engine, mut ctl) = engine();
        ctl.send(Command::SetInstrument {
            track: 0,
            synth: Some(ripple_engine::synth::SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::SetInstrumentKind { track: 0, kind: k })
            .unwrap();
        let mut floats = Box::new([0.0f32; SYNTH3_FLOATS]);
        let v: Vec<f32> = match kind {
            6 => ripple_engine::analog::AnalogSettings::default()
                .to_floats()
                .to_vec(),
            7 => ripple_engine::electric::ElectricSettings::default()
                .to_floats()
                .to_vec(),
            _ => {
                let mut s = ripple_engine::sampler::SimplerSettings {
                    mode: ripple_engine::sampler::SimplerMode::Slice,
                    count: 4,
                    ..Default::default()
                };
                for (i, st) in s.starts.iter_mut().enumerate().take(4) {
                    *st = i as f32 / 4.0;
                }
                ctl.send(Command::SetSamplerSample {
                    track: 0,
                    sample: Some(dc(0.3)),
                })
                .unwrap();
                s.to_floats().to_vec()
            }
        };
        floats[..v.len()].copy_from_slice(&v);
        ctl.send(Command::SetSynth3 {
            track: 0,
            kind,
            floats,
        })
        .unwrap();
        ctl.send(Command::AddMidiClip {
            track: 0,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: 48_000,
                notes: Arc::new(Notes::new(vec![Note {
                    start: 0,
                    len: 24_000,
                    pitch: 37,
                    velocity: 0.9,
                }])),
            },
        })
        .unwrap();
        ctl.send(Command::Play).unwrap();
        let p = peaks(&mut engine, &mut ctl, 100);
        let top = p.iter().fold(0.0f32, |m, x| m.max(*x));
        assert!(top > 0.02 && top < 2.0, "kind {kind}: {top}");
        assert_eq!(ctl.status().refused(), 0);
    }
}
