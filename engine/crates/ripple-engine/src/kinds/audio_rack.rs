//! Audio Effect Rack (code 64): chains of audio effects side by side, or split into bands
//! (a Multiband Rack, its linear-phase filters following its numbers) or into mid and side (a
//! Mid-Side Rack), with macros. The rack runs its chains itself ([`crate::chain::FreeChain`]),
//! so its unit runs nothing; its numbers are its macros, chains and split
//! ([`crate::chain::RACK_FLOATS`]). Nothing in it depends on the sample rate.

use crate::chain::{KindInfo, Passthrough, Role, RACK, RACK_FLOATS, Memory};
use crate::instrument::InstrumentInfo;

/// Its kind (its code, [`crate::chain::RACK`], is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(RACK, "rack", RACK_FLOATS, Role::Rack, |_| {
    Box::new(Passthrough)
})
.memory(Memory {
    key: crate::splitter::linear_memory_key,
    make: crate::splitter::linear_memory,
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
