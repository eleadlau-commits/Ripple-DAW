//! Multiband and Mid-Side Racks through the engine's commands: an Audio Effect Rack whose numbers
//! name a split (`chain::SPLIT_AT`) feeds each chain its own band, or the mid and the side, and
//! sums them back to the input when the chains leave them alone.

use ripple_engine::chain::{self, Order, RackLayout, MACROS, RACK, RACK_FLOATS, SPLIT_AT};
use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Sample};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 2,
        clips_per_track: 2,
        max_block: 256,
        ..Config::default()
    })
}

fn sine(freq: f32, amp: f32, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin())
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.log10().max(-20.0)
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

/// A rack of `chains` chains, each a Utility at 0 dB, split by `split` (kind, bands, three
/// crossovers); `muted` chains are muted. Plays `l`/`r` through it and gives the steady output.
fn through(
    split: [f32; 5],
    chains: usize,
    muted: &[usize],
    l: Vec<f32>,
    r: Vec<f32>,
) -> (Vec<f32>, Vec<f32>) {
    let (mut e, mut c) = engine();
    let frames = l.len();
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, Arc::new(Sample::new(l, r))),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let mut v = [0.0; RACK_FLOATS];
    chain::rack_defaults(&mut v);
    for &m in muted {
        v[MACROS + 4 * m + 2] = 1.0;
    }
    v[SPLIT_AT..SPLIT_AT + 5].copy_from_slice(&split);
    put(&mut c, 0, RACK, &v);
    let util = [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let mut layout = RackLayout {
        count: chains as u8,
        ..Default::default()
    };
    for (k, chain) in layout.chains.iter_mut().take(chains).enumerate() {
        put(&mut c, 1 + k, 5, &util);
        *chain = Order::new(&[1 + k as u16]);
    }
    c.send(Command::SetRackLayout {
        track: 0,
        slot: 0,
        layout: Box::new(layout),
    })
    .unwrap();
    c.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0]),
    })
    .unwrap();
    let (mut ol, mut or) = (Vec::new(), Vec::new());
    let (mut bl, mut br) = (vec![0.0; 256], vec![0.0; 256]);
    while ol.len() < frames / 2 {
        e.process(&mut bl, &mut br);
        ol.extend_from_slice(&bl);
        or.extend_from_slice(&br);
    }
    (ol[frames / 4..].to_vec(), or[frames / 4..].to_vec())
}

fn level(split: [f32; 5], chains: usize, muted: &[usize], freq: f32) -> f32 {
    let s = sine(freq, 0.1, 48_000);
    db(rms(&through(split, chains, muted, s.clone(), s).0))
}

/// The track's level with an empty rack (it passes its sound on): the track's own pan law
/// takes 3 dB at the centre.
fn dry(freq: f32) -> f32 {
    level(PLAIN, 0, &[], freq)
}

const THREE_BANDS: [f32; 5] = [1.0, 3.0, 250.0, 2500.0, 8000.0];
const PLAIN: [f32; 5] = [0.0; 5];
const MID_SIDE: [f32; 5] = [2.0, 0.0, 0.0, 0.0, 0.0];

#[test]
fn a_multiband_rack_left_alone_is_its_input() {
    for freq in [80.0, 250.0, 1000.0, 2500.0, 9000.0] {
        let dry = dry(freq);
        let split = level(THREE_BANDS, 3, &[], freq);
        assert!((split - dry).abs() < 0.1, "{freq} Hz: {split} vs {dry}");
        // Fewer chains than bands: the bands without one pass as they are.
        let fewer = level(THREE_BANDS, 1, &[], freq);
        assert!(
            (fewer - dry).abs() < 0.1,
            "{freq} Hz, one chain: {fewer} vs {dry}"
        );
    }
    // Four bands, crossovers in any order (they are put in order).
    let four = [1.0, 4.0, 3000.0, 150.0, 900.0];
    let dry = dry(1000.0);
    assert!((level(four, 4, &[], 1000.0) - dry).abs() < 0.1);
}

#[test]
fn each_band_hears_only_its_own_range() {
    // Muting the high band takes a 9 kHz tone away and leaves 80 Hz alone; muting the low band
    // the other way round.
    let dry_low = level(THREE_BANDS, 3, &[], 80.0);
    let dry_high = level(THREE_BANDS, 3, &[], 9000.0);
    assert!(level(THREE_BANDS, 3, &[2], 9000.0) < dry_high - 30.0);
    assert!((level(THREE_BANDS, 3, &[2], 80.0) - dry_low).abs() < 0.2);
    assert!(level(THREE_BANDS, 3, &[0], 80.0) < dry_low - 30.0);
    assert!((level(THREE_BANDS, 3, &[0], 9000.0) - dry_high).abs() < 0.2);
    // A plain rack's chains are summed (constant-power pans: two centred chains +3 dB).
    let plain = level(PLAIN, 2, &[], 1000.0);
    let dry = dry(1000.0);
    assert!((plain - dry - 3.01).abs() < 0.1, "{}", plain - dry);
}

#[test]
fn a_mid_side_rack_splits_and_sums_back_exactly() {
    // The left alone: mid and side each half of it.
    let s = sine(440.0, 0.1, 48_000);
    let silent = vec![0.0; s.len()];
    let (dl, _) = through(PLAIN, 0, &[], s.clone(), silent.clone());
    let (l, r) = through(MID_SIDE, 2, &[], s.clone(), silent.clone());
    assert!((db(rms(&l)) - db(rms(&dl))).abs() < 0.05);
    assert!(rms(&r) < 1e-5, "{}", rms(&r));
    // Side muted: both sides carry the mid, half the left.
    let (l, r) = through(MID_SIDE, 2, &[1], s.clone(), silent.clone());
    assert!((db(rms(&l)) - db(rms(&dl) * 0.5)).abs() < 0.05);
    assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6));
    // Mid muted: the side, turned over on the right.
    let (l, r) = through(MID_SIDE, 2, &[0], s.clone(), silent);
    assert!((db(rms(&l)) - db(rms(&dl) * 0.5)).abs() < 0.05);
    assert!(l.iter().zip(&r).all(|(a, b)| (a + b).abs() < 1e-6));
    // A mono sound has no side.
    let (l, _) = through(MID_SIDE, 2, &[0], s.clone(), s);
    assert!(rms(&l) < 1e-5);
}
