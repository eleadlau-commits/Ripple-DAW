//! Linear tempo ramps are exact: the tempo map integrates them in closed form, so a long song
//! full of ramps puts its bars where the arithmetic says, to the sample, with no drift.
//!
//! The reference song (4 minutes, 4/4 with eight bars of 3/4): 90 bpm gliding to 140 over the
//! first 16 bars, steady, gliding down to 100, steady, gliding up to 128 at beat 448, then
//! steady to the end. A ramp's tempo changes by k bpm a beat, so a beat x into it falls
//! (60/k)·ln(1 + k·x/bpm) seconds after its start.

use ripple_engine::{new, Command, Config, TempoMap, SAMPLE_RATE};
use std::sync::Arc;

const POINTS: [(f64, f64, bool); 6] = [
    (0.0, 90.0, true),
    (64.0, 140.0, false),
    (128.0, 140.0, true),
    (256.0, 100.0, false),
    (320.0, 100.0, true),
    (448.0, 128.0, false),
];
/// Bars 33..40 (index 32..39) in 3/4, back to 4/4 at bar 41.
const METERS: [(u32, u32); 3] = [(0, 4), (32, 3), (40, 4)];

fn map() -> TempoMap {
    TempoMap::new(0, &POINTS, &METERS)
}

/// Bar 100 (index 99) starts on beat 32·4 + 8·3 + 59·4 = 388.
const BAR_100_BEAT: f64 = 388.0;

/// Seconds to beat `b`, worked out by hand from the formula above, stretch by stretch.
fn analytic_seconds(b: f64) -> f64 {
    let ramp = |bpm0: f64, bpm1: f64, len: f64, x: f64| {
        let k = (bpm1 - bpm0) / len;
        60.0 / k * (1.0 + k * x / bpm0).ln()
    };
    let steady = |bpm: f64, x: f64| 60.0 * x / bpm;
    assert!(
        (320.0..=448.0).contains(&b),
        "the reference is in the last ramp"
    );
    ramp(90.0, 140.0, 64.0, 64.0)
        + steady(140.0, 64.0)
        + ramp(140.0, 100.0, 128.0, 128.0)
        + steady(100.0, 64.0)
        + ramp(100.0, 128.0, 128.0, b - 320.0)
}

/// The same by brute force: Simpson's rule on dt/db = 60/bpm(b), 200 000 steps a stretch, to
/// check the arithmetic itself.
fn integrated_seconds(b: f64) -> f64 {
    let bpm = |x: f64| {
        let i = POINTS.iter().rposition(|p| p.0 <= x).unwrap();
        let (b0, t0, r) = POINTS[i];
        match POINTS.get(i + 1) {
            Some(&(b1, t1, _)) if r => t0 + (t1 - t0) * (x - b0) / (b1 - b0),
            _ => t0,
        }
    };
    let mut total = 0.0;
    let edges: Vec<f64> = POINTS
        .iter()
        .map(|p| p.0)
        .filter(|&e| e < b)
        .chain([b])
        .collect();
    for w in edges.windows(2) {
        let (a, z, n) = (w[0], w[1], 200_000);
        let h = (z - a) / n as f64;
        let f = |x: f64| 60.0 / bpm(x);
        let mut s = f(a + 1e-12) + f(z - 1e-12);
        for i in 1..n {
            s += f(a + i as f64 * h) * if i % 2 == 1 { 4.0 } else { 2.0 };
        }
        total += s * h / 3.0;
    }
    total
}

#[test]
fn bar_100_falls_where_the_arithmetic_puts_it() {
    let m = map();
    assert_eq!(m.bar_beat(99), BAR_100_BEAT);
    let want = analytic_seconds(BAR_100_BEAT) * SAMPLE_RATE as f64;
    let check = integrated_seconds(BAR_100_BEAT) * SAMPLE_RATE as f64;
    assert!(
        (want - check).abs() < 1e-3,
        "the formula: {want} against {check}"
    );
    let got = m.frame_at(BAR_100_BEAT);
    assert!(
        (got - want).abs() < 1e-6,
        "bar 100 at {got}, the arithmetic says {want}"
    );
    assert!((m.beat_at(want) - BAR_100_BEAT).abs() < 1e-9, "and back");
    // A 4-minute song: bar 100 is late in it.
    assert!(want / 48_000.0 > 200.0 && m.frame_at(472.0) / 48_000.0 > 240.0);
}

