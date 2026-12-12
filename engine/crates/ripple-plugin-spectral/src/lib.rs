//! **Ripple Spectral**: the engine's Spectral Resonator into its Spectral Time, as one VST3 and
//! CLAP plug-in (built with `ripple-plugin`), each with its own On switch and every one of its
//! settings as a parameter. The fields are the page's (`core/lite.js` `spectralResonatorOf`,
//! `spectralTimeOf`, and their `layout`), with the same ranges and defaults, except that both
//! devices start on.
//!
//! Spectral Blur (engine code 71) joins as a third device once it is in the registry: one more
//! [`Device`] in [`DEVICES`], after these two, so saved parameter ids stay the same.

use ripple_plugin::spec::{Device, Field, PluginInfo};

/// Spectral Resonator's fields, in its `from_floats` order.
pub const RESONATOR: &[Field] = &[
    Field::flag("on", "On", true),
    Field::linear("pitch", "Pitch", 24.0, 108.0, 48.0, "st"),
    Field::log("decay", "Decay", 10.0, 20000.0, 800.0, "ms"),
    Field::int("harmonics", "Harmonics", 1.0, 64.0, 24.0),
    Field::linear("stretch", "Stretch", -1.0, 1.0, 0.0, ""),
    Field::linear("shift", "Shift", -24.0, 24.0, 0.0, "st"),
    Field::linear("tilt", "Tilt", -1.0, 1.0, -0.3, ""),
    Field::linear("sharpness", "Sharpness", 0.0, 1.0, 0.6, "%"),
    Field::int("unison", "Unison", 1.0, 4.0, 1.0),
    Field::linear("detune", "Detune", 0.0, 50.0, 12.0, "ct"),
    Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "%"),
];

/// Spectral Time's fields, in its `from_floats` order.
pub const TIME: &[Field] = &[
    Field::flag("on", "On", true),
    Field::flag("freeze", "Freeze", false),
    Field::flag("retrigger", "Retrigger", false),
    Field::linear("freezeBeats", "Freeze Beats", 0.25, 16.0, 1.0, "beats"),
    Field::linear("fade", "Fade", 0.0, 2000.0, 100.0, "ms"),
    Field::flag("delay", "Delay On", true),
    Field::flag("sync", "Sync", false),
    Field::linear("beats", "Delay Beats", 0.125, 4.0, 0.5, "beats"),
    Field::log("time", "Delay Time", 20.0, 2000.0, 300.0, "ms"),
    Field::linear("feedback", "Feedback", 0.0, 0.95, 0.5, "%"),
    Field::linear("tilt", "Tilt", -1.0, 1.0, 0.0, ""),
    Field::linear("spray", "Spray", 0.0, 1.0, 0.0, "%"),
    Field::linear("mask", "Mask", -1.0, 1.0, 0.0, ""),
    Field::linear("shift", "Frequency Shift", -1000.0, 1000.0, 0.0, "Hz"),
    Field::linear("stereo", "Stereo", 0.0, 1.0, 0.0, "%"),
    Field::linear("delayMix", "Delay Mix", 0.0, 1.0, 0.5, "%"),
    Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "%"),
];

pub const DEVICES: &[Device] = &[
    Device {
        kind: "spectralResonator",
        title: "Resonator",
        fields: RESONATOR,
    },
    Device {
        kind: "spectralTime",
        title: "Time",
        fields: TIME,
    },
];

pub static SPECTRAL: PluginInfo = PluginInfo {
    name: c"Ripple Spectral",
    clap_id: c"com.ripple.spectral",
    vst3_cid: *b"RippleSpectral01",
    description: c"Spectral Resonator into Spectral Time, from Ripple Workspace",
    version: c"0.1.0",
    clap_features: &[c"audio-effect", c"stereo", c"filter", c"delay"],
    vst3_categories: c"Fx|Filter|Delay",
    devices: DEVICES,
};

/// The library's plug-ins.
pub const PLUGINS: &[&PluginInfo] = &[&SPECTRAL];

ripple_plugin::export!(PLUGINS);

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_plugin::spec::Shape;

    #[test]
    fn fields_are_the_pages_layout_and_the_engines_numbers() {
        // The page's layout for each kind (core/lite.js DEVICE_KINDS), read from the source.
        let lite = include_str!("../../../../core/lite.js");
        for dev in DEVICES {
            let at = lite
                .find(&format!("  {}: {{", dev.kind))
                .unwrap_or_else(|| panic!("{} in core/lite.js", dev.kind));
            let line = lite[at..].lines().find(|l| l.contains("layout:")).unwrap();
            let keys: Vec<&str> = line.split('\'').skip(1).step_by(2).collect();
            let ours: Vec<&str> = dev.fields.iter().map(|f| f.key).collect();
            assert_eq!(ours, keys, "{}", dev.kind);
            let k = ripple_engine::chain::kind_named(dev.kind).unwrap();
            assert_eq!(k.floats, dev.fields.len(), "{}", dev.kind);
            for f in dev.fields {
                assert!(
                    f.min < f.max && f.default >= f.min && f.default <= f.max,
                    "{f:?}"
                );
                if f.shape == Shape::Log {
                    assert!(f.min > 0.0, "{f:?}");
                }
            }
        }
    }

    #[test]
    fn defaults_are_the_engines_but_on() {
        use ripple_engine::spectral::{SpectralResonatorSettings, SpectralTimeSettings};
        let res = SpectralResonatorSettings {
            on: true,
            ..Default::default()
        }
        .to_floats();
        let time = SpectralTimeSettings {
            on: true,
            ..Default::default()
        }
        .to_floats();
        let ours: Vec<f32> = RESONATOR.iter().map(|f| f.default as f32).collect();
        assert_eq!(ours, res);
        let ours: Vec<f32> = TIME.iter().map(|f| f.default as f32).collect();
        assert_eq!(ours, time);
    }
}
