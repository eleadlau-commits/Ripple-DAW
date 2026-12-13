//! MIDI Arpeggiator (code 32, a MIDI effect): plays the held notes one after another on the song's
//! grid, in one of its styles, over its octaves. It is the track's MIDI effects stage
//! ([`crate::midifx`]) with this effect alone ([`MidiFxUnit`]); every time it keeps is in beats,
//! so it runs at any sample rate as it is.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::midifx::MidiFxUnit;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 32;
/// How many numbers its settings take.
pub const FLOATS: usize = 6;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/midiArp.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 32,
    key: "midiArp",
    name: "Arpeggiator",
    role: Role::Midi,
    about: "Plays held notes one at a time as a pattern: up, down, up and down, random or in the order you played them. Rate is on the song’s beat, Gate sets the note length, Octaves spreads it, and Hold keeps it going after you let go.",
    fields: &[
        Field::flag("on", "On", true),
        Field::choice("style", "Style", &["up", "down", "updown", "random", "played"], 0),
        Field::log("rate", "Rate", 0.03125, 4.0, 0.25, "beats")
            .param("Arpeggiator rate"),
        Field::linear("gate", "Gate", 0.05, 1.0, 0.5, "")
            .param("Arpeggiator gate"),
        Field::int("octaves", "Octaves", 1.0, 4.0, 1.0),
        Field::flag("hold", "Hold", false),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiArp", FLOATS, Role::Midi, |_| {
    Box::new(MidiFxUnit::new(0))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