#[test]
fn every_beat_of_the_ramps_is_exact_and_they_join_up() {
    let m = map();
    for b in (320..=448).map(f64::from) {
        let want = analytic_seconds(b) * SAMPLE_RATE as f64;
        assert!((m.frame_at(b) - want).abs() < 1e-6, "beat {b}");
    }
    // Where a ramp ends, the tempo is the next point's (no step).
    for &(b, bpm, _) in &POINTS[1..] {
        let f = m.frame_at(b);
        assert!(
            (m.bpm_at(f - 1e-3) - bpm).abs() < 1e-3,
            "{b}: {}",
            m.bpm_at(f - 1e-3)
        );
    }
}

#[test]
fn a_gentle_ramp_is_as_exact_as_a_steep_one() {
    // A tempo moving by a hair (k = 1e-7 bpm a beat) over 1000 beats: the closed form must
    // not lose itself in rounding next to the steady formula.
    let m = TempoMap::new(0, &[(0.0, 120.0, true), (1000.0, 120.0001, false)], &[]);
    let k = 0.0001f64 / 1000.0;
    let want = 60.0 / k * (k * 1000.0 / 120.0).ln_1p() * SAMPLE_RATE as f64;
    assert!(
        (m.frame_at(1000.0) - want).abs() < 1e-4,
        "{} against {want}",
        m.frame_at(1000.0)
    );
    assert!((m.beat_at(want) - 1000.0).abs() < 1e-9);
}

#[test]
fn the_metronome_plays_bar_100_on_that_sample_after_four_minutes_of_blocks() {
    let (mut e, mut c) = new(Config {
        tracks: 1,
        clips_per_track: 1,
        max_block: 512,
        returns: 0,
        ..Config::default()
    });
    c.send(Command::SetTempoMap(Some(Arc::new(map())))).unwrap();
    c.send(Command::SetMetronome(true)).unwrap();
    c.send(Command::Play).unwrap();
    let at = (analytic_seconds(BAR_100_BEAT) * SAMPLE_RATE as f64).round() as usize;
    // Every block from the start (an uneven size, so blocks never line up with beats).
    let (mut l, mut r) = (vec![0.0f32; 509], vec![0.0f32; 509]);
    let mut done = 0;
    let mut out = Vec::new();
    while done < at + 200 {
        e.process(&mut l, &mut r);
        if done + 509 > at - 100 {
            out.extend_from_slice(&l);
        }
        done += 509;
    }
    let from = done - out.len();
    let x = |f: usize| out[f - from];
    // A downbeat's click: silent on its first frame (a sine from 0), then 1568 Hz.
    let click = |i: u32| {
        let t = i as f32 / SAMPLE_RATE as f32;
        (std::f32::consts::TAU * 1568.0 * t).sin() * (-t / 0.006).exp() * 0.5
    };
    assert_eq!(x(at - 1), 0.0, "nothing just before");
    assert_eq!(x(at), 0.0);
    assert!(
        (x(at + 1) - click(1)).abs() < 1e-6,
        "the accent starts on frame {at}"
    );
    assert!((x(at + 2) - click(2)).abs() < 1e-6);
}

#[test]
fn a_ramp_through_seven_eight_clicks_every_eighth_and_accents_each_bar() {
    // A bar of 4/4, then 7/8 for three bars, gliding from 120 to 90 over the first 7/8 bar.
    let map = TempoMap::with_units(
        0,
        &[(0.0, 120.0, false), (4.0, 120.0, true), (7.5, 90.0, false)],
        &[(1, 7, 8), (4, 4, 4)],
    );
    let (mut e, mut c) = new(Config {
        tracks: 1,
        clips_per_track: 1,
        max_block: 512,
        returns: 0,
        ..Config::default()
    });
    c.send(Command::SetTempoMap(Some(Arc::new(map.clone()))))
        .unwrap();
    c.send(Command::SetMetronome(true)).unwrap();
    c.send(Command::Play).unwrap();
    let end = map.frame_at(14.5) as usize;
    let (mut l, mut r) = (vec![0.0f32; 509], vec![0.0f32; 509]);
    let mut out = Vec::new();
    while out.len() < end {
        e.process(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    // Where each click starts (a sine from 0: silence, then sound) and whether it is the
    // accent (1568 Hz rises faster than 1046.5 Hz: about 0.28 three frames in, against 0.19).
    let mut clicks = Vec::new();
    let mut quiet = 2000;
    for i in 1..end {
        if out[i].abs() > 1e-9 {
            if quiet >= 400 {
                clicks.push((i - 1, out[i + 2] > 0.24));
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    let want: Vec<(usize, bool)> = (0..4)
        .map(|k| (k as f64, k == 0))
        .chain((0..21).map(|k| (4.0 + k as f64 * 0.5, k % 7 == 0)))
        .map(|(b, a)| (map.frame_at(b).round() as usize, a))
        .collect();
    assert_eq!(clicks, want);
}
