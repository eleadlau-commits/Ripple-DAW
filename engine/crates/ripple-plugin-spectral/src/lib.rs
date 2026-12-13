//! **Ripple Spectral**: the engine's Spectral Resonator into its Spectral Time, as one VST3 and
//! CLAP plug-in (built with `ripple-plugin`), each with its own On switch and every one of its
//! settings as a parameter. The fields are the devices' manifests (M29:
//! `ripple_engine::kinds::spectral_resonator::MANIFEST`, `spectral_time::MANIFEST`), the page's
//! settings with the same ranges and defaults, except that both devices start on.
//!
//! Spectral Blur (engine code 71) joins as a third device once it is in the registry: one more
//! [`Device`] in [`DEVICES`], after these two, so saved parameter ids stay the same.

use ripple_engine::kinds::{spectral_resonator, spectral_time};
use ripple_plugin::spec::{switched_on, Device, Field, PluginInfo};

const RESONATOR_N: usize = spectral_resonator::MANIFEST.fields.len();
const TIME_N: usize = spectral_time::MANIFEST.fields.len();

/// Spectral Resonator's fields, in its `from_floats` order (its manifest's), on.
pub const RESONATOR: &[Field] = &switched_on::<RESONATOR_N>(spectral_resonator::MANIFEST.fields);

/// Spectral Time's fields, in its `from_floats` order (its manifest's), on.
pub const TIME: &[Field] = &switched_on::<TIME_N>(spectral_time::MANIFEST.fields);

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
    fn fields_are_the_manifests_and_the_engines_numbers() {
        let manifests = [&spectral_resonator::MANIFEST, &spectral_time::MANIFEST];
        for (dev, m) in DEVICES.iter().zip(manifests) {
            assert_eq!(dev.kind, m.key);
            let ours: Vec<&str> = dev.fields.iter().map(|f| f.key).collect();
            let theirs: Vec<&str> = m.fields.iter().map(|f| f.key).collect();
            assert_eq!(ours, theirs, "{}", dev.kind);
            // The same fields but that `on` starts on.
            assert_eq!(dev.fields[0].default, 1.0);
            assert_eq!(
                format!("{:?}", &dev.fields[1..]),
                format!("{:?}", &m.fields[1..])
            );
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
