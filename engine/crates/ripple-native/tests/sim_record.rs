//! Simulated hardware: recording take after take, as the desktop app does it (gaps-found 5
//! and 6). The page sends `record` off and fetches the takes (`GET /takes`) at once, without
//! waiting for the engine's next callback; each take must still come back whole, with audio,
//! where it was recorded, and a seek after recording must move the playhead.

use ripple_engine::SAMPLE_RATE;
use ripple_native::sim::{self, Loopback, Options};
use ripple_native::{config, Backend, Msg};
use serde_json::json;

fn msg(v: serde_json::Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

const RATE: u64 = SAMPLE_RATE as u64;

/// A steady tone on input 1 for `secs` seconds (the singer never stops).
fn tone(secs: u64) -> Vec<f32> {
    (0..secs * RATE)
        .map(|i| 0.5 * (i as f32 * 0.05).sin())
        .collect()
}

struct Rig {
    b: Backend,
    dev: Loopback,
    clips: u32,
    seq: u64,
}

impl Rig {
    fn new() -> Rig {
        let (mut b, engine) = Backend::new(config(512));
        for m in [
            json!({ "type": "input", "track": 1, "channel": 0, "stereo": false }),
            json!({ "type": "monitor", "track": 1, "mode": "off" }),
            json!({ "type": "arm", "track": 1, "on": true }),
        ] {
            b.handle(msg(m));
        }
        let o = Options {
            capture: 30 * RATE as usize,
            ..Options::at(128)
        };
        let dev = Loopback::start(engine, o, vec![tone(30)]);
        Rig {
            b,
            dev,
            clips: 0,
            seq: 0,
        }
    }

    fn send(&mut self, v: serde_json::Value) {
        if let Some(answer) = self.b.handle(msg(v)) {
            panic!("no answer expected: {answer}");
        }
    }

    /// Lets the interface play `frames` more frames, the app's control loop running (its tick
    /// sets the record offset from the driver's latencies, as the desktop app's does).
    fn run(&mut self, frames: u64) {
        let (b, dev) = (&mut self.b, &self.dev);
        let to = dev.frames() + frames;
        dev.run_until(to, || {
            b.collect();
            b.set_record_offset(dev.shared.record_offset());
        });
    }

    fn position(&self) -> u64 {
        self.b.position()
    }

    /// One take as the page records it: record on, play, wait; then stop (or punch out), record
    /// off and the takes fetched at once (`GET /takes?end=1`), as `endRecording` does. The
    /// app's webview may hand over the request before the messages sent just before it: the
    /// worst order is taken, the takes first.
    fn take(&mut self, frames: u64, stop: bool) -> Vec<ripple_engine::Recording> {
        self.send(json!({ "type": "record", "on": true }));
        self.send(json!({ "type": "play" }));
        self.run(frames);
        let takes = self.b.finish_takes();
        let report = self.b.take_report();
        assert_eq!(report, Default::default(), "nothing lost");
        if stop {
            self.send(json!({ "type": "stop" }));
        }
        self.send(json!({ "type": "record", "on": false }));
        // The page keeps each as a clip where it was recorded (POST /sample, then `clip`).
        for t in &takes {
            let (l, r) = (t.sample.left.to_vec(), t.sample.right.to_vec());
            let len = l.len();
            let id = self.b.add_sample(l, r);
            self.clips += 1;
            self.send(json!({
                "type": "clip", "track": t.track, "clip": self.clips, "sample": id,
                "start": t.start, "len": len,
            }));
        }
        takes
    }

    /// A click on the timeline at `frame`, as the page sends it; the playhead must be there
    /// (or past it, playing) once the engine has had a few callbacks.
    fn seek(&mut self, frame: u64) {
        self.seq += 1;
        self.send(json!({ "type": "seek", "frame": frame, "seq": self.seq }));
        self.run(1024);
        let at = self.position();
        assert!(
            at >= frame && at <= frame + 4096,
            "the playhead went to {frame} and is at {at}"
        );
    }
}

fn check(takes: &[ripple_engine::Recording], what: &str, near: u64, frames: u64) {
    let on1: Vec<_> = takes.iter().filter(|t| t.track == 1).collect();
    assert!(!on1.is_empty(), "{what}: no take came back");
    let t = on1
        .iter()
        .max_by_key(|t| t.sample.frames())
        .expect("a take");
    let n = t.sample.frames();
    assert!(
        n + 4 * 128 >= frames,
        "{what}: the take has {n} frames of about {frames}"
    );
    let loud = t.sample.left.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(loud > 0.3, "{what}: the take is silent ({loud})");
    let start = t.start as i64;
    assert!(
        (start - near as i64).abs() <= 4 * 128,
        "{what}: the take starts at {start}, recorded from about {near}"
    );
    // Nothing else: no stray scrap of the take before it.
    assert_eq!(on1.len(), 1, "{what}: one take, not {}", on1.len());
}

#[test]
fn two_takes_in_a_row_both_come_back_with_audio() {
    let _one = sim::exclusive();
    let mut r = Rig::new();
    r.run(1024);
    let first = r.take(RATE / 2, true);
    check(&first, "the first take", 0, RATE / 2);
    r.run(2048);
    // Recording again from where it stopped (the page doesn't move the playhead on stop).
    let from = r.position();
    let second = r.take(RATE / 2, true);
    check(&second, "the second take", from, RATE / 2);
    r.run(2048);
    let from = r.position();
    let third = r.take(RATE / 2, true);
    check(&third, "the third take", from, RATE / 2);
    let _ = r.dev.stop();
}

#[test]
fn takes_with_a_seek_between_both_come_back_with_audio() {
    let _one = sim::exclusive();
    let mut r = Rig::new();
    r.run(1024);
    let first = r.take(RATE / 2, true);
    check(&first, "the first take", 0, RATE / 2);
    r.seek(0);
    assert_eq!(
        r.position(),
        0,
        "stopped, the playhead stays where it was put"
    );
    let second = r.take(RATE / 2, true);
    check(&second, "the second take, over the first", 0, RATE / 2);
    r.seek(5 * RATE);
    let third = r.take(RATE / 2, true);
    check(&third, "the third take, further on", 5 * RATE, RATE / 2);
    let _ = r.dev.stop();
}

#[test]
fn punching_out_while_playing_then_in_again_keeps_both_takes() {
    let _one = sim::exclusive();
    let mut r = Rig::new();
    r.run(1024);
    let first = r.take(RATE / 2, false);
    check(&first, "the take punched out", 0, RATE / 2);
    r.run(RATE / 4);
    let from = r.position();
    let second = r.take(RATE / 2, true);
    check(&second, "the take punched in again", from, RATE / 2);
    let _ = r.dev.stop();
}

#[test]
fn a_click_on_the_timeline_after_recording_moves_the_playhead() {
    let _one = sim::exclusive();
    let mut r = Rig::new();
    r.run(1024);
    let first = r.take(RATE / 2, true);
    check(&first, "the take", 0, RATE / 2);
    // Stopped, then playing (the recording, now a clip, plays back), then disarmed.
    r.seek(2 * RATE);
    r.seek(RATE / 10);
    r.send(json!({ "type": "play" }));
    r.run(RATE / 10);
    for at in [RATE / 4, 3 * RATE, 0, RATE / 3] {
        r.seek(at);
    }
    r.send(json!({ "type": "arm", "track": 1, "on": false }));
    r.run(1024);
    for at in [RATE, RATE / 5, 2 * RATE] {
        r.seek(at);
    }
    // Recording again while playing, and seeking during and after it.
    let second = r.take(RATE / 4, false);
    assert!(second.is_empty(), "nothing armed, nothing recorded");
    r.send(json!({ "type": "arm", "track": 1, "on": true }));
    let from = r.position();
    let third = r.take(RATE / 2, true);
    check(&third, "the take after playing", from, RATE / 2);
    for at in [RATE / 2, 4 * RATE] {
        r.seek(at);
    }
    let _ = r.dev.stop();
}

#[test]
fn a_take_whose_input_is_missing_comes_back_with_the_reason() {
    let _one = sim::exclusive();
    let mut r = Rig::new();
    // Input 5 on a two-input interface.
    r.send(json!({ "type": "input", "track": 1, "channel": 4, "stereo": false }));
    r.run(1024);
    r.send(json!({ "type": "record", "on": true }));
    r.send(json!({ "type": "play" }));
    r.run(RATE / 4);
    let takes = r.b.finish_takes();
    assert!(takes.is_empty());
    let report = r.b.take_report();
    assert!(report.missed > 0);
    let note =
        ripple_native::recording::take_note(report, "Sim USB ASIO", 2, &r.b.armed_inputs(), &[])
            .expect("a reason");
    assert!(note.contains("track 2 listens to Sim In 5"), "{note}");
    // Said once: the next hand-out starts afresh.
    assert_eq!(r.b.take_report(), Default::default());
    let _ = r.dev.stop();
}
