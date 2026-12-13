//! MIDI Effect Rack (code 67): chains of MIDI effects side by side, with macros. The rack
//! runs its chains itself ([`crate::chain::FreeChain`]), so its unit runs nothing; its numbers
//! are its macros and chain selector ([`crate::chain::CHAIN_RACK_FLOATS`]). Nothing in it depends on the sample rate.

use crate::chain::{KindInfo, Passthrough, Role, MIDI_RACK, CHAIN_RACK_FLOATS};
use crate::instrument::InstrumentInfo;

/// Its kind (its code, [`crate::chain::MIDI_RACK`], is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(MIDI_RACK, "midiRack", CHAIN_RACK_FLOATS, Role::MidiRack, |_| {
    Box::new(Passthrough)
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
