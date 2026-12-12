//! The built-in instruments' automatable parameters (M19, referee gap G1): what automation,
//! rack macros, clip envelopes and knob surfaces can move on the synth, the Sampler, Wavetable,
//! Drift, FM and a Drum Sampler.
//!
//! Each instrument a track or a rack's chain plays has a parameter holder in the owner's free
//! chain ([`crate::chain`], kinds [`SYNTH`] onwards, role [`crate::chain::Role::Params`]) in a
//! slot of its own past the devices' ([`crate::chain::FreeChain::params_slot`]: the track's
//! instrument, then chain 0, 1, ...). Its numbers are the parameters below in order, so
//! everything that moves a device's numbers moves them too (automation codes, macro mappings,
//! a clip's envelopes); the track then lays them over the instrument's own settings
//! ([`crate::instrument::Builtin::set_params`]). The page lists the same fields in the same
//! order (`core/lite.js` DEVICE_KINDS, checked by `core/tests/instparams.test.js`). Pure.

use crate::chain::{KindInfo, Passthrough, Role};
use crate::drift::DriftSettings;
use crate::fm::FmSettings;
use crate::sampler::{PadSettings, SamplerSettings};
use crate::synth::{Adsr, SynthSettings};
use crate::wavetable::WavetableSettings;

/// The parameter holders' kind codes (one per instrument).
pub const SYNTH: u16 = 96;
pub const SAMPLER: u16 = 97;
pub const WAVETABLE: u16 = 98;
pub const DRIFT: u16 = 99;
pub const FM: u16 = 100;
pub const DRUM_SAMPLER: u16 = 101;

/// The holders' kinds (listed in the device registry, [`crate::kinds`]): each runs nothing.
pub const KINDS: &[KindInfo] = &[
    KindInfo::new(
        SYNTH,
        "synthParams",
        SYNTH_FIELDS.len(),
        Role::Params,
        |_| Box::new(Passthrough),
    ),
    KindInfo::new(
        SAMPLER,
        "samplerParams",
        SAMPLER_FIELDS.len(),
        Role::Params,
        |_| Box::new(Passthrough),
    ),
    KindInfo::new(
        WAVETABLE,
        "wavetableParams",
        WAVETABLE_FIELDS.len(),
        Role::Params,
        |_| Box::new(Passthrough),
    ),
    KindInfo::new(
        DRIFT,
        "driftParams",
        DRIFT_FIELDS.len(),
        Role::Params,
        |_| Box::new(Passthrough),
    ),
    KindInfo::new(FM, "fmParams", FM_FIELDS.len(), Role::Params, |_| {
        Box::new(Passthrough)
    }),
    KindInfo::new(
        DRUM_SAMPLER,
        "drumSamplerParams",
        DRUM_SAMPLER_FIELDS.len(),
        Role::Params,
        |_| Box::new(Passthrough),
    ),
];

