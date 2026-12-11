//! MIDI clock out, as Live's Sync out: 24 ticks a quarter note following the transport, Start
//! (from the top) or Continue (from elsewhere) when it starts, Stop when it stops, and the Song
//! Position Pointer (sixteenths from bar one) before every start and after every jump, so the
//! gear following it starts where the song is.
//! Messages as the MIDI 1.0 Detailed Specification defines them (see THIRD_PARTY.md).
//!
//! [`ClockOut`] is the arithmetic; [`run`] drives it from a thread of its own, about once a
//! millisecond, reading where the transport is from the engine's [`Status`] and the audio
//! callbacks' clock, and sending to every MIDI output the page chose ([`MidiOut`]). The audio
//! thread is never involved.
//!
//! **Sync delay** (Live's MIDI clock "Sync Delay"), in ms from the settings: positive sends the
//! clock later, negative earlier, to line the gear up with what is heard.
//!
//! Clock in is read on the page (`midiclock.js`), from the messages the app's MIDI inputs pass
//! on (`midi::State`), so the browser's Web MIDI follows it the same way.

use crate::audio;
use ripple_engine::{Status, SAMPLE_RATE};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const TICK: u8 = 0xf8;
pub const START: u8 = 0xfa;
pub const CONTINUE: u8 = 0xfb;
pub const STOP: u8 = 0xfc;
pub const SPP: u8 = 0xf2;
/// Clock ticks a quarter note.
pub const PPQ: f64 = 24.0;

/// A Song Position Pointer to `beat` (quarter notes from bar one): the sixteenth it is in.
pub fn spp(beat: f64) -> [u8; 3] {
    let s = (beat.max(0.0) * 4.0).floor().min(16383.0) as u16;
    [SPP, (s & 0x7f) as u8, (s >> 7) as u8]
}

/// The clock's state between calls.
#[derive(Debug, Default, Clone)]
pub struct ClockOut {
    running: bool,
    /// The next tick to send, counted in ticks from bar one.
    next: f64,
    last_beat: f64,
}

impl ClockOut {
    /// The messages for the transport at `beat` (quarter notes from bar one), playing or not,
    /// since the last call. A jump (back, or more than a beat ahead) stops, moves the pointer
    /// and continues.
    pub fn advance(&mut self, playing: bool, beat: f64, out: &mut Vec<Vec<u8>>) {
        let ticks = beat * PPQ;
        if playing && self.running {
            let jumped = beat < self.last_beat - 1.0 / PPQ || beat > self.last_beat + 1.0;
            if jumped {
                out.push(vec![STOP]);
                out.push(spp(beat).to_vec());
                out.push(vec![CONTINUE]);
                self.next = (beat * 4.0).floor() / 4.0 * PPQ;
            }
        } else if playing {
            // From the top (the pointer names the first sixteenth): Start, as Live sends.
            out.push(spp(beat).to_vec());
            out.push(vec![if beat < 0.25 { START } else { CONTINUE }]);
            self.running = true;
            // Ticks start on the sixteenth the pointer named.
            self.next = (beat.max(0.0) * 4.0).floor() / 4.0 * PPQ;
        } else if self.running {
            out.push(vec![STOP]);
            out.push(spp(beat).to_vec());
            self.running = false;
        }
        if self.running {
            // At most a beat's worth at once (after a stall the gear just catches up).
            let mut n = 0;
            while self.next <= ticks && n < PPQ as usize {
                out.push(vec![TICK]);
                self.next += 1.0;
                n += 1;
            }
            if self.next <= ticks {
                self.next = ticks.floor() + 1.0;
            }
        }
        self.last_beat = beat;
    }
}

/// Where the transport is heard now, in beats, and whether it rolls: the engine's beat at its
/// last block, moved on by the time since that block's callback began and held back by the
/// output's latency (and the sync delay: `late_ns` is both, and may be negative).
pub fn beat_now(
    status: &Status,
    clock: &audio::ClockPoint,
    now_ns: u64,
    late_ns: i64,
) -> (bool, f64) {
    let (at, beat, bpm) = status.beat();
    let playing = status.playing() && clock.rolling;
    if !playing {
        return (false, beat);
    }
    // The block the status describes ends at `at`; the callback began at `clock.ns` on
    // timeline frame `clock.position`.
    let since = now_ns as f64 - clock.ns as f64 - late_ns as f64;
    let heard = clock.position as f64 + since * SAMPLE_RATE as f64 / 1e9;
    let frames_per_beat = 60.0 * SAMPLE_RATE as f64 / bpm.max(1.0);
    (true, beat + (heard - at as f64) / frames_per_beat)
}

/// Where clock messages go: the chosen outputs (the desktop app's MIDI outputs).
pub trait MidiOut: Send {
    fn send(&mut self, msg: &[u8]);
}

/// The sync delay in µs from the page's ms, kept to ±500 ms.
pub fn delay_us(ms: f64) -> i64 {
    if !ms.is_finite() {
        return 0;
    }
    (ms.clamp(-500.0, 500.0) * 1000.0).round() as i64
}

