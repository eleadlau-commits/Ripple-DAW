//! The built-in devices' parameters that automation can move, and how a value lands in a
//! device's settings. Pure: the engine reads an envelope each block, puts the values into a copy
//! of the track's settings with [`DeviceParam::apply`], and re-sets a device only when its
//! settings changed. The devices glide their own coefficients across a block, so a ramp is smooth.

use crate::devices::{Device, GateSettings, SaturatorSettings, UtilitySettings};
use crate::effects::{
    AutoFilterSettings, ChorusSettings, DelayFxSettings, MultibandSettings, PhaserSettings,
    ReverbFxSettings,
};
use crate::fx::{CompSettings, EqSettings};
use crate::midifx::MidiFxSettings;

/// Every built-in device's settings on a track, as set (before automation) or as applied.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DeviceSettings {
    pub eq: EqSettings,
    pub comp: CompSettings,
    pub saturator: SaturatorSettings,
    pub gate: GateSettings,
    pub utility: UtilitySettings,
    pub auto_filter: AutoFilterSettings,
    pub chorus: ChorusSettings,
    pub phaser: PhaserSettings,
    pub reverb: ReverbFxSettings,
    pub delay: DelayFxSettings,
    pub multiband: MultibandSettings,
    /// The MIDI effects before the instrument.
    pub midi: MidiFxSettings,
    pub glue: crate::inserts::GlueSettings,
    pub limiter: crate::master::LimiterSettings,
    pub eq8: crate::inserts::Eq8Settings,
    pub redux: crate::inserts::ReduxSettings,
}

impl DeviceSettings {
    /// Which of the Reverb, Delay, Auto Filter, Chorus, Phaser, Multiband, Glue, Limiter, EQ
    /// Eight and Redux are on, a bit each in that order (bit `code - 6` of [`Device`]), so a
    /// track can skip the rest cheaply.
    pub fn effects_on(&self) -> u16 {
        [
            self.reverb.on,
            self.delay.on,
            self.auto_filter.on,
            self.chorus.on,
            self.phaser.on,
            self.multiband.on,
            self.glue.on,
            self.limiter.on,
            self.eq8.on,
            self.redux.on,
        ]
        .iter()
        .enumerate()
        .fold(0, |m, (i, on)| m | ((*on as u16) << i))
    }
}

/// One automatable parameter of a built-in device. Switches (on, curve, mono) aren't here:
/// they change what a device is, not how much.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceParam {
    EqCut,
    EqLowFreq,
    EqLow,
    EqMidFreq,
    EqMid,
    EqMidQ,
    EqHighFreq,
    EqHigh,
    CompThreshold,
    CompRatio,
    CompAttack,
    CompRelease,
    CompMakeup,
    SatDrive,
    SatTone,
    SatMix,
    SatOutput,
    GateThreshold,
    GateRange,
    GateRelease,
    UtilGain,
    UtilWidth,
    // Added later: new codes go at the end, so saved automation keeps its meaning.
    FilterCutoff,
    FilterResonance,
    FilterDrive,
    FilterLfoAmount,
    FilterLfoRate,
    FilterEnvAmount,
    FilterMix,
    ChorusRate,
    ChorusDepth,
    ChorusFeedback,
    ChorusMix,
    PhaserFreq,
    PhaserRate,
    PhaserDepth,
    PhaserFeedback,
    PhaserMix,
    ReverbSize,
    ReverbDamp,
    ReverbMix,
    DelayTime,
    DelayFeedback,
    DelayTone,
    DelayMix,
    MbLowFreq,
    MbHighFreq,
    MbAmount,
    MbLowGain,
    MbMidGain,
    MbHighGain,
    MbOutput,
    // The MIDI effects (midifx.rs).
    ArpRate,
    ArpGate,
    LengthBeats,
    RandomChance,
    VelDrive,
    VelLow,
    VelHigh,
    VelRandom,
}

