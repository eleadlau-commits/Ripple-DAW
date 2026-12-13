//! MIDI Effect Rack (code 67): chains of MIDI effects side by side, with macros. The rack
//! runs its chains itself ([`crate::chain::FreeChain`]), so its unit runs nothing; its numbers
//! are its macros and chain selector ([`crate::chain::CHAIN_RACK_FLOATS`]). Nothing in it depends on the sample rate.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Passthrough, Role, MIDI_RACK, CHAIN_RACK_FLOATS};
use crate::instrument::InstrumentInfo;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/midiRack.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 67,
    key: "midiRack",
    name: "MIDI Effect Rack",
    role: Role::MidiRack,
    about: "Holds up to 16 chains of MIDI effects, each played by the key and velocity zones you set. What the chains play is merged for the instrument. Macros control parameters inside.",
    fields: &[],
    extra: &[
        Field::flag("on", "On", true),
    ],
    ..Manifest::NONE
};

/// Its kind (its code, [`crate::chain::MIDI_RACK`], is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(MIDI_RACK, "midiRack", CHAIN_RACK_FLOATS, Role::MidiRack, |_| {
    Box::new(Passthrough)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
