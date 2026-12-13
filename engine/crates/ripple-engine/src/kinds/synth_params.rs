//! The holder of the built-in synth's automatable parameters (code [`crate::instparams::SYNTH`], role
//! [`Role::Params`]): its numbers are the fields of [`crate::instparams::SYNTH_FIELDS`], in order,
//! which the track lays over the instrument's own settings ([`crate::instparams`]). It runs
//! nothing, so nothing in it depends on the sample rate.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Passthrough, Role};
use crate::instparams::{SYNTH, SYNTH_FIELDS};
use crate::instrument::InstrumentInfo;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/synthParams.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 96,
    key: "synthParams",
    name: "Synth",
    role: Role::Params,
    about: "The built-in synth: two band-limited oscillators and a sub, a resonant low pass with its own envelope, and sixteen voices. Its presets cover basses, pads, leads, plucks and keys.",
    fields: &[
        Field::log("cutoff", "Cutoff", 20.0, 20000.0, 2400.0, "Hz")
            .param("Synth cutoff"),
        Field::linear("resonance", "Resonance", 0.0, 0.98, 0.2, "")
            .param("Synth resonance"),
        Field::linear("filterEnv", "Filter envelope", -8.0, 8.0, 2.0, "oct")
            .param("Synth filter envelope"),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "")
            .param("Synth osc 2"),
        Field::linear("sub", "Sub", 0.0, 1.0, 0.0, "")
            .param("Synth sub"),
        Field::linear("cents", "Detune", -100.0, 100.0, 7.0, "ct")
            .param("Synth detune"),
        Field::log("amp.attack", "Amp attack", 0.1, 10000.0, 3.0, "ms")
            .param("Synth amp attack"),
        Field::log("amp.decay", "Amp decay", 1.0, 20000.0, 300.0, "ms")
            .param("Synth amp decay"),
        Field::linear("amp.sustain", "Amp sustain", 0.0, 1.0, 0.7, "")
            .param("Synth amp sustain"),
        Field::log("amp.release", "Amp release", 1.0, 20000.0, 250.0, "ms")
            .param("Synth amp release"),
        Field::log("filter.attack", "Filter attack", 0.1, 10000.0, 2.0, "ms")
            .param("Synth filter attack"),
        Field::log("filter.decay", "Filter decay", 1.0, 20000.0, 400.0, "ms")
            .param("Synth filter decay"),
        Field::linear("gain", "Volume", -48.0, 12.0, -12.0, "dB")
            .param("Synth volume"),
    ],
    extra: &[
        Field::flag("on", "On", true),
    ],
    ..Manifest::NONE
};

/// Its kind (its code is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(SYNTH, "synthParams", SYNTH_FIELDS.len(), Role::Params, |_| {
    Box::new(Passthrough)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