/// How many there are; their codes are 0..DEVICE_PARAMS in the order of [`DeviceParam::ALL`].
pub const DEVICE_PARAMS: usize = 60;

impl DeviceParam {
    pub const ALL: [DeviceParam; DEVICE_PARAMS] = {
        use DeviceParam::*;
        [
            EqCut,
            EqLowFreq,
            EqLow,
            EqMidFreq,
            EqMid,
            EqMidQ,
            EqHighFreq,
            EqHigh,
            CompThreshold,
            CompRatio,
            CompAttack,
            CompRelease,
            CompMakeup,
            SatDrive,
            SatTone,
            SatMix,
            SatOutput,
            GateThreshold,
            GateRange,
            GateRelease,
            UtilGain,
            UtilWidth,
            FilterCutoff,
            FilterResonance,
            FilterDrive,
            FilterLfoAmount,
            FilterLfoRate,
            FilterEnvAmount,
            FilterMix,
            ChorusRate,
            ChorusDepth,
            ChorusFeedback,
            ChorusMix,
            PhaserFreq,
            PhaserRate,
            PhaserDepth,
            PhaserFeedback,
            PhaserMix,
            ReverbSize,
            ReverbDamp,
            ReverbMix,
            DelayTime,
            DelayFeedback,
            DelayTone,
            DelayMix,
            MbLowFreq,
            MbHighFreq,
            MbAmount,
            MbLowGain,
            MbMidGain,
            MbHighGain,
            MbOutput,
            ArpRate,
            ArpGate,
            LengthBeats,
            RandomChance,
            VelDrive,
            VelLow,
            VelHigh,
            VelRandom,
        ]
    };

    pub fn code(self) -> usize {
        self as usize
    }

    pub fn from_code(code: usize) -> Option<Self> {
        Self::ALL.get(code).copied()
    }

    /// The device it belongs to (none for a MIDI effect's: those sit before the instrument).
    pub fn device(self) -> Option<Device> {
        use DeviceParam::*;
        Some(match self {
            EqCut | EqLowFreq | EqLow | EqMidFreq | EqMid | EqMidQ | EqHighFreq | EqHigh => {
                Device::Eq
            }
            CompThreshold | CompRatio | CompAttack | CompRelease | CompMakeup => Device::Comp,
            SatDrive | SatTone | SatMix | SatOutput => Device::Saturator,
            GateThreshold | GateRange | GateRelease => Device::Gate,
            UtilGain | UtilWidth => Device::Utility,
            FilterCutoff | FilterResonance | FilterDrive | FilterLfoAmount | FilterLfoRate
            | FilterEnvAmount | FilterMix => Device::AutoFilter,
            ChorusRate | ChorusDepth | ChorusFeedback | ChorusMix => Device::Chorus,
            PhaserFreq | PhaserRate | PhaserDepth | PhaserFeedback | PhaserMix => Device::Phaser,
            ReverbSize | ReverbDamp | ReverbMix => Device::Reverb,
            DelayTime | DelayFeedback | DelayTone | DelayMix => Device::Delay,
            MbLowFreq | MbHighFreq | MbAmount | MbLowGain | MbMidGain | MbHighGain | MbOutput => {
                Device::Multiband
            }
            ArpRate | ArpGate | LengthBeats | RandomChance | VelDrive | VelLow | VelHigh
            | VelRandom => return None,
        })
    }

