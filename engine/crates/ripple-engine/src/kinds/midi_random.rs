//! MIDI Random (code 36, a MIDI effect): moves notes at random by its interval, with its
//! chance. It is the track's MIDI effects stage
//! ([`crate::midifx`]) with this effect alone ([`MidiFxUnit`]); every time it keeps is in beats,
//! so it runs at any sample rate as it is.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::midifx::MidiFxUnit;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 36;
/// How many numbers its settings take.
pub const FLOATS: usize = 5;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/midiRandom.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 36,
    key: "midiRandom",
    name: "Random",
    role: Role::Midi,
    about: "Moves notes to random pitches. Chance sets how often, Choices how many different pitches, Interval the step between them, and Direction whether they go up, down or both.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("chance", "Chance", 0.0, 1.0, 0.5, "")
            .param("Random chance"),
        Field::int("choices", "Choices", 1.0, 24.0, 1.0),
        Field::int("interval", "Interval", 1.0, 24.0, 12.0),
        Field::int("direction", "Direction", 0.0, 2.0, 0.0),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiRandom", FLOATS, Role::Midi, |_| {
    Box::new(MidiFxUnit::new(4))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
