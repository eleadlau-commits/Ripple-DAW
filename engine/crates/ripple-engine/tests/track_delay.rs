//! Track Delay (M28 referee W1, as Live's mixer has it): a track set 10 ms later is heard 480
//! frames late against the same song without it, and one set 10 ms earlier is heard 480 frames
//! ahead of the others (they wait for it through delay compensation, and the song is heard
//! that much later). A line that grows is made on the control side.

use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Sample};
use std::sync::Arc;

fn engine(max_latency: usize) -> (Engine, Controller) {
    new(Config {
        tracks: 3,
        clips_per_track: 2,
        max_block: 128,
        max_latency,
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

/// A click of `level` at frame `at` on `track`.
fn click(c: &mut Controller, track: usize, at: usize, level: f32) {
    let mut v = vec![0.0f32; 24_000];
    v[at] = level;
    c.send(Command::AddClip {
        track,
        clip: Clip::whole(1 + track as u32, 0, Arc::new(Sample::new(v.clone(), v))),
    })
    .unwrap();
}

/// Where the clicks are: the frames louder than `floor`, at most a frame of smear each.
fn peaks(x: &[f32], floor: f32) -> Vec<usize> {
    (0..x.len())
        .filter(|&i| x[i].abs() > floor && (i == 0 || x[i - 1].abs() <= floor))
        .collect()
}

fn delay(c: &mut Controller, track: usize, frames: i32) {
    c.send(Command::SetTrackDelay {
        track,
        frames,
        line: None,
    })
    .unwrap();
}

#[test]
fn a_later_track_is_heard_480_frames_late() {
    let render = |frames: i32| {
        let (mut e, mut c) = engine(0);
        click(&mut c, 0, 4800, 0.5);
        delay(&mut c, 0, frames);
        c.send(Command::Play).unwrap();
        play(&mut e, 12_000)
    };
    let plain = render(0);
    let late = render(ripple_engine::trackdelay::frames_of_ms(10.0, 48_000.0));
    let (a, b) = (peaks(&plain, 0.1), peaks(&late, 0.1));
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!(b, vec![a[0] + 480]);
    // The same sound, only later.
    assert_eq!(plain[a[0]].to_bits(), late[b[0]].to_bits());
}

#[test]
fn an_earlier_track_is_heard_480_frames_ahead_of_the_others() {
    let render = |frames: i32| {
        let (mut e, mut c) = engine(4096);
        click(&mut c, 0, 4800, 0.5);
        click(&mut c, 1, 4800, 0.25);
        delay(&mut c, 1, frames);
        c.send(Command::Play).unwrap();
        let out = play(&mut e, 12_000);
        (out, e.latency())
    };
    let (plain, l0) = render(0);
    let (early, l1) = render(-480);
    let (a, b) = (peaks(&plain, 0.05), peaks(&early, 0.05));
    assert_eq!(a.len(), 1, "together without a delay: {a:?}");
    assert_eq!(
        b,
        vec![a[0], a[0] + 480],
        "it plays where it did, the others 480 frames later"
    );
    // The first is the earlier track's (the quieter click), the second the other's.
    assert!(early[b[0]].abs() < early[b[1]].abs());
    assert_eq!(l1, l0 + 480, "the song is heard that much later");
}

#[test]
fn an_earlier_delay_is_no_more_than_compensation_can_hold() {
    // No room for compensation (the browser's offline render): an earlier delay does nothing.
    let (mut e, mut c) = engine(0);
    click(&mut c, 0, 4800, 0.5);
    click(&mut c, 1, 4800, 0.25);
    delay(&mut c, 1, -480);
    c.send(Command::Play).unwrap();
    let out = play(&mut e, 12_000);
    let p = peaks(&out, 0.1);
    assert_eq!(p.len(), 1, "both together: {p:?}");
}

#[test]
fn a_delay_change_while_playing_keeps_the_line_and_its_tail_rings_out() {
    let (mut e, mut c) = engine(0);
    click(&mut c, 0, 100, 0.5);
    delay(&mut c, 0, 2000);
    c.send(Command::Play).unwrap();
    let out = play(&mut e, 4096);
    assert_eq!(peaks(&out, 0.1), vec![2100]);
    // Shorter: no new line; longer than the line's room: a new one, the old one freed here.
    delay(&mut c, 0, 1000);
    delay(&mut c, 0, 30_000);
    play(&mut e, 256);
    assert_eq!(
        c.collect(),
        2,
        "the bigger line's first stand-in and the old line come back"
    );
    assert_eq!(c.status().refused(), 0);
}
