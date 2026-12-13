//! The device registry: every kind of device the engine can make (audio effects, MIDI effects,
//! modulators, racks, instruments' parameters) and every registered instrument, by module.
//!
//! **Adding a device** is a file of its own in `src/kinds/` (see [`auto_pan`], the reference)
//! with `pub const KINDS: &[KindInfo]` and `pub const INSTRUMENTS: &[InstrumentInfo]` (either
//! may be empty), and one line in `devices` below. Nothing else in the engine changes; see
//! `docs/devices.md`.
//!
//! The registry is read on the control side only ([`crate::chain::make`],
//! [`crate::instrument::Builtin::new`], [`crate::sampler::Kind::from_index`]): the audio thread
//! runs what was made, a [`crate::chain::Unit`] through the one call per block it always had, or
//! an [`crate::instrument::Instrument`] through one call per stretch of a block.

use crate::chain::KindInfo;
use crate::instrument::InstrumentInfo;

/// What the devices' rate tests share (tests only).
#[cfg(test)]
pub(crate) mod rate_check;

macro_rules! registry {
    (
        kinds: [$($k:ident),* $(,)?],
        instruments: [$($i:ident),* $(,)?],
        devices: [$($d:ident),* $(,)?] $(,)?
    ) => {
        $(pub mod $d;)*

        /// Every kind, by module (look one up with [`crate::chain::kind`]).
        pub const KINDS: &[&[KindInfo]] = &[$(crate::$k::KINDS,)* $($d::KINDS,)*];

        /// Every registered instrument, by module, in the order [`crate::sampler::Kind::Unit`]
        /// counts them.
        pub const INSTRUMENTS: &[&[InstrumentInfo]] =
            &[$(crate::$i::INSTRUMENTS,)* $($d::INSTRUMENTS,)*];
    };
}

registry! {
    // Kinds in the shared files they were first written in (each has `pub const KINDS`).
    kinds: [analog, electric],
    // Instruments in files of their own at the crate root (each has `pub const INSTRUMENTS`).
    instruments: [analog, electric],
    // Devices in files of their own under src/kinds/: one line each.
    devices: [
        // The round-one devices, codes 1..15 (M28: each in a file of its own).
        eq,
        comp,
        saturator,
        gate,
        utility,
        reverb,
        delay,
        auto_filter,
        chorus,
        phaser,
        multiband,
        glue,
        limiter,
        eq8,
        redux,
        // The MIDI effects, codes 32..37 (M28).
        midi_arp,
        midi_chord,
        midi_scale,
        midi_length,
        midi_random,
        midi_velocity,
        // The racks, codes 64..67 (M28).
        audio_rack,
        instrument_rack,
        drum_rack,
        midi_rack,
        // The modulators, codes 84..86 (M28).
        lfo,
        env_follower,
        shaper,
        // The built-in instruments' parameters' holders, codes 96..101 (M28).
        synth_params,
        sampler_params,
        wavetable_params,
        drift_params,
        fm_params,
        drum_sampler_params,
        auto_pan,
        granulator,
        clipper,
        transient_shaper,
        tape,
        drum_synth,
        modal,
        tension,
        filter_delay,
        looper,
        channel_eq,
        eq_three,
        dynamic_tube,
        auto_shift,
        midi_shaper,
        looplet,
        collision,
        meld,
        poli,
        bass,
        console_eq,
        program_eq,
        fet_comp,
        opto_comp,
        bus_comp,
        // Effects round six (M22).
        overdrive,
        align_delay,
        spectral_blur,
        re_enveloper,
        pitch_hack,
        gated_delay,
        color_limiter,
        pitch_loop,
        cc_control,
        midi_pitch,
        note_echo,
        mpe_control,
        expression_control,
        envelope_midi,
        pd_effect,
        pd_midi,
        pd_instrument,
        // External devices (M23 W2): the interface's own channels (crate::external).
        external_fx,
        external_instrument,
        // The CV set and MIDI Monitor (M23, W3).
        cv_io,
        cv_utility,
        cv_lfo,
        cv_shaper,
        cv_follower,
        cv_in,
        cv_clock,
        cv_instrument,
        cv_triggers,
        midi_monitor,
        // Effects rounds two to four (M28): first written in shared files, now one each.
        echo,
        drum_buss,
        roar,
        shifter,
        vocoder,
        hybrid,
        beat_repeat,
        grain_delay,
        amp,
        cabinet,
        corpus,
        spectral_resonator,
        spectral_time,
        pedal,
        erosion,
        vinyl,
        resonators,
        spectrum,
        tuner,
    ],
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{kinds, FLOATS};
    use crate::instrument::{instruments, SYNTH3_FLOATS};

    #[test]
    fn codes_and_names_are_unique() {
        let all: Vec<_> = kinds().collect();
        for (i, k) in all.iter().enumerate() {
            assert!(
                all[..i]
                    .iter()
                    .all(|o| o.code != k.code && o.name != k.name),
                "{k:?}"
            );
            assert!(k.floats <= FLOATS, "{k:?}");
        }
        let all: Vec<_> = instruments().collect();
        for (i, k) in all.iter().enumerate() {
            assert!(
                all[..i]
                    .iter()
                    .all(|o| o.code != k.code && o.name != k.name),
                "{k:?}"
            );
            // 0..5 are the fixed kinds (sampler::Kind), 1 also the Sampler's modes.
            assert!(k.code > 5, "{k:?}");
            assert!(k.floats <= SYNTH3_FLOATS, "{k:?}");
            let mut u = (k.make)(&crate::instrument::InstrumentCtx::standard(4));
            let v = vec![0.0; SYNTH3_FLOATS];
            u.set(&v);
            assert!(!u.active());
        }
        assert!(INSTRUMENTS.iter().map(|m| m.len()).sum::<usize>() < 256);
        // An instrument's parameters' holder takes its settings' numbers, one holder each.
        for k in kinds().filter(|k| k.params_for.is_some()) {
            let i = instruments().find(|i| Some(i.code) == k.params_for);
            let i = i.unwrap_or_else(|| panic!("{k:?} holds no instrument's parameters"));
            assert_eq!(k.floats, i.floats, "{k:?}");
            assert!(k.floats <= crate::instparams::MOST, "{k:?}");
            assert_eq!(k.role, crate::chain::Role::Params, "{k:?}");
            assert_eq!(kinds().filter(|o| o.params_for == k.params_for).count(), 1);
        }
    }

    #[test]
    fn every_registered_instrument_has_parameters() {
        // Automation, macros, clip envelopes and knob surfaces reach every instrument (M20
        // referee bug 2): each has a holder of all its settings' numbers.
        for i in instruments() {
            let holder = kinds().find(|k| k.params_for == Some(i.code));
            let holder = holder.unwrap_or_else(|| panic!("{i:?} has no parameters' holder"));
            assert_eq!(holder.floats, i.floats, "{i:?}");
        }
    }
}