/// The page's field paths, in the order of the holder's numbers.
pub const SYNTH_FIELDS: [&str; 13] = [
    "cutoff",
    "resonance",
    "filterEnv",
    "mix",
    "sub",
    "cents",
    "amp.attack",
    "amp.decay",
    "amp.sustain",
    "amp.release",
    "filter.attack",
    "filter.decay",
    "gain",
];
pub const SAMPLER_FIELDS: [&str; 12] = [
    "transpose",
    "fine",
    "start",
    "cutoff",
    "resonance",
    "filterEnv",
    "amp.attack",
    "amp.decay",
    "amp.sustain",
    "amp.release",
    "gain",
    "pan",
];
pub const WAVETABLE_FIELDS: [&str; 22] = [
    "osc.0.position",
    "osc.1.position",
    "osc.0.level",
    "osc.1.level",
    "osc.0.detune",
    "sub",
    "noise",
    "filter.0.cutoff",
    "filter.0.resonance",
    "filter.0.env",
    "filter.0.drive",
    "filter.1.cutoff",
    "filter.1.resonance",
    "env.0.attack",
    "env.0.decay",
    "env.0.sustain",
    "env.0.release",
    "lfo.0.rate",
    "lfo.1.rate",
    "mods.0.amount",
    "mods.1.amount",
    "gain",
];
pub const DRIFT_FIELDS: [&str; 20] = [
    "shape",
    "detune",
    "level1",
    "level2",
    "noise",
    "cutoff",
    "resonance",
    "hp",
    "envAmount",
    "drift",
    "lfoRate",
    "lfoAmount",
    "modAmount",
    "amp.attack",
    "amp.decay",
    "amp.sustain",
    "amp.release",
    "glide",
    "spread",
    "gain",
];
pub const FM_FIELDS: [&str; 15] = [
    "ops.0.level",
    "ops.1.level",
    "ops.2.level",
    "ops.3.level",
    "ops.1.ratio",
    "ops.2.ratio",
    "ops.3.ratio",
    "feedback",
    "cutoff",
    "resonance",
    "filterEnv",
    "lfoRate",
    "vibrato",
    "glide",
    "gain",
];
pub const DRUM_SAMPLER_FIELDS: [&str; 8] = [
    "tune",
    "gain",
    "pan",
    "start",
    "amp.attack",
    "amp.decay",
    "amp.sustain",
    "amp.release",
];

/// How many numbers a holder of `code` takes (0 for a code that isn't one).
pub fn count(code: u16) -> usize {
    match code {
        SYNTH => SYNTH_FIELDS.len(),
        SAMPLER => SAMPLER_FIELDS.len(),
        WAVETABLE => WAVETABLE_FIELDS.len(),
        DRIFT => DRIFT_FIELDS.len(),
        FM => FM_FIELDS.len(),
        DRUM_SAMPLER => DRUM_SAMPLER_FIELDS.len(),
        _ => 0,
    }
}

/// The most numbers any holder takes: the largest registered instrument's settings (M25:
/// Looplet's, with its tape motor and ping-pong; before, Analog's), checked against every
/// holder in `kinds::tests`.
pub const MOST: usize = {
    let (a, l) = (
        crate::analog::ANALOG_FLOATS,
        crate::kinds::looplet::LOOPLET_FLOATS,
    );
    if a > l {
        a
    } else {
        l
    }
};

/// What automation and macros move of a holder's numbers: `eff` where it differs from the
/// numbers as set (`base`), NaN (left alone) elsewhere. The instrument's own settings, which
/// the page sends as it changes them (a knob being dragged too), hold the rest.
pub fn moved(eff: &[f32], base: &[f32]) -> [f32; MOST] {
    let mut v = [f32::NAN; MOST];
    for ((o, e), b) in v.iter_mut().zip(eff).zip(base) {
        if e.to_bits() != b.to_bits() {
            *o = *e;
        }
    }
    v
}

/// Sets `x` to `v` held to lo..hi; a value that isn't a number leaves it.
#[inline]
fn put(x: &mut f32, v: f32, lo: f32, hi: f32) {
    if v.is_finite() {
        *x = v.clamp(lo, hi);
    }
}

/// An envelope's four parameters at `v[0..4]` (attack, decay, sustain, release).
fn adsr(e: &mut Adsr, v: &[f32]) {
    put(&mut e.attack_ms, v[0], 0.1, 10_000.0);
    put(&mut e.decay_ms, v[1], 1.0, 20_000.0);
    put(&mut e.sustain, v[2], 0.0, 1.0);
    put(&mut e.release_ms, v[3], 1.0, 20_000.0);
}