    /// The range a value is held to, in the parameter's own unit (Hz, dB, ms, ratio, 0..1): the
    /// same as the page's (core/lite.js AUTOMATABLE).
    pub fn range(self) -> (f32, f32) {
        use DeviceParam::*;
        match self {
            EqCut => (0.0, 1000.0),
            EqLowFreq => (20.0, 1000.0),
            EqMidFreq => (50.0, 18_000.0),
            EqHighFreq => (1000.0, 20_000.0),
            EqLow | EqMid | EqHigh => (-24.0, 24.0),
            EqMidQ => (0.1, 18.0),
            CompThreshold => (-60.0, 0.0),
            CompRatio => (1.0, 100.0),
            CompAttack => (0.1, 300.0),
            CompRelease => (5.0, 3000.0),
            CompMakeup => (-12.0, 36.0),
            SatDrive => (0.0, 36.0),
            SatTone => (-12.0, 12.0),
            SatMix => (0.0, 1.0),
            SatOutput => (-24.0, 12.0),
            GateThreshold => (-80.0, 0.0),
            GateRange => (-80.0, 0.0),
            GateRelease => (1.0, 3000.0),
            UtilGain => (-36.0, 36.0),
            UtilWidth => (0.0, 4.0),
            FilterCutoff => (20.0, 20_000.0),
            FilterResonance => (0.0, 1.0),
            FilterDrive => (0.0, 24.0),
            FilterLfoAmount => (0.0, 1.0),
            FilterLfoRate => (0.01, 40.0),
            FilterEnvAmount => (-1.0, 1.0),
            FilterMix | ChorusDepth | ChorusMix | PhaserDepth | PhaserMix => (0.0, 1.0),
            ChorusRate => (0.01, 20.0),
            ChorusFeedback => (-0.9, 0.9),
            PhaserFreq => (20.0, 18_000.0),
            PhaserRate => (0.01, 40.0),
            PhaserFeedback => (-0.95, 0.95),
            ReverbSize | ReverbDamp | ReverbMix | DelayMix | MbAmount => (0.0, 1.0),
            DelayTime => (1.0, 4000.0),
            DelayFeedback => (0.0, 0.95),
            DelayTone => (200.0, 20_000.0),
            MbLowFreq => (30.0, 2000.0),
            MbHighFreq => (400.0, 16_000.0),
            MbLowGain | MbMidGain | MbHighGain | MbOutput => (-24.0, 24.0),
            ArpRate => (1.0 / 32.0, 4.0),
            ArpGate => (0.05, 1.0),
            LengthBeats => (1.0 / 64.0, 16.0),
            RandomChance | VelLow | VelHigh | VelRandom => (0.0, 1.0),
            VelDrive => (-1.0, 1.0),
        }
    }

