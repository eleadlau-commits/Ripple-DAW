//! Effects round two as free-chain kinds: each runs from the chain, a Vocoder hears the track
//! sidechain it names as its carrier (each instance its own), and a Hybrid Reverb's impulse response follows its
//! settings (the controller sends new buffers ahead of them).

use ripple_engine::chain::{DeviceParams, Order};
use ripple_engine::echo::EchoSettings;
use ripple_engine::hybrid::HybridSettings;
use ripple_engine::kinds::{drum_buss, echo, hybrid, roar, shifter, vocoder};
use ripple_engine::vocoder::{Carrier, VocoderSettings};
use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Sample, Tap};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 4,
        clips_per_track: 4,
        max_block: 256,
        ..Config::default()
    })
}

fn noise(frames: usize, amp: f32) -> Arc<Sample> {
    let mut x: u32 = 0x1234_5678;
    let v: Vec<f32> = (0..frames)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            amp * ((x as f32 / u32::MAX as f32) * 2.0 - 1.0)
        })
        .collect();
    Arc::new(Sample::new(v.clone(), v))
}

fn play(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    while out.len() < frames {
        e.process(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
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

fn clip(c: &mut Controller, track: usize, sample: Arc<Sample>) {
    c.send(Command::AddClip {
        track,
        clip: Clip::whole(1, 0, sample),
    })
    .unwrap();
}

#[test]
fn every_kind_runs_from_the_chain() {
    let kinds: [(u16, Vec<f32>); 6] = [
        (
            echo::CODE,
            echo::echo_floats(&EchoSettings {
                on: true,
                ..Default::default()
            })
            .to_vec(),
        ),
        (drum_buss::CODE, {
            let mut v = drum_buss::drum_buss_floats(&Default::default());
            v[0] = 1.0;
            v.to_vec()
        }),
        (roar::CODE, {
            let mut v = roar::roar_floats(&Default::default());
            v[0] = 1.0;
            v.to_vec()
        }),
        (shifter::CODE, {
            let mut v = shifter::shifter_floats(&Default::default());
            v[0] = 1.0;
            v.to_vec()
        }),
        (vocoder::CODE, {
            let mut v = vocoder::vocoder_floats(&Default::default(), None);
            v[0] = 1.0;
            v.to_vec()
        }),
        (hybrid::CODE, {
            let mut v = hybrid::hybrid_floats(&Default::default());
            v[0] = 1.0;
            v.to_vec()
        }),
    ];
    for (code, v) in kinds {
        let (mut e, mut c) = engine();
        clip(&mut c, 0, noise(24_000, 0.2));
        // Twice: any kind any number of times.
        put(&mut c, 0, 3, code, &v);
        put(&mut c, 0, 9, code, &v);
        order(&mut c, 0, &[3, 9]);
        c.send(Command::Play).unwrap();
        let out = play(&mut e, 24_000);
        assert!(out.iter().all(|x| x.is_finite()), "kind {code}");
        assert!(rms(&out[4_000..]) > 1e-3, "kind {code} passes sound");
    }
}

/// A Vocoder's numbers with an external carrier, all wet: sidechain `key`.
fn vocoder(key: Option<usize>) -> Vec<f32> {
    vocoder::vocoder_floats(
        &VocoderSettings {
            on: true,
            carrier: Carrier::External,
            mix: 1.0,
            ..Default::default()
        },
        key,
    )
    .to_vec()
}

/// Track 0 (noise, the modulator) through Vocoders each hearing sidechain `key`; sidechain 0
/// hears silent track 1, sidechain 3 track 2 (noise).
fn vocoded(keys: &[Option<usize>]) -> f32 {
    let (mut e, mut c) = engine();
    clip(&mut c, 0, noise(48_000, 0.2));
    clip(&mut c, 2, noise(48_000, 0.2));
    for (key, source) in [(0, 1), (3, 2)] {
        c.send(Command::SetSidechainSource {
            track: 0,
            key,
            index: 0,
            source: Some(source),
            // Before the carrier tracks' faders: they are muted below.
            tap: Tap::PostFx,
        })
        .unwrap();
    }
    for (i, k) in keys.iter().enumerate() {
        put(&mut c, 0, i, vocoder::CODE, &vocoder(*k));
    }
    order(&mut c, 0, &(0..keys.len() as u16).collect::<Vec<_>>());
    c.send(Command::Play).unwrap();
    // The master hears all three tracks; mute the carriers' own sound.
    for t in [1, 2] {
        c.send(Command::SetTrackMute {
            track: t,
            mute: true,
        })
        .unwrap();
    }
    let out = play(&mut e, 24_000);
    rms(&out[8_000..])
}

#[test]
fn each_vocoder_hears_the_carrier_it_picks() {
    let silent = vocoded(&[Some(0)]);
    let loud = vocoded(&[Some(3)]);
    // A sidechain with no sources is no carrier: the Vocoder falls back to noise.
    let unkeyed = vocoded(&[Some(1)]);
    assert!(unkeyed > 1e-3, "no sources: its own noise: {unkeyed}");
    assert!(silent < 1e-4, "a silent carrier makes no sound: {silent}");
    assert!(loud > 1e-3, "a noise carrier is heard: {loud}");
    // Two on one track, each with its own: the second hears noise.
    let both = vocoded(&[Some(3), Some(0)]);
    assert!(both < 1e-4, "the second hears the silent one: {both}");
    let swapped = vocoded(&[Some(0), Some(3)]);
    assert!(swapped < 1e-4, "silence in, nothing to shape: {swapped}");
    let pair = vocoded(&[Some(3), Some(3)]);
    assert!(pair > 1e-4, "both on the noise: {pair}");
}

/// What a Hybrid Reverb on track 0 rings with, 1 to 1.5 s after a short burst, its decay set
/// to `first` and then to `then` (new settings).
fn ring(first: f32, then: f32) -> f32 {
    let (mut e, mut c) = engine();
    clip(&mut c, 0, noise(2_400, 0.3));
    let h = |decay| {
        hybrid::hybrid_floats(&HybridSettings {
            on: true,
            decay,
            mix: 1.0,
            ..Default::default()
        })
    };
    put(&mut c, 0, 0, hybrid::CODE, &h(first));
    order(&mut c, 0, &[0]);
    play(&mut e, 512);
    c.send(Command::SetDeviceParams {
        track: 0,
        slot: 0,
        params: Box::new(DeviceParams::new(true, &h(then))),
    })
    .unwrap();
    play(&mut e, 512);
    c.send(Command::Play).unwrap();
    let out = play(&mut e, 72_000);
    c.collect();
    rms(&out[48_000..72_000])
}

#[test]
fn a_hybrid_reverbs_response_follows_its_decay() {
    let short = ring(0.3, 0.3);
    let long = ring(0.3, 5.0);
    assert!(short < 1e-5, "a short room is quiet a second on: {short}");
    assert!(long > 1e-4, "the new response rings on: {long}");
}
