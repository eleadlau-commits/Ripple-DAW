//! Drum Rack (code 66): a chain for each pad, picked by its note, with macros. The rack runs
//! its chains itself ([`crate::chain::FreeChain`]), so its unit runs nothing; its numbers are its
//! macros and chain selector ([`crate::chain::CHAIN_RACK_FLOATS`]). Nothing in it depends on the sample rate.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Passthrough, Role, DRUM_RACK, CHAIN_RACK_FLOATS};
use crate::instrument::InstrumentInfo;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/drumRack.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 66,
    key: "drumRack",
    name: "Drum Rack",
    role: Role::Instrument,
    about: "A pad for each note (up to 128), each with its own instrument, effects and choke group, plus return chains inside the rack. Drop samples on its pads, or load the Drum Sampler or Drum Synth on them.",
    fields: &[],
    extra: &[
        Field::flag("on", "On", true),
    ],
    ..Manifest::NONE
};

/// Its kind (its code, [`crate::chain::DRUM_RACK`], is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(DRUM_RACK, "drumRack", CHAIN_RACK_FLOATS, Role::Instrument, |_| {
    Box::new(Passthrough)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
