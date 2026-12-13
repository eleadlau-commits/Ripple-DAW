//! MIDI Velocity (code 37, a MIDI effect): bends, limits and randomises the velocities. It is the track's MIDI effects stage
//! ([`crate::midifx`]) with this effect alone ([`MidiFxUnit`]); every time it keeps is in beats,
//! so it runs at any sample rate as it is.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::midifx::MidiFxUnit;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 37;
/// How many numbers its settings take.
pub const FLOATS: usize = 5;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/midiVelocity.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 37,
    key: "midiVelocity",
    name: "Velocity",
    role: Role::Midi,
    about: "Reshapes how hard notes are played. Drive pushes velocities up or down, Low and High set the range they end up in, and Random adds variation.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("drive", "Drive", -1.0, 1.0, 0.0, "")
            .param("Velocity drive"),
        Field::linear("low", "Out low", 0.0, 1.0, 0.0, "")
            .param("Velocity out low"),
        Field::linear("high", "Out high", 0.0, 1.0, 1.0, "")
            .param("Velocity out high"),
        Field::linear("random", "Random", 0.0, 1.0, 0.0, "")
            .param("Velocity random"),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiVelocity", FLOATS, Role::Midi, |_| {
    Box::new(MidiFxUnit::new(5))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
