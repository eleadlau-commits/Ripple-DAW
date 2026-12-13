//! MIDI Velocity (code 37, a MIDI effect): bends, limits and randomises the velocities. It is the track's MIDI effects stage
//! ([`crate::midifx`]) with this effect alone ([`MidiFxUnit`]); every time it keeps is in beats,
//! so it runs at any sample rate as it is.

use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::midifx::MidiFxUnit;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 37;
/// How many numbers its settings take.
pub const FLOATS: usize = 5;

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiVelocity", FLOATS, Role::Midi, |_| {
    Box::new(MidiFxUnit::new(5))
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
