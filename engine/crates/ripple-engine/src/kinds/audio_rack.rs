//! Audio Effect Rack (code 64): chains of audio effects side by side, or split into bands
//! (a Multiband Rack, its linear-phase filters following its numbers) or into mid and side (a
//! Mid-Side Rack), with macros. The rack runs its chains itself ([`crate::chain::FreeChain`]),
//! so its unit runs nothing; its numbers are its macros, chains and split
//! ([`crate::chain::RACK_FLOATS`]). Nothing in it depends on the sample rate.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Passthrough, Role, RACK, RACK_FLOATS, Memory};
use crate::instrument::InstrumentInfo;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/rack.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 64,
    key: "rack",
    name: "Audio Effect Rack",
    role: Role::Rack,
    about: "Holds up to eight chains of effects side by side, mixed together, each with its volume, pan, mute and solo. Macros (up to 32) control many parameters inside with one knob, and variations store their settings. It can also split the sound by frequency band or mid/side.",
    fields: &[],
    extra: &[
        Field::flag("on", "On", true),
    ],
    ..Manifest::NONE
};

/// Its kind (its code, [`crate::chain::RACK`], is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(RACK, "rack", RACK_FLOATS, Role::Rack, |_| {
    Box::new(Passthrough)
})
.memory(Memory {
    key: crate::splitter::linear_memory_key,
    make: crate::splitter::linear_memory,
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
