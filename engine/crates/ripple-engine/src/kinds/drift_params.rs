//! The holder of Drift's automatable parameters (code [`crate::instparams::DRIFT`], role
//! [`Role::Params`]): its numbers are the fields of [`crate::instparams::DRIFT_FIELDS`], in order,
//! which the track lays over the instrument's own settings ([`crate::instparams`]). It runs
//! nothing, so nothing in it depends on the sample rate.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Passthrough, Role};
use crate::instparams::{DRIFT, DRIFT_FIELDS};
use crate::instrument::InstrumentInfo;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/driftParams.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 99,
    key: "driftParams",
    name: "Drift",
    role: Role::Params,
    about: "An analogue-style synth: a shaped oscillator, a second one and noise into a 12 or 24 dB filter that drifts a little per voice. Two envelopes, an LFO and a modulation slot. It plays poly, mono with glide or stereo.",
    fields: &[
        Field::linear("shape", "Shape", 0.0, 1.0, 0.0, "")
            .param("Drift shape"),
        Field::linear("detune", "Osc 2 detune", -12.0, 12.0, 0.07, "st")
            .param("Drift osc 2 detune"),
        Field::linear("level1", "Osc 1 level", 0.0, 1.0, 0.8, "")
            .param("Drift osc 1 level"),
        Field::linear("level2", "Osc 2 level", 0.0, 1.0, 0.5, "")
            .param("Drift osc 2 level"),
        Field::linear("noise", "Noise", 0.0, 1.0, 0.0, "")
            .param("Drift noise"),
        Field::log("cutoff", "Cutoff", 20.0, 20000.0, 2400.0, "Hz")
            .param("Drift cutoff"),
        Field::linear("resonance", "Resonance", 0.0, 1.0, 0.2, "")
            .param("Drift resonance"),
        Field::log("hp", "High pass", 10.0, 2000.0, 10.0, "Hz")
            .param("Drift high pass"),
        Field::linear("envAmount", "Filter envelope", -1.0, 1.0, 0.3, "")
            .param("Drift filter envelope"),
        Field::linear("drift", "Drift", 0.0, 1.0, 0.3, "")
            .param("Drift drift"),
        Field::log("lfoRate", "LFO rate", 0.01, 40.0, 2.0, "Hz")
            .param("Drift LFO rate"),
        Field::linear("lfoAmount", "LFO amount", 0.0, 1.0, 0.0, "")
            .param("Drift LFO amount"),
        Field::linear("modAmount", "Mod amount", -1.0, 1.0, 0.0, "")
            .param("Drift mod amount"),
        Field::log("amp.attack", "Amp attack", 0.1, 10000.0, 2.0, "ms")
            .param("Drift amp attack"),
        Field::log("amp.decay", "Amp decay", 1.0, 20000.0, 600.0, "ms")
            .param("Drift amp decay"),
        Field::linear("amp.sustain", "Amp sustain", 0.0, 1.0, 0.7, "")
            .param("Drift amp sustain"),
        Field::log("amp.release", "Amp release", 1.0, 20000.0, 250.0, "ms")
            .param("Drift amp release"),
        Field::linear("glide", "Glide", 0.0, 5000.0, 0.0, "ms")
            .param("Drift glide"),
        Field::linear("spread", "Spread", 0.0, 1.0, 0.5, "")
            .param("Drift spread"),
        Field::linear("gain", "Volume", -60.0, 12.0, -12.0, "dB")
            .param("Drift volume"),
    ],
    extra: &[
        Field::flag("on", "On", true),
    ],
    ..Manifest::NONE
};

/// Its kind (its code is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(DRIFT, "driftParams", DRIFT_FIELDS.len(), Role::Params, |_| {
    Box::new(Passthrough)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
