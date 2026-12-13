//! The holder of Wavetable's automatable parameters (code [`crate::instparams::WAVETABLE`], role
//! [`Role::Params`]): its numbers are the fields of [`crate::instparams::WAVETABLE_FIELDS`], in order,
//! which the track lays over the instrument's own settings ([`crate::instparams`]). It runs
//! nothing, so nothing in it depends on the sample rate.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Passthrough, Role};
use crate::instparams::{WAVETABLE, WAVETABLE_FIELDS};
use crate::instrument::InstrumentInfo;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/wavetableParams.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 98,
    key: "wavetableParams",
    name: "Wavetable",
    role: Role::Params,
    about: "Two wavetable oscillators (built-in tables or a sample of your own), a sub and noise, with unison for width, into two filters. Moving the position through a table changes the tone over time.",
    fields: &[
        Field::linear("osc.0.position", "Osc 1 position", 0.0, 1.0, 0.0, "")
            .param("Wavetable osc 1 position"),
        Field::linear("osc.1.position", "Osc 2 position", 0.0, 1.0, 0.5, "")
            .param("Wavetable osc 2 position"),
        Field::linear("osc.0.level", "Osc 1 level", 0.0, 1.0, 0.8, "")
            .param("Wavetable osc 1 level"),
        Field::linear("osc.1.level", "Osc 2 level", 0.0, 1.0, 0.8, "")
            .param("Wavetable osc 2 level"),
        Field::linear("osc.0.detune", "Unison detune", 0.0, 1.0, 0.25, "")
            .param("Wavetable unison detune"),
        Field::linear("sub", "Sub", 0.0, 1.0, 0.0, "")
            .param("Wavetable sub"),
        Field::linear("noise", "Noise", 0.0, 1.0, 0.0, "")
            .param("Wavetable noise"),
        Field::log("filter.0.cutoff", "Filter 1 cutoff", 20.0, 20000.0, 4000.0, "Hz")
            .param("Wavetable filter 1 cutoff"),
        Field::linear("filter.0.resonance", "Filter 1 resonance", 0.0, 1.0, 0.2, "")
            .param("Wavetable filter 1 resonance"),
        Field::linear("filter.0.env", "Filter 1 envelope", -8.0, 8.0, 2.0, "oct")
            .param("Wavetable filter 1 envelope"),
        Field::linear("filter.0.drive", "Filter 1 drive", 0.0, 24.0, 0.0, "dB")
            .param("Wavetable filter 1 drive"),
        Field::log("filter.1.cutoff", "Filter 2 cutoff", 20.0, 20000.0, 200.0, "Hz")
            .param("Wavetable filter 2 cutoff"),
        Field::linear("filter.1.resonance", "Filter 2 resonance", 0.0, 1.0, 0.2, "")
            .param("Wavetable filter 2 resonance"),
        Field::log("env.0.attack", "Amp attack", 0.1, 10000.0, 2.0, "ms")
            .param("Wavetable amp attack"),
        Field::log("env.0.decay", "Amp decay", 1.0, 20000.0, 400.0, "ms")
            .param("Wavetable amp decay"),
        Field::linear("env.0.sustain", "Amp sustain", 0.0, 1.0, 0.8, "")
            .param("Wavetable amp sustain"),
        Field::log("env.0.release", "Amp release", 1.0, 20000.0, 300.0, "ms")
            .param("Wavetable amp release"),
        Field::log("lfo.0.rate", "LFO 1 rate", 0.01, 40.0, 2.0, "Hz")
            .param("Wavetable LFO 1 rate"),
        Field::log("lfo.1.rate", "LFO 2 rate", 0.01, 40.0, 0.3, "Hz")
            .param("Wavetable LFO 2 rate"),
        Field::linear("mods.0.amount", "Mod 1 amount", -1.0, 1.0, 0.0, "")
            .param("Wavetable mod 1 amount"),
        Field::linear("mods.1.amount", "Mod 2 amount", -1.0, 1.0, 0.0, "")
            .param("Wavetable mod 2 amount"),
        Field::linear("gain", "Volume", -48.0, 12.0, -12.0, "dB")
            .param("Wavetable volume"),
    ],
    extra: &[
        Field::flag("on", "On", true),
    ],
    ..Manifest::NONE
};

/// Its kind (its code is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(WAVETABLE, "wavetableParams", WAVETABLE_FIELDS.len(), Role::Params, |_| {
    Box::new(Passthrough)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
