//! Deactivation: a track switched off (the page's `active: false`, [`crate::Command::SetTrackActive`])
//! makes no sound and costs nothing. The engine skips it whole each block, after one block that
//! ramps its fader out; its voices are let go of and ring out unheard for at most
//! [`WIND_OUT`] frames, then stop being run. Its delay-compensation rings (one stereo ring for
//! its sends, one per sidechain key and one for its sound, each as long as the most compensation
//! the engine allows) are handed back while it is off and made again when it comes back on,
//! both on the control side ([`crate::Controller::send`]): at 512 tracks with the desktop's
//! room that is up to 6 × 2 × 16385 floats a track.

use crate::dsp::Delay;
use crate::routing::SIDECHAINS;

/// Frames a deactivated track's built-in instruments may ring out (unheard) before they stop
/// being run: long enough for a release to end, so nothing sounds on when it comes back.
pub const WIND_OUT: u32 = 2 * crate::SAMPLE_RATE;

/// A track's delay-compensation rings, made on the control side and swapped in whole.
#[derive(Debug)]
pub struct Rings {
    pub(crate) pdc: Delay,
    pub(crate) send: Delay,
    pub(crate) keys: [Delay; SIDECHAINS],
}

impl Rings {
    /// Rings with room for `room` frames of delay (0: none, and nothing allocated).
    pub fn new(room: usize) -> Self {
        Self {
            pdc: Delay::new(room),
            send: Delay::new(room),
            keys: std::array::from_fn(|_| Delay::new(room)),
        }
    }

    /// The floats they hold, both channels of every ring.
    pub fn floats(&self) -> usize {
        let one = |d: &Delay| 2 * (d.room() + usize::from(d.room() > 0));
        one(&self.pdc) + one(&self.send) + self.keys.iter().map(one).sum::<usize>()
    }
}

/// How many frames of ringing out are left after a block of `n` frames, when the instruments
/// still sound (`sounding`); none once they are silent.
pub fn wind_left(left: u32, n: usize, sounding: bool) -> u32 {
    if sounding {
        left.saturating_sub(n.min(u32::MAX as usize) as u32)
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_with_no_room_hold_nothing_and_full_ones_hold_six_stereo_rings() {
        assert_eq!(Rings::new(0).floats(), 0);
        assert_eq!(Rings::new(4096).floats(), (2 + SIDECHAINS) * 2 * 4097);
    }

    #[test]
    fn winding_out_stops_when_silent_or_after_its_time() {
        assert_eq!(wind_left(WIND_OUT, 128, true), WIND_OUT - 128);
        assert_eq!(wind_left(100, 128, true), 0);
        assert_eq!(wind_left(WIND_OUT, 128, false), 0);
    }
}