    /// Puts `value` (held to [`range`](Self::range)) into the settings.
    pub fn apply(self, s: &mut DeviceSettings, value: f32) {
        use DeviceParam::*;
        let (lo, hi) = self.range();
        let v = if value.is_finite() {
            value.clamp(lo, hi)
        } else {
            lo
        };
        match self {
            EqCut => s.eq.cut = v,
            EqLowFreq => s.eq.low_freq = v,
            EqLow => s.eq.low_db = v,
            EqMidFreq => s.eq.mid_freq = v,
            EqMid => s.eq.mid_db = v,
            EqMidQ => s.eq.mid_q = v,
            EqHighFreq => s.eq.high_freq = v,
            EqHigh => s.eq.high_db = v,
            CompThreshold => s.comp.threshold_db = v,
            CompRatio => s.comp.ratio = v,
            CompAttack => s.comp.attack_ms = v,
            CompRelease => s.comp.release_ms = v,
            CompMakeup => s.comp.makeup_db = v,
            SatDrive => s.saturator.drive_db = v,
            SatTone => s.saturator.tone_db = v,
            SatMix => s.saturator.mix = v,
            SatOutput => s.saturator.output_db = v,
            GateThreshold => s.gate.threshold_db = v,
            GateRange => s.gate.range_db = v,
            GateRelease => s.gate.release_ms = v,
            UtilGain => s.utility.gain_db = v,
            UtilWidth => s.utility.width = v,
            FilterCutoff => s.auto_filter.cutoff = v,
            FilterResonance => s.auto_filter.resonance = v,
            FilterDrive => s.auto_filter.drive_db = v,
            FilterLfoAmount => s.auto_filter.lfo_amount = v,
            FilterLfoRate => s.auto_filter.lfo_rate = v,
            FilterEnvAmount => s.auto_filter.env_amount = v,
            FilterMix => s.auto_filter.mix = v,
            ChorusRate => s.chorus.rate = v,
            ChorusDepth => s.chorus.depth = v,
            ChorusFeedback => s.chorus.feedback = v,
            ChorusMix => s.chorus.mix = v,
            PhaserFreq => s.phaser.freq = v,
            PhaserRate => s.phaser.rate = v,
            PhaserDepth => s.phaser.depth = v,
            PhaserFeedback => s.phaser.feedback = v,
            PhaserMix => s.phaser.mix = v,
            ReverbSize => s.reverb.size = v,
            ReverbDamp => s.reverb.damp = v,
            ReverbMix => s.reverb.mix = v,
            // Automating the time takes it off the tempo: it is in ms.
            DelayTime => {
                s.delay.ms = v;
                s.delay.sync = false;
            }
            DelayFeedback => s.delay.feedback = v,
            DelayTone => s.delay.tone = v,
            DelayMix => s.delay.mix = v,
            MbLowFreq => s.multiband.low_freq = v,
            MbHighFreq => s.multiband.high_freq = v,
            MbAmount => s.multiband.amount = v,
            MbLowGain => s.multiband.bands[0].gain_db = v,
            MbMidGain => s.multiband.bands[1].gain_db = v,
            MbHighGain => s.multiband.bands[2].gain_db = v,
            MbOutput => s.multiband.output_db = v,
            ArpRate => s.midi.arp.rate = v,
            ArpGate => s.midi.arp.gate = v,
            LengthBeats => s.midi.length.beats = v,
            RandomChance => s.midi.random.chance = v,
            VelDrive => s.midi.velocity.drive = v,
            VelLow => s.midi.velocity.low = v,
            VelHigh => s.midi.velocity.high = v,
            VelRandom => s.midi.velocity.random = v,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip_and_values_stay_in_range() {
        for (i, p) in DeviceParam::ALL.iter().enumerate() {
            assert_eq!(p.code(), i);
            assert_eq!(DeviceParam::from_code(i), Some(*p));
            let (lo, hi) = p.range();
            assert!(lo < hi);
        }
        assert_eq!(DeviceParam::from_code(DEVICE_PARAMS), None);
        let mut s = DeviceSettings::default();
        DeviceParam::CompThreshold.apply(&mut s, -200.0);
        assert_eq!(s.comp.threshold_db, -60.0);
        DeviceParam::UtilWidth.apply(&mut s, f32::NAN);
        assert_eq!(s.utility.width, 0.0);
        DeviceParam::EqMid.apply(&mut s, 3.5);
        assert_eq!(s.eq.mid_db, 3.5);
        assert_eq!(DeviceParam::EqMid.device(), Some(Device::Eq));
        assert_eq!(DeviceParam::GateRange.device(), Some(Device::Gate));
        assert_eq!(DeviceParam::ArpGate.device(), None);
        assert_eq!(DeviceParam::MbOutput.code(), 51);
        DeviceParam::ArpGate.apply(&mut s, 2.0);
        assert_eq!(s.midi.arp.gate, 1.0);
        // Codes saved before these devices keep their meaning; the new ones follow.
        assert_eq!(DeviceParam::UtilWidth.code(), 21);
        assert_eq!(DeviceParam::FilterCutoff.code(), 22);
        assert_eq!(DeviceParam::VelRandom.code(), DEVICE_PARAMS - 1);
        DeviceParam::MbHighGain.apply(&mut s, 3.0);
        assert_eq!(s.multiband.bands[2].gain_db, 3.0);
        DeviceParam::DelayTime.apply(&mut s, 250.0);
        assert!(!s.delay.sync && s.delay.ms == 250.0);
        assert_eq!(DeviceParam::ChorusMix.device(), Some(Device::Chorus));
        assert_eq!(s.effects_on(), 0);
        s.chorus.on = true;
        s.multiband.on = true;
        assert_eq!(s.effects_on(), 0b101000);
    }
}
