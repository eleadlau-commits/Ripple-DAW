//! MIDI Scale (code 34, a MIDI effect): moves every note to the nearest note of its scale,
//! ending the moved one with its key. It is the track's MIDI effects stage
//! ([`crate::midifx`]) with this effect alone ([`MidiFxUnit`]); every time it keeps is in beats,
//! so it runs at any sample rate as it is.

use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::midifx::MidiFxUnit;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 34;
/// How many numbers its settings take.
pub const FLOATS: usize = 3;

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiScale", FLOATS, Role::Midi, |_| {
    Box::new(MidiFxUnit::new(2))
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
