//! Instrument Rack (code 65): chains of an instrument and its effects, played together or
//! picked by the chain selector, with macros. The rack runs its chains itself
//! ([`crate::chain::FreeChain`]), so its unit runs nothing; its numbers are its macros and chain
//! selector ([`crate::chain::CHAIN_RACK_FLOATS`]). Nothing in it depends on the sample rate.

use crate::chain::{KindInfo, Passthrough, Role, INSTRUMENT_RACK, CHAIN_RACK_FLOATS};
use crate::instrument::InstrumentInfo;

/// Its kind (its code, [`crate::chain::INSTRUMENT_RACK`], is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(INSTRUMENT_RACK, "instrumentRack", CHAIN_RACK_FLOATS, Role::Instrument, |_| {
    Box::new(Passthrough)
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
