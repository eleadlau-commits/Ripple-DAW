//! The holder of the FM synth's automatable parameters (code [`crate::instparams::FM`], role
//! [`Role::Params`]): its numbers are the fields of [`crate::instparams::FM_FIELDS`], in order,
//! which the track lays over the instrument's own settings ([`crate::instparams`]). It runs
//! nothing, so nothing in it depends on the sample rate.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Passthrough, Role};
use crate::instparams::{FM, FM_FIELDS};
use crate::instrument::InstrumentInfo;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/fmParams.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 100,
    key: "fmParams",
    name: "FM",
    role: Role::Params,
    about: "An FM synth: four operators in eleven algorithms, with feedback and a filter with its own envelope. Good for bells, electric pianos and sharp basses.",
    fields: &[
        Field::linear("ops.0.level", "Operator 1 level", 0.0, 1.0, 1.0, "")
            .param("FM operator 1 level"),
        Field::linear("ops.1.level", "Operator 2 level", 0.0, 1.0, 0.35, "")
            .param("FM operator 2 level"),
        Field::linear("ops.2.level", "Operator 3 level", 0.0, 1.0, 0.0, "")
            .param("FM operator 3 level"),
        Field::linear("ops.3.level", "Operator 4 level", 0.0, 1.0, 0.0, "")
            .param("FM operator 4 level"),
        Field::log("ops.1.ratio", "Operator 2 ratio", 0.5, 48.0, 1.0, "")
            .param("FM operator 2 ratio"),
        Field::log("ops.2.ratio", "Operator 3 ratio", 0.5, 48.0, 2.0, "")
            .param("FM operator 3 ratio"),
        Field::log("ops.3.ratio", "Operator 4 ratio", 0.5, 48.0, 3.0, "")
            .param("FM operator 4 ratio"),
        Field::linear("feedback", "Feedback", 0.0, 1.0, 0.0, "")
            .param("FM feedback"),
        Field::log("cutoff", "Cutoff", 20.0, 20000.0, 8000.0, "Hz")
            .param("FM cutoff"),
        Field::linear("resonance", "Resonance", 0.0, 1.0, 0.1, "")
            .param("FM resonance"),
        Field::linear("filterEnv", "Filter envelope", -1.0, 1.0, 0.0, "")
            .param("FM filter envelope"),
        Field::log("lfoRate", "Vibrato rate", 0.01, 40.0, 5.0, "Hz")
            .param("FM vibrato rate"),
        Field::linear("vibrato", "Vibrato", 0.0, 2.0, 0.0, "st")
            .param("FM vibrato"),
        Field::linear("glide", "Glide", 0.0, 5000.0, 0.0, "ms")
            .param("FM glide"),
        Field::linear("gain", "Volume", -60.0, 12.0, -12.0, "dB")
            .param("FM volume"),
    ],
    extra: &[
        Field::flag("on", "On", true),
    ],
    ..Manifest::NONE
};

/// Its kind (its code is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(FM, "fmParams", FM_FIELDS.len(), Role::Params, |_| {
    Box::new(Passthrough)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
