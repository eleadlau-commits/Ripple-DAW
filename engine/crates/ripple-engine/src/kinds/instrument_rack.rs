//! Instrument Rack (code 65): chains of an instrument and its effects, played together or
//! picked by the chain selector, with macros. The rack runs its chains itself
//! ([`crate::chain::FreeChain`]), so its unit runs nothing; its numbers are its macros and chain
//! selector ([`crate::chain::CHAIN_RACK_FLOATS`]). Nothing in it depends on the sample rate.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Passthrough, Role, INSTRUMENT_RACK, CHAIN_RACK_FLOATS};
use crate::instrument::InstrumentInfo;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/instrumentRack.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 65,
    key: "instrumentRack",
    name: "Instrument Rack",
    role: Role::Instrument,
    about: "Holds up to 16 chains, each an instrument and its effects, to layer or split sounds. Key, velocity and chain-select zones decide which chains play a note. Macros, variations and Round Robin work as in other racks.",
    fields: &[],
    extra: &[
        Field::flag("on", "On", true),
    ],
    ..Manifest::NONE
};

/// Its kind (its code, [`crate::chain::INSTRUMENT_RACK`], is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(INSTRUMENT_RACK, "instrumentRack", CHAIN_RACK_FLOATS, Role::Instrument, |_| {
    Box::new(Passthrough)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