/// Lays the holder's numbers over the synth's settings.
pub fn apply_synth(s: &mut SynthSettings, v: &[f32]) {
    if v.len() < SYNTH_FIELDS.len() {
        return;
    }
    put(&mut s.cutoff, v[0], 20.0, 20_000.0);
    put(&mut s.resonance, v[1], 0.0, 0.98);
    put(&mut s.filter_env, v[2], -8.0, 8.0);
    put(&mut s.osc2_mix, v[3], 0.0, 1.0);
    put(&mut s.sub, v[4], 0.0, 1.0);
    put(&mut s.osc2_cents, v[5], -100.0, 100.0);
    adsr(&mut s.amp, &v[6..10]);
    put(&mut s.filter.attack_ms, v[10], 0.1, 10_000.0);
    put(&mut s.filter.decay_ms, v[11], 1.0, 20_000.0);
    put(&mut s.gain_db, v[12], -48.0, 12.0);
}

pub fn apply_sampler(s: &mut SamplerSettings, v: &[f32]) {
    if v.len() < SAMPLER_FIELDS.len() {
        return;
    }
    put(&mut s.transpose, v[0], -48.0, 48.0);
    put(&mut s.fine, v[1], -100.0, 100.0);
    // The start stays before the end.
    put(&mut s.start, v[2], 0.0, (s.end - 0.001).max(0.0));
    put(&mut s.cutoff, v[3], 20.0, 20_000.0);
    put(&mut s.resonance, v[4], 0.0, 0.98);
    put(&mut s.filter_env, v[5], -8.0, 8.0);
    adsr(&mut s.amp, &v[6..10]);
    put(&mut s.gain_db, v[10], -48.0, 12.0);
    put(&mut s.pan, v[11], -1.0, 1.0);
}

pub fn apply_wavetable(s: &mut WavetableSettings, v: &[f32]) {
    if v.len() < WAVETABLE_FIELDS.len() {
        return;
    }
    put(&mut s.osc[0].position, v[0], 0.0, 1.0);
    put(&mut s.osc[1].position, v[1], 0.0, 1.0);
    put(&mut s.osc[0].level, v[2], 0.0, 1.0);
    put(&mut s.osc[1].level, v[3], 0.0, 1.0);
    put(&mut s.osc[0].detune, v[4], 0.0, 1.0);
    put(&mut s.sub, v[5], 0.0, 1.0);
    put(&mut s.noise, v[6], 0.0, 1.0);
    put(&mut s.filter[0].cutoff, v[7], 20.0, 20_000.0);
    put(&mut s.filter[0].resonance, v[8], 0.0, 1.0);
    put(&mut s.filter[0].env, v[9], -8.0, 8.0);
    put(&mut s.filter[0].drive_db, v[10], 0.0, 24.0);
    put(&mut s.filter[1].cutoff, v[11], 20.0, 20_000.0);
    put(&mut s.filter[1].resonance, v[12], 0.0, 1.0);
    adsr(&mut s.env[0], &v[13..17]);
    put(&mut s.lfo[0].rate, v[17], 0.01, 40.0);
    put(&mut s.lfo[1].rate, v[18], 0.01, 40.0);
    put(&mut s.mods[0].amount, v[19], -1.0, 1.0);
    put(&mut s.mods[1].amount, v[20], -1.0, 1.0);
    put(&mut s.gain_db, v[21], -48.0, 12.0);
}

pub fn apply_drift(s: &mut DriftSettings, v: &[f32]) {
    if v.len() < DRIFT_FIELDS.len() {
        return;
    }
    put(&mut s.shape, v[0], 0.0, 1.0);
    put(&mut s.detune, v[1], -12.0, 12.0);
    put(&mut s.level1, v[2], 0.0, 1.0);
    put(&mut s.level2, v[3], 0.0, 1.0);
    put(&mut s.noise, v[4], 0.0, 1.0);
    put(&mut s.cutoff, v[5], 20.0, 20_000.0);
    put(&mut s.res, v[6], 0.0, 1.0);
    put(&mut s.hp, v[7], 10.0, 2000.0);
    put(&mut s.env_amount, v[8], -1.0, 1.0);
    put(&mut s.drift, v[9], 0.0, 1.0);
    put(&mut s.lfo_rate, v[10], 0.01, 40.0);
    put(&mut s.lfo_amount, v[11], 0.0, 1.0);
    put(&mut s.mod_amount, v[12], -1.0, 1.0);
    adsr(&mut s.amp, &v[13..17]);
    put(&mut s.glide_ms, v[17], 0.0, 5000.0);
    put(&mut s.spread, v[18], 0.0, 1.0);
    put(&mut s.gain_db, v[19], -60.0, 12.0);
}