/// Sends the clock until `stop` is set: about once a millisecond, while `on` is set, `delay`
/// µs late ([`delay_us`]).
pub fn run(
    status: Arc<Status>,
    shared: Arc<audio::Shared>,
    out: Arc<Mutex<dyn MidiOut>>,
    on: Arc<AtomicBool>,
    delay: Arc<AtomicI64>,
    stop: Arc<AtomicBool>,
) {
    let mut clock = ClockOut::default();
    let mut msgs = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(1));
        if !on.load(Ordering::Relaxed) {
            clock = ClockOut::default();
            continue;
        }
        let Some(point) = shared.clock.read() else {
            continue;
        };
        let late = shared.out_latency_ns.load(Ordering::Relaxed) as i64
            + delay.load(Ordering::Relaxed) * 1000;
        let (playing, beat) = beat_now(&status, &point, audio::now_ns(), late);
        msgs.clear();
        clock.advance(playing, beat, &mut msgs);
        if msgs.is_empty() {
            continue;
        }
        if let Ok(mut o) = out.lock() {
            for m in &msgs {
                o.send(m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_clock(steps: &[(bool, f64)]) -> Vec<Vec<u8>> {
        let mut c = ClockOut::default();
        let mut out = Vec::new();
        for &(p, b) in steps {
            c.advance(p, b, &mut out);
        }
        out
    }

    #[test]
    fn starts_from_the_top_with_the_pointer_then_ticks_24_a_beat() {
        let out = run_clock(&[(false, 0.0), (true, 0.0), (true, 0.5), (true, 1.0)]);
        assert_eq!(out[0], spp(0.0).to_vec());
        assert_eq!(out[1], vec![START]);
        let ticks = out.iter().filter(|m| m[0] == TICK).count();
        assert_eq!(ticks, 25, "ticks 0 to 24: a beat and its first");
    }

    #[test]
    fn continues_from_elsewhere_and_stops_with_the_position() {
        let out = run_clock(&[(true, 8.3), (true, 8.4), (false, 8.4)]);
        assert_eq!(out[0], vec![SPP, 33, 0], "the 33rd sixteenth");
        assert_eq!(out[1], vec![CONTINUE]);
        assert_eq!(out[out.len() - 2], vec![STOP]);
        assert_eq!(out[out.len() - 1], spp(8.4).to_vec());
        // From the sixteenth at 8.25 to 8.4: ticks 198..201.
        assert_eq!(out.iter().filter(|m| m[0] == TICK).count(), 4);
    }

    #[test]
    fn a_jump_moves_the_pointer() {
        let out = run_clock(&[(true, 4.0), (true, 4.1), (true, 0.0)]);
        let i = out.iter().position(|m| m[0] == STOP).unwrap();
        assert_eq!(out[i + 1], spp(0.0).to_vec());
        assert_eq!(out[i + 2], vec![CONTINUE]);
    }

    #[test]
    fn the_pointer_counts_sixteenths_in_two_seven_bit_bytes() {
        assert_eq!(spp(64.0), [SPP, 0, 2]);
        assert_eq!(spp(-1.0), [SPP, 0, 0]);
    }

    #[test]
    fn the_beat_heard_runs_on_from_the_last_block() {
        let (mut engine, mut ctl) = ripple_engine::new(crate::config(128));
        let status = ctl.status().clone();
        let point = audio::ClockPoint {
            rolling: true,
            ns: 1_000_000_000,
            block: 128,
            ..Default::default()
        };
        assert_eq!(
            beat_now(&status, &point, 2_000_000_000, 0),
            (false, 0.0),
            "stopped"
        );
        ctl.send(ripple_engine::Command::Play).unwrap();
        let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
        for _ in 0..40 {
            engine.process(&mut l, &mut r);
        }
        // 120 bpm: 24000 frames a beat. The last block began on frame 4992 and ended on 5120.
        let point = audio::ClockPoint {
            position: 5120 - 128,
            ..point
        };
        let now = point.ns + 128 * 1_000_000_000 / 48_000;
        let (playing, beat) = beat_now(&status, &point, now, 0);
        assert!(playing);
        assert!((beat - 5120.0 / 24_000.0).abs() < 1e-6, "{beat}");
        // Heard 10 ms later through the output's latency: that much earlier.
        let (_, late) = beat_now(&status, &point, now, 10_000_000);
        assert!((beat - late - 0.02).abs() < 1e-6);
        // A sync delay of -5 ms sends the clock 5 ms early: 0.01 beat ahead.
        let (_, early) = beat_now(&status, &point, now, -5_000_000);
        assert!((early - beat - 0.01).abs() < 1e-6);
        assert_eq!(delay_us(-5.0), -5000);
        assert_eq!(delay_us(9999.0), 500_000);
        assert_eq!(delay_us(f64::NAN), 0);
    }
}
