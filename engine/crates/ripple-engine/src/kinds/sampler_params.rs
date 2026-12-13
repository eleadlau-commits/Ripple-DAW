//! The holder of the Sampler's automatable parameters (code [`crate::instparams::SAMPLER`], role
//! [`Role::Params`]): its numbers are the fields of [`crate::instparams::SAMPLER_FIELDS`], in order,
//! which the track lays over the instrument's own settings ([`crate::instparams`]). It runs
//! nothing, so nothing in it depends on the sample rate.

use crate::chain::{KindInfo, Passthrough, Role};
use crate::instparams::{SAMPLER, SAMPLER_FIELDS};
use crate::instrument::InstrumentInfo;

/// Its kind (its code is saved by the page in songs: never change it).
pub const KINDS: &[KindInfo] = &[KindInfo::new(SAMPLER, "samplerParams", SAMPLER_FIELDS.len(), Role::Params, |_| {
    Box::new(Passthrough)
})];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];
