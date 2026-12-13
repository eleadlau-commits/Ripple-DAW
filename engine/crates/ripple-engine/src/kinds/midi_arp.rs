//! MIDI Arpeggiator (code 32, a MIDI effect): plays the held notes one after another on the song's
//! grid, in one of its styles, over its octaves. It is the track's MIDI effects stage
//! ([`crate::midifx`]) with this effect alone ([`MidiFxUnit`]); every time it keeps is in beats,
//! so it runs at any sample rate as it is.

use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::midifx::MidiFxUnit;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 32;
/// How many numbers its settings take.
pub const FLOATS: usize = 6;

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiArp", FLOATS, Role::Midi, |_| {
    Box::new(MidiFxUnit::new(0))
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
