//! Track Delay, as Live's mixer has it: each track (or return) can be heard later or earlier
//! than the rest, by milliseconds (or samples), to make up for latencies the engine can't see
//! (a player, a microphone's distance, outboard gear) or to push a part off the beat.
//!
//! * A positive delay holds the track's sound (its output and its sends) back in a delay line of
//!   its own, after its devices and its taps. The line is made on the control side
//!   ([`crate::Controller::send`] for [`crate::Command::SetTrackDelay`]) with room for the delay
//!   rounded up to [`ROOM_STEP`], at most [`MAX_FRAMES`]: tracks that keep
//!   no delay keep no line, and the audio thread never allocates (the old line goes back).
//! * A negative delay is what plug-in delay compensation already does: the track counts as that
//!   much later ([`crate::routing::Routing::early`]), so every other track is held back to meet
//!   it, and the song is heard that much later overall (as Live adds it to the Overall Latency).
//!   It is limited by the compensation rings' room ([`crate::Config::max_latency`]); with none
//!   (no delay compensation) a negative delay does nothing, as in Live, where Track Delay needs
//!   delay compensation on.
//!
//! The delay is not automatable (as in Live). The arithmetic is here, tested; the engine wires
//! it up.

use crate::dsp::Delay;

/// Lines grow in steps of this many frames (100 ms at 48 kHz), so dragging the value up
/// doesn't make a new line every step.
pub const ROOM_STEP: usize = 4800;

/// The longest Track Delay either way, milliseconds (the page's field is clamped to this).
pub const MAX_MS: f64 = 1000.0;
/// The longest positive delay, frames ([`MAX_MS`] at the standard rate): the most room a line
/// is made with.
pub const MAX_FRAMES: usize = (MAX_MS as usize) * crate::SAMPLE_RATE as usize / 1000;

/// `ms` (the song's field) as frames at `fs`, rounded to the nearest frame, within ±[`MAX_MS`].
pub fn frames_of_ms(ms: f64, fs: f64) -> i32 {
    if !ms.is_finite() {
        return 0;
    }
    (ms.clamp(-MAX_MS, MAX_MS) * fs / 1000.0).round() as i32
}

/// The line's room for a delay of `frames` (positive), at most `max`: whole [`ROOM_STEP`]s.
pub fn room_for(frames: usize, max: usize) -> usize {
    frames
        .div_ceil(ROOM_STEP)
        .saturating_mul(ROOM_STEP)
        .min(max)
}

/// A delay of `frames` as (held back in the track's line, made early through compensation).
pub fn split(frames: i32) -> (usize, u32) {
    if frames >= 0 {
        (frames as usize, 0)
    } else {
        (0, frames.unsigned_abs())
    }
}

/// A track's delay line with room for `room` frames: made on the control side
/// ([`crate::Controller::send`]), carried by [`crate::Command::SetTrackDelay`].
#[derive(Debug)]
pub struct Line(Delay);

impl Line {
    /// A line with room for `room` frames (allocates: the control side only).
    pub fn new(room: usize) -> Self {
        Self(Delay::new(room))
    }

    /// The longest delay it can make, frames.
    pub fn room(&self) -> usize {
        self.0.room()
    }
}

/// A track's delay: its line (room 0 until it needs one) and the delay asked for.
#[derive(Debug)]
pub struct TrackDelay {
    line: Delay,
    pub frames: i32,
}

impl Default for TrackDelay {
    fn default() -> Self {
        Self {
            line: Delay::new(0),
            frames: 0,
        }
    }
}

impl TrackDelay {
    /// Frames it is made early by (through compensation).
    pub fn early(&self) -> u32 {
        split(self.frames).1
    }

    /// Takes a new delay and, if one came, a line with more room (the one it had is handed
    /// back to be freed; so is a line with no more room than it has).
    pub fn set(&mut self, frames: i32, line: Option<Box<Line>>) -> Option<Box<Line>> {
        self.frames = frames;
        let back = match line {
            Some(mut l) if l.room() > self.line.room() => {
                std::mem::swap(&mut self.line, &mut l.0);
                Some(l)
            }
            other => other,
        };
        self.line.set(split(frames).0);
        back
    }

    /// The line's room, frames.
    pub fn room(&self) -> usize {
        self.line.room()
    }

    /// Whether what went in is still to come out.
    pub fn ringing(&self) -> bool {
        self.line.ringing()
    }

    /// Drops what it holds.
    pub fn forget(&mut self) {
        self.line.forget();
    }

    /// Whether it has anything to do this block (a delay, or a tail still to let out).
    pub fn busy(&self) -> bool {
        self.line.len() > 0 || self.line.ringing()
    }

    /// Delays the block in place (`sound` false: the block is silence, letting the tail out).
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], sound: bool) {
        if self.busy() {
            self.line.process(l, r, sound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn milliseconds_become_frames() {
        assert_eq!(frames_of_ms(10.0, 48_000.0), 480);
        assert_eq!(frames_of_ms(-10.0, 48_000.0), -480);
        assert_eq!(frames_of_ms(0.01, 48_000.0), 0);
        assert_eq!(frames_of_ms(0.0105, 48_000.0), 1);
        assert_eq!(
            frames_of_ms(5000.0, 48_000.0),
            48_000,
            "clamped to a second"
        );
        assert_eq!(frames_of_ms(f64::NAN, 48_000.0), 0);
    }

    #[test]
    fn a_line_grows_in_steps_up_to_the_most() {
        assert_eq!(room_for(0, 48_000), 0);
        assert_eq!(room_for(1, 48_000), ROOM_STEP);
        assert_eq!(room_for(ROOM_STEP, 48_000), ROOM_STEP);
        assert_eq!(room_for(ROOM_STEP + 1, 48_000), 2 * ROOM_STEP);
        assert_eq!(room_for(47_000, 48_000), 48_000);
        assert_eq!(room_for(60_000, 48_000), 48_000);
    }

    #[test]
    fn a_delay_is_late_or_early() {
        assert_eq!(split(480), (480, 0));
        assert_eq!(split(-480), (0, 480));
        assert_eq!(split(0), (0, 0));
    }

    #[test]
    fn a_track_keeps_the_bigger_line_and_hands_the_other_back() {
        let mut d = TrackDelay::default();
        assert!(!d.busy());
        assert!(
            d.set(100, Some(Box::new(Line::new(ROOM_STEP)))).is_some(),
            "the empty one back"
        );
        assert_eq!(d.line.room(), ROOM_STEP);
        assert_eq!(d.line.len(), 100);
        let back = d.set(50, Some(Box::new(Line::new(10)))).unwrap();
        assert_eq!(back.room(), 10, "a smaller line goes back");
        assert_eq!(d.line.len(), 50);
        assert!(d.set(-30, None).is_none());
        assert_eq!((d.line.len(), d.early()), (0, 30));
        // 480 frames late: an impulse comes out 480 frames on (once the change has faded in).
        let mut d = TrackDelay::default();
        d.set(480, Some(Box::new(Line::new(ROOM_STEP))));
        let mut l = vec![0.0f32; 2048];
        l[0] = 1.0;
        let mut r = l.clone();
        d.process(&mut l, &mut r, true);
        let at = l.iter().position(|v| v.abs() > 0.5).unwrap();
        assert_eq!(at, 480);
    }
}
