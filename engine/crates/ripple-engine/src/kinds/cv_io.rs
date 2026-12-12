//! What the CV set (`cv_*.rs`, Max for Live's CV Tools) and the MIDI Monitor share: how a
//! device names an interface channel, how a control voltage is written as a number, the one
//! adapter through which their signals reach the interface ([`send`], [`receive`]), and the
//! board on which they show the page what they measured ([`board_write`], [`board_read`]).
//!
//! **Voltages.** A DC-coupled interface turns a sample into a voltage in proportion: full
//! scale (1.0) is [`VOLTS_FULL_SCALE`] volts on the converters CV is usually sent through
//! (Expert Sleepers ES-8, MOTU's DC-coupled outputs into a ±10 V module). The devices think in
//! volts and divide by it at the end ([`volts_to_sample`]); pitch is calibrated against the
//! oscillator itself, so an interface with another scale still plays in tune
//! (`cv_instrument.rs`).
//!
//! **Channels.** A device's numbers name channels from 1 (0: none). Outputs 1 and 2 are the
//! main pair (which the master plays to); CV usually goes to 3 and up.

use crate::chain::KindInfo;
use crate::instrument::InstrumentInfo;
use std::sync::atomic::{AtomicU32, Ordering};

pub const KINDS: &[KindInfo] = &[];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Volts at a sample of 1.0 (see the module's note).
pub const VOLTS_FULL_SCALE: f32 = 10.0;
/// The highest output channel a device may name: the main pair and every Ext. Out pair.
pub const OUT_CHANNELS: u8 = 2 + 2 * crate::EXT_PAIRS as u8;
/// The highest input channel a device may name.
pub const IN_CHANNELS: u8 = 32;

/// Volts as the sample that makes them, held to the converter's range.
#[inline]
pub fn volts_to_sample(v: f32) -> f32 {
    (v / VOLTS_FULL_SCALE).clamp(-1.0, 1.0)
}

/// A sample as the volts it stands for.
#[inline]
pub fn sample_to_volts(x: f32) -> f32 {
    x * VOLTS_FULL_SCALE
}

/// An output channel from a device's number (0: none).
pub fn out_channel(v: f32) -> u8 {
    if v.is_finite() && v >= 1.0 {
        (v as u32).min(OUT_CHANNELS as u32) as u8
    } else {
        0
    }
}

/// An input channel from a device's number (0: none).
pub fn in_channel(v: f32) -> u8 {
    if v.is_finite() && v >= 1.0 {
        (v as u32).min(IN_CHANNELS as u32) as u8
    } else {
        0
    }
}

/// A one-pole slew: how far a level moves towards its target in one frame for a time
/// constant of `ms` (1: at once).
#[inline]
pub fn slew_step(ms: f32) -> f32 {
    if ms <= 0.0 {
        1.0
    } else {
        1.0 - (-1.0 / (ms * 0.001 * crate::SAMPLE_RATE as f32)).exp()
    }
}

// ---- The adapter: the one place the CV set meets the interface ----

/// Writes the next `frames` of output `channel` (1-based; 0 writes nothing), in time order:
/// a device calls it once per block (an instrument once per stretch). On the audio thread:
/// it never allocates, locks or blocks.
#[inline]
pub fn send(channel: u8, frames: &[f32]) {
    if channel == 0 || frames.is_empty() {
        return;
    }
    route::send(channel, frames);
}

/// Reads this block's frames of input `channel` (1-based) into `out`; false (and silence)
/// when the channel is not there (no interface, the browser, 0).
#[inline]
pub fn receive(channel: u8, out: &mut [f32]) -> bool {
    if channel == 0 || !route::receive(channel, out) {
        out.fill(0.0);
        return false;
    }
    true
}

/// The routing behind [`send`] and [`receive`]. Until the native side carries a device's
/// signal to the interface, nothing goes out and nothing comes in.
mod route {
    pub fn send(_channel: u8, _frames: &[f32]) {}
    pub fn receive(_channel: u8, _out: &mut [f32]) -> bool {
        false
    }
}

// ---- The board: what the devices measured, for their cards ----

/// How many devices can show something at once, and the numbers each has.
pub const BOARD_SLOTS: usize = 32;
pub const BOARD_WORDS: usize = 256;

struct Slot([AtomicU32; BOARD_WORDS]);

#[allow(clippy::declare_interior_mutable_const)]
const SLOT: Slot = Slot([const { AtomicU32::new(0) }; BOARD_WORDS]);

/// Shared by every engine in the process (as the Spectrum's probes, `fx4.rs`): the page gives
/// each device that shows something a slot (1..=[`BOARD_SLOTS`]) in its numbers and reads it
/// back. Relaxed stores from the audio thread; a reader may see one half-written update, which
/// a display doesn't mind (the MIDI Monitor's count is written last).
static BOARD: [Slot; BOARD_SLOTS] = [SLOT; BOARD_SLOTS];

/// The board slot a device's number names (`1 +` its index), if any.
pub fn board_slot(v: f32) -> Option<usize> {
    (v.is_finite() && v >= 1.0 && v < BOARD_SLOTS as f32 + 1.0).then(|| v as usize - 1)
}

/// Writes `value` at `word` of slot `slot`.
#[inline]
pub fn board_write(slot: usize, word: usize, value: f32) {
    if let Some(w) = BOARD.get(slot).and_then(|s| s.0.get(word)) {
        w.store(value.to_bits(), Ordering::Relaxed);
    }
}

/// Reads `word` of slot `slot` (0 where there is none).
pub fn board_get(slot: usize, word: usize) -> f32 {
    BOARD
        .get(slot)
        .and_then(|s| s.0.get(word))
        .map_or(0.0, |w| f32::from_bits(w.load(Ordering::Relaxed)))
}

/// Copies slot `slot` into `out` (up to [`BOARD_WORDS`]; zeros for a slot that isn't there).
pub fn board_read(slot: usize, out: &mut [f32]) {
    for (i, o) in out.iter_mut().enumerate().take(BOARD_WORDS) {
        *o = board_get(slot, i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_and_volts() {
        assert_eq!(out_channel(0.0), 0);
        assert_eq!(out_channel(3.0), 3);
        assert_eq!(out_channel(99.0), OUT_CHANNELS);
        assert_eq!(out_channel(f32::NAN), 0);
        assert_eq!(in_channel(-1.0), 0);
        assert_eq!(in_channel(5.0), 5);
        assert_eq!(volts_to_sample(5.0), 0.5);
        assert_eq!(volts_to_sample(-20.0), -1.0);
        assert_eq!(sample_to_volts(0.25), 2.5);
        assert_eq!(slew_step(0.0), 1.0);
        assert!(slew_step(10.0) > 0.0 && slew_step(10.0) < 0.01);
    }

    #[test]
    fn the_board_keeps_what_was_written() {
        let s = BOARD_SLOTS - 1;
        board_write(s, 3, 1.5);
        assert_eq!(board_get(s, 3), 1.5);
        let mut out = [9.0; 8];
        board_read(s, &mut out);
        assert_eq!(out[3], 1.5);
        board_write(s, BOARD_WORDS + 4, 1.0);
        board_write(BOARD_SLOTS + 1, 0, 1.0);
        assert_eq!(board_get(BOARD_SLOTS + 1, 0), 0.0);
        assert_eq!(board_slot(0.0), None);
        assert_eq!(board_slot(1.0), Some(0));
        assert_eq!(board_slot(BOARD_SLOTS as f32 + 1.0), None);
    }
}
