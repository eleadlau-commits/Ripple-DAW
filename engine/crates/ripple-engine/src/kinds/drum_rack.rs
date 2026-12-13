//! Drum Rack (code 66): a chain for each pad, picked by its note, with macros. The rack runs
//! its chains itself ([`crate::chain::FreeChain`]), so its unit runs nothing; its numbers are its
//! macros and chain selector ([`crate::chain::CHAIN_RACK_FLOATS`]). Nothing in it depends on the sample rate.

use crate::chain::{KindInfo, Passthrough, Role, DRUM_RACK, CHAIN_RACK_FLOATS};
use crate::instrument::InstrumentInfo;

/// Its kind (its code, [`crate::chain::DRUM_RACK`], is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(DRUM_RACK, "drumRack", CHAIN_RACK_FLOATS, Role::Instrument, |_| {
    Box::new(Passthrough)
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
