//! Linear-phase Multiband Racks (Live 13's): the bands sum back to the input, only late, and
//! the rack reports that delay, so the engine's delay compensation keeps it in line with the
//! tracks beside it.

use ripple_engine::chain::{self, Order, RackLayout, RACK, RACK_FLOATS, SPLIT_AT};
use ripple_engine::linphase::LINEAR_LATENCY;
use ripple_engine::splitter::LINEAR_AT;
use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Sample};
use std::sync::Arc;

fn engine() -> (Engine, Controller) {
    new(Config {
        tracks: 2,
        clips_per_track: 2,
        max_block: 128,
        max_latency: 4096,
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

/// A click at 0.2 s on `track`.
fn click(c: &mut Controller, track: usize) {
    let mut v = vec![0.0f32; 48_000];
    v[9600] = 0.25;
    c.send(Command::AddClip {
        track,
        clip: Clip::whole(1, 0, Arc::new(Sample::new(v.clone(), v))),
    })
    .unwrap();
}

/// A three-band rack on track 0, linear phase or not, each band a Utility at `gains[k]` dB.
fn rack(c: &mut Controller, linear: bool, gains: [f32; 3]) {
    let mut v = [0.0; RACK_FLOATS];
    chain::rack_defaults(&mut v);
    v[SPLIT_AT..SPLIT_AT + 5].copy_from_slice(&[1.0, 3.0, 300.0, 3000.0, 9000.0]);
    v[SPLIT_AT + LINEAR_AT] = linear as u32 as f32;
    let put = |c: &mut Controller, slot: usize, code: u16, floats: &[f32]| {
        let device = c.device(code, true, floats);
        assert!(device.is_some());
        c.send(Command::SetDevice {
            track: 0,
            slot,
            device,
        })
        .unwrap();
    };
    put(c, 0, RACK, &v);
    let mut layout = RackLayout {
        count: 3,
        ..Default::default()
    };
    for (k, g) in gains.iter().enumerate() {
        put(c, 1 + k, 5, &[1.0, *g, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        layout.chains[k] = Order::new(&[1 + k as u16]);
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
}

/// Frames louder than a whisper, and where the loudest is.
fn heard(x: &[f32]) -> (usize, usize) {
    let n = x.iter().filter(|v| v.abs() > 1e-4).count();
    let at = (0..x.len())
        .max_by(|&a, &b| x[a].abs().total_cmp(&x[b].abs()))
        .unwrap();
    (n, at)
}

#[test]
fn linear_phase_bands_sum_flat_and_the_tracks_stay_aligned() {
    // A click on each track; track 0 through a linear-phase three-band rack left at 0 dB.
    let render = |linear: Option<bool>| {
        let (mut e, mut c) = engine();
        click(&mut c, 0);
        click(&mut c, 1);
        if let Some(linear) = linear {
            rack(&mut c, linear, [0.0; 3]);
        }
        c.send(Command::Play).unwrap();
        let out = play(&mut e, 24_000);
        (out, c.status().latency())
    };
    let (dry, none) = render(None);
    let (dry_n, dry_at) = heard(&dry);
    assert_eq!(dry_n, 1);
    assert_eq!(none, 0);
    let (out, late) = render(Some(true));
    assert_eq!(late as usize, LINEAR_LATENCY, "the rack reports its delay");
    let (n, at) = heard(&out);
    // Both tracks' clicks land together, one click (the bands sum back to it), late by the
    // rack's delay.
    assert_eq!(at, dry_at + LINEAR_LATENCY);
    assert_eq!(n, 1, "one click, its bands summed back exactly");
    assert!(
        (out[at] - dry[dry_at]).abs() < 1e-4,
        "{} {}",
        out[at],
        dry[dry_at]
    );
    // A Linkwitz-Riley rack has no delay: its phase smears the click over many frames.
    let (iir, late) = render(Some(false));
    assert_eq!(late, 0);
    assert!(heard(&iir).0 > 10);
}

#[test]
fn a_band_cut_takes_its_range_and_leaves_the_others_in_phase() {
    // The middle band down 60 dB: a click loses its middle; what is left of the low and high
    // bands is still symmetric about the click (linear phase).
    let (mut e, mut c) = engine();
    click(&mut c, 0);
    rack(&mut c, true, [0.0, -60.0, 0.0]);
    c.send(Command::Play).unwrap();
    let out = play(&mut e, 24_000);
    let (_, at) = heard(&out);
    for k in 1..400 {
        let (a, b) = (out[at - k], out[at + k]);
        assert!((a - b).abs() < 1e-4, "{k}: {a} {b}");
    }
}
