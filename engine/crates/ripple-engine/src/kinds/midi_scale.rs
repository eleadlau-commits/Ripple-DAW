//! MIDI Scale (code 34, a MIDI effect): moves every note to the nearest note of its scale,
//! ending the moved one with its key. It is the track's MIDI effects stage
//! ([`crate::midifx`]) with this effect alone ([`MidiFxUnit`]); every time it keeps is in beats,
//! so it runs at any sample rate as it is.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::midifx::MidiFxUnit;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 34;
/// How many numbers its settings take.
pub const FLOATS: usize = 3;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/midiScale.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 34,
    key: "midiScale",
    name: "Scale",
    role: Role::Midi,
    about: "Keeps notes in a scale. By default it follows the clip’s scale; or give it a root and a scale of its own. Notes outside the scale move to the nearest note in it.",
    fields: &[
        Field::flag("on", "On", true),
        Field::int("root", "Root", 0.0, 11.0, 0.0),
        Field::int("mode", "Mode", 0.0, 4095.0, 0.0).computed(),
    ],
    extra: &[
        Field::flag("follow", "Follow", true),
        // Saved by name; the engine takes it as a mask of the twelve notes (the `mode` field,
        // which the page's `floats` works out).
        Field::choice(
            "mode",
            "Scale",
            &["major", "minor", "dorian", "phrygian", "lydian", "mixolydian", "locrian", "harmonic-minor", "melodic-minor", "major-pentatonic", "minor-pentatonic", "blues", "whole-tone", "diminished"],
            0,
        ),
    ],
    saved_order: &["on", "follow", "root"],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiScale", FLOATS, Role::Midi, |_| {
    Box::new(MidiFxUnit::new(2))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
