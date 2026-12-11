//! Free device chains and racks through the engine's commands: any kind any number of times,
//! racks' parallel chains summed, automation by instance, and the same sound as the fixed
//! devices for a song that only had those.

use ripple_engine::chain::{self, Order, RackLayout, MACROS, RACK, RACK_FLOATS};
use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Envelope, Param, Sample};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 4,
        clips_per_track: 4,
        max_block: 256,
        ..Config::default()
    })
}

fn sine(freq: f32, amp: f32, frames: usize) -> Arc<Sample> {
    let v: Vec<f32> = (0..frames)
        .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin())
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

fn db(x: f32) -> f32 {
    20.0 * x.log10()
}

/// EQ numbers: on, cut, low freq, low, mid freq, mid, mid Q, high freq, high.
fn eq_bell(gain: f32) -> [f32; 9] {
    [1.0, 0.0, 120.0, 0.0, 1000.0, gain, 0.9, 8000.0, 0.0]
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

fn with_sine(c: &mut Controller) {
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, sine(1000.0, 0.1, 96_000)),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
}

/// The steady level of the track's 1 kHz sine through these devices, dB.
fn level(setup: impl FnOnce(&mut Controller)) -> f32 {
    let (mut e, mut c) = engine();
    with_sine(&mut c);
    setup(&mut c);
    let out = play(&mut e, 24_000);
    db(rms(&out[12_000..]))
}

#[test]
fn two_eqs_in_series_on_one_track_add_up() {
    let dry = level(|_| {});
    let one = level(|c| {
        put(c, 0, 0, 1, &eq_bell(6.0));
        order(c, 0, &[0]);
    });
    let two = level(|c| {
        put(c, 0, 0, 1, &eq_bell(6.0));
        put(c, 0, 5, 1, &eq_bell(6.0));
        order(c, 0, &[0, 5]);
    });
    assert!((one - dry - 6.0).abs() < 0.3, "one EQ: {}", one - dry);
    assert!((two - dry - 12.0).abs() < 0.5, "two EQs: {}", two - dry);
    // A bypassed second EQ leaves the first alone.
    let bypassed = level(|c| {
        put(c, 0, 0, 1, &eq_bell(6.0));
        let d = c.device(1, false, &eq_bell(6.0));
        c.send(Command::SetDevice {
            track: 0,
            slot: 5,
            device: d,
        })
        .unwrap();
        order(c, 0, &[0, 5]);
    });
    assert!((bypassed - one).abs() < 0.05, "{bypassed} vs {one}");
}

#[test]
fn a_racks_parallel_chains_are_summed() {
    let dry = level(|c| order(c, 0, &[]));
    let rack = |c: &mut Controller, vols: [f32; 2]| {
        let mut v = [0.0; RACK_FLOATS];
        chain::rack_defaults(&mut v);
        v[MACROS] = vols[0];
        v[MACROS + 4] = vols[1];
        put(c, 0, 0, RACK, &v);
        // Each chain a Utility at 0 dB.
        let util = [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        put(c, 0, 1, 5, &util);
        put(c, 0, 2, 5, &util);
        let mut layout = RackLayout {
            count: 2,
            ..Default::default()
        };
        layout.chains[0] = Order::new(&[1]);
        layout.chains[1] = Order::new(&[2]);
        c.send(Command::SetRackLayout {
            track: 0,
            slot: 0,
            layout: Box::new(layout),
        })
        .unwrap();
        order(c, 0, &[0]);
    };
    // Two centred chains at unity: each -3 dB (equal-power pan), summed: +3 dB.
    let both = level(|c| rack(c, [1.0, 1.0]));
    assert!((both - dry - 3.01).abs() < 0.1, "{}", both - dry);
    let one = level(|c| rack(c, [1.0, 0.0]));
    assert!((one - dry + 3.01).abs() < 0.1, "{}", one - dry);
}

#[test]
fn the_free_chain_sounds_like_the_fixed_devices_it_replaces() {
    use ripple_engine::fx::{CompSettings, EqSettings};
    let eq = EqSettings {
        on: true,
        mid_db: 4.0,
        cut: 80.0,
        ..Default::default()
    };
    let comp = CompSettings {
        on: true,
        threshold_db: -30.0,
        ratio: 4.0,
        attack_ms: 5.0,
        release_ms: 80.0,
        knee_db: 6.0,
        makeup_db: 3.0,
    };
    let render = |free: bool| {
        let (mut e, mut c) = engine();
        with_sine(&mut c);
        if free {
            put(
                &mut c,
                0,
                3,
                1,
                &[1.0, 80.0, 120.0, 0.0, 1000.0, 4.0, 0.9, 8000.0, 0.0],
            );
            put(&mut c, 0, 7, 2, &[1.0, -30.0, 4.0, 5.0, 80.0, 6.0, 3.0]);
            order(&mut c, 0, &[3, 7]);
        } else {
            c.send(Command::SetTrackEq { track: 0, eq }).unwrap();
            c.send(Command::SetTrackComp { track: 0, comp }).unwrap();
        }
        play(&mut e, 9600)
    };
    let (a, b) = (render(false), render(true));
    let worst = a
        .iter()
        .zip(&b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max);
    assert!(worst < 1e-6, "differs by {worst}");
}

#[test]
fn automation_addresses_one_instance() {
    // Two Utilities; automating the second's gain to -12 dB leaves the first alone.
    let util = [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let dry = level(|c| order(c, 0, &[]));
    let moved = level(|c| {
        put(c, 0, 0, 5, &util);
        put(c, 0, 1, 5, &util);
        order(c, 0, &[0, 1]);
        c.send(Command::SetAutomation {
            track: 0,
            param: Param::Unit { slot: 1, index: 1 },
            envelope: Some(Arc::new(Envelope::new(vec![(0, -12.0)]))),
        })
        .unwrap();
    });
    assert!((moved - dry + 12.0).abs() < 0.1, "{}", moved - dry);
    let code = Param::Unit { slot: 1, index: 1 }.index().unwrap();
    assert_eq!(
        Param::from_index(code),
        Some(Param::Unit { slot: 1, index: 1 })
    );
}

#[test]
fn the_master_runs_its_free_chain() {
    let (mut e, mut c) = engine();
    with_sine(&mut c);
    // A Utility at -6 dB on the master.
    put(
        &mut c,
        ripple_engine::MASTER_TRACK,
        0,
        5,
        &[1.0, -6.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    );
    order(&mut c, ripple_engine::MASTER_TRACK, &[0]);
    let out = play(&mut e, 24_000);
    let (mut e2, mut c2) = engine();
    with_sine(&mut c2);
    let dry = play(&mut e2, 24_000);
    let d = db(rms(&out[12_000..])) - db(rms(&dry[12_000..]));
    assert!((d + 6.0).abs() < 0.1, "{d}");
    // A slot past the pool is refused, and the device comes back to be freed.
    let before = c.status().refused();
    put(&mut c, 0, chain::SLOTS + 3, 5, &[]);
    play(&mut e, 256);
    assert_eq!(c.status().refused(), before + 1);
}
