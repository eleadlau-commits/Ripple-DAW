//! The holder of a Drum Sampler's automatable parameters (code [`crate::instparams::DRUM_SAMPLER`], role
//! [`Role::Params`]): its numbers are the fields of [`crate::instparams::DRUM_SAMPLER_FIELDS`], in order,
//! which the track lays over the instrument's own settings ([`crate::instparams`]). It runs
//! nothing, so nothing in it depends on the sample rate.

use crate::chain::{KindInfo, Passthrough, Role};
use crate::instparams::{DRUM_SAMPLER, DRUM_SAMPLER_FIELDS};
use crate::instrument::InstrumentInfo;

/// Its kind (its code is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(DRUM_SAMPLER, "drumSamplerParams", DRUM_SAMPLER_FIELDS.len(), Role::Params, |_| {
    Box::new(Passthrough)
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