pub fn apply_fm(s: &mut FmSettings, v: &[f32]) {
    if v.len() < FM_FIELDS.len() {
        return;
    }
    for k in 0..4 {
        put(&mut s.ops[k].level, v[k], 0.0, 1.0);
    }
    for k in 1..4 {
        put(&mut s.ops[k].ratio, v[3 + k], 0.5, 48.0);
    }
    put(&mut s.feedback, v[7], 0.0, 1.0);
    put(&mut s.cutoff, v[8], 20.0, 20_000.0);
    put(&mut s.res, v[9], 0.0, 1.0);
    put(&mut s.filter_env, v[10], -1.0, 1.0);
    put(&mut s.lfo_rate, v[11], 0.01, 40.0);
    put(&mut s.lfo_pitch, v[12], 0.0, 2.0);
    put(&mut s.glide_ms, v[13], 0.0, 5000.0);
    put(&mut s.gain_db, v[14], -60.0, 12.0);
}

pub fn apply_pad(s: &mut PadSettings, v: &[f32]) {
    if v.len() < DRUM_SAMPLER_FIELDS.len() {
        return;
    }
    put(&mut s.tune, v[0], -48.0, 48.0);
    put(&mut s.gain_db, v[1], -48.0, 12.0);
    put(&mut s.pan, v[2], -1.0, 1.0);
    put(&mut s.start, v[3], 0.0, (s.end - 0.001).max(0.0));
    adsr(&mut s.amp, &v[4..8]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_land_on_their_fields_and_stay_in_range() {
        let mut s = SynthSettings::default();
        let mut v = [0.0f32; 13];
        v[0] = 700.0;
        v[1] = 5.0; // past the top
        v[12] = f32::NAN; // not a number: left alone
        v[6..10].copy_from_slice(&[10.0, 200.0, 0.5, 300.0]);
        apply_synth(&mut s, &v);
        assert_eq!(s.cutoff, 700.0);
        assert_eq!(s.resonance, 0.98);
        assert_eq!(s.gain_db, SynthSettings::default().gain_db);
        assert_eq!(s.amp.decay_ms, 200.0);
        let mut f = FmSettings::default();
        let mut v = [0.0f32; 15];
        v[2] = 0.7;
        v[6] = 3.5;
        v[12] = 1.5;
        apply_fm(&mut f, &v);
        assert_eq!(
            (f.ops[2].level, f.ops[3].ratio, f.lfo_pitch),
            (0.7, 3.5, 1.5)
        );
        let mut p = PadSettings {
            end: 0.5,
            ..Default::default()
        };
        apply_pad(&mut p, &[2.0, -6.0, 0.25, 0.9, 1.0, 100.0, 1.0, 50.0]);
        assert_eq!((p.tune, p.gain_db, p.pan), (2.0, -6.0, 0.25));
        assert!(p.start < p.end);
        // Too few numbers change nothing.
        let mut d = DriftSettings::default();
        apply_drift(&mut d, &[1.0; 3]);
        assert_eq!(d, DriftSettings::default());
        assert!(MOST >= (SYNTH..=DRUM_SAMPLER).map(count).max().unwrap());
        let m = moved(&[1.0, 2.0, 3.0], &[1.0, 5.0, 3.0]);
        assert!(m[0].is_nan() && m[1] == 2.0 && m[2].is_nan());
    }
}
