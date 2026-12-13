//! The holder of a Drum Sampler's automatable parameters (code [`crate::instparams::DRUM_SAMPLER`], role
//! [`Role::Params`]): its numbers are the fields of [`crate::instparams::DRUM_SAMPLER_FIELDS`], in order,
//! which the track lays over the instrument's own settings ([`crate::instparams`]). It runs
//! nothing, so nothing in it depends on the sample rate.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Passthrough, Role};
use crate::instparams::{DRUM_SAMPLER, DRUM_SAMPLER_FIELDS};
use crate::instrument::InstrumentInfo;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/drumSamplerParams.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 101,
    key: "drumSamplerParams",
    name: "Drum Sampler",
    role: Role::Params,
    about: "Plays one sample on a Drum Rack pad: tune, volume, pan, start point and an envelope, one-shot or held. Swap to similar sounds with its arrows.",
    fields: &[
        Field::linear("tune", "Tune", -48.0, 48.0, 0.0, "st")
            .param("Drum Sampler tune"),
        Field::linear("gain", "Volume", -48.0, 12.0, 0.0, "dB")
            .param("Drum Sampler volume"),
        Field::linear("pan", "Pan", -1.0, 1.0, 0.0, "")
            .param("Drum Sampler pan"),
        Field::linear("start", "Start", 0.0, 1.0, 0.0, "")
            .param("Drum Sampler start"),
        Field::log("amp.attack", "Amp attack", 0.1, 10000.0, 0.1, "ms")
            .param("Drum Sampler amp attack"),
        Field::log("amp.decay", "Amp decay", 1.0, 20000.0, 1000.0, "ms")
            .param("Drum Sampler amp decay"),
        Field::linear("amp.sustain", "Amp sustain", 0.0, 1.0, 1.0, "")
            .param("Drum Sampler amp sustain"),
        Field::log("amp.release", "Amp release", 1.0, 20000.0, 60.0, "ms")
            .param("Drum Sampler amp release"),
    ],
    extra: &[
        Field::flag("on", "On", true),
    ],
    ..Manifest::NONE
};

/// Its kind (its code is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(DRUM_SAMPLER, "drumSamplerParams", DRUM_SAMPLER_FIELDS.len(), Role::Params, |_| {
    Box::new(Passthrough)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
