//! MIDI Chord (code 33, a MIDI effect): adds up to six notes at its intervals to every note,
//! ended with it. It is the track's MIDI effects stage
//! ([`crate::midifx`]) with this effect alone ([`MidiFxUnit`]); every time it keeps is in beats,
//! so it runs at any sample rate as it is.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::midifx::MidiFxUnit;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 33;
/// How many numbers its settings take.
pub const FLOATS: usize = 7;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/midiChord.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 33,
    key: "midiChord",
    name: "Chord",
    role: Role::Midi,
    about: "Adds up to six notes at set intervals to every note you play, so one key plays a whole chord.",
    fields: &[
        Field::flag("on", "On", true),
        Field::int("shifts.0", "Shifts 1", -36.0, 36.0, 4.0),
        Field::int("shifts.1", "Shifts 2", -36.0, 36.0, 7.0),
        Field::int("shifts.2", "Shifts 3", -36.0, 36.0, 0.0),
        Field::int("shifts.3", "Shifts 4", -36.0, 36.0, 0.0),
        Field::int("shifts.4", "Shifts 5", -36.0, 36.0, 0.0),
        Field::int("shifts.5", "Shifts 6", -36.0, 36.0, 0.0),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiChord", FLOATS, Role::Midi, |_| {
    Box::new(MidiFxUnit::new(1))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
