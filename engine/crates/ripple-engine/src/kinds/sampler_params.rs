//! The holder of the Sampler's automatable parameters (code [`crate::instparams::SAMPLER`], role
//! [`Role::Params`]): its numbers are the fields of [`crate::instparams::SAMPLER_FIELDS`], in order,
//! which the track lays over the instrument's own settings ([`crate::instparams`]). It runs
//! nothing, so nothing in it depends on the sample rate.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Passthrough, Role};
use crate::instparams::{SAMPLER, SAMPLER_FIELDS};
use crate::instrument::InstrumentInfo;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/samplerParams.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 97,
    key: "samplerParams",
    name: "Sampler",
    role: Role::Params,
    about: "Plays a sample across the keyboard. Classic mode plays it as an instrument, One-Shot plays it to the end, and Slice cuts it into up to 128 slices on the keys. It has a filter, two envelopes, a loop and warp.",
    fields: &[
        Field::int("transpose", "Transpose", -48.0, 48.0, 0.0).with_unit("st")
            .param("Sampler transpose"),
        Field::linear("fine", "Fine", -100.0, 100.0, 0.0, "ct")
            .param("Sampler fine"),
        Field::linear("start", "Start", 0.0, 1.0, 0.0, "")
            .param("Sampler start"),
        Field::log("cutoff", "Cutoff", 20.0, 20000.0, 8000.0, "Hz")
            .param("Sampler cutoff"),
        Field::linear("resonance", "Resonance", 0.0, 0.98, 0.2, "")
            .param("Sampler resonance"),
        Field::linear("filterEnv", "Filter envelope", -8.0, 8.0, 0.0, "oct")
            .param("Sampler filter envelope"),
        Field::log("amp.attack", "Amp attack", 0.1, 10000.0, 1.0, "ms")
            .param("Sampler amp attack"),
        Field::log("amp.decay", "Amp decay", 1.0, 20000.0, 500.0, "ms")
            .param("Sampler amp decay"),
        Field::linear("amp.sustain", "Amp sustain", 0.0, 1.0, 1.0, "")
            .param("Sampler amp sustain"),
        Field::log("amp.release", "Amp release", 1.0, 20000.0, 200.0, "ms")
            .param("Sampler amp release"),
        Field::linear("gain", "Volume", -48.0, 12.0, 0.0, "dB")
            .param("Sampler volume"),
        Field::linear("pan", "Pan", -1.0, 1.0, 0.0, "")
            .param("Sampler pan"),
    ],
    extra: &[
        Field::flag("on", "On", true),
    ],
    ..Manifest::NONE
};

/// Its kind (its code is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(SAMPLER, "samplerParams", SAMPLER_FIELDS.len(), Role::Params, |_| {
    Box::new(Passthrough)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
