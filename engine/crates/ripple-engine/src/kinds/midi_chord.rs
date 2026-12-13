//! MIDI Chord (code 33, a MIDI effect): adds up to six notes at its intervals to every note,
//! ended with it. It is the track's MIDI effects stage
//! ([`crate::midifx`]) with this effect alone ([`MidiFxUnit`]); every time it keeps is in beats,
//! so it runs at any sample rate as it is.

use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::midifx::MidiFxUnit;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 33;
/// How many numbers its settings take.
pub const FLOATS: usize = 7;

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiChord", FLOATS, Role::Midi, |_| {
    Box::new(MidiFxUnit::new(1))
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
