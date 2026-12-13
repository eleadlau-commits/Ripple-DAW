//! What a plug-in is made of: registry kinds in series, each with its settings' fields in the
//! page's `layout` order (the numbers its `Unit::set` reads), and how each field shows to a
//! host: its range, its default, its unit and its shape. Pure arithmetic, tested here.

use std::ffi::CStr;

pub use ripple_engine::ripple_device_sdk::field::{Field, Param, Saved, Shape};
pub use ripple_engine::ripple_device_sdk::Manifest;

/// One registry kind in a plug-in: its name in the registry (`chain::kind_named`, the page's
/// saved `kind`), what the plug-in calls it, and its fields in the order its unit reads them.
#[derive(Debug, Clone, Copy)]
pub struct Device {
    pub kind: &'static str,
    pub title: &'static str,
    pub fields: &'static [Field],
}

impl Device {
    /// A registry device as its manifest has it: its kind, its name and its fields (the
    /// numbers its unit reads, in order), so a plug-in's parameters are the page's settings.
    pub const fn of(manifest: &'static Manifest) -> Self {
        Self {
            kind: manifest.key,
            title: manifest.name,
            fields: manifest.fields,
        }
    }
}

/// A manifest's fields with its `on` switch (the first field) starting on, for a plug-in whose
/// device should be heard as soon as it is loaded (`N`: how many fields).
pub const fn switched_on<const N: usize>(fields: &[Field]) -> [Field; N] {
    let mut out = [fields[0]; N];
    let mut i = 1;
    while i < N {
        out[i] = fields[i];
        i += 1;
    }
    out[0].default = 1.0;
    out
}

/// A plug-in: its devices in series (the first hears the input, the last is heard), and
/// what hosts know it by.
#[derive(Debug)]
pub struct PluginInfo {
    pub name: &'static CStr,
    /// CLAP's id (reverse domain), never changed once released.
    pub clap_id: &'static CStr,
    /// VST3's class id, never changed once released.
    pub vst3_cid: [u8; 16],
    pub description: &'static CStr,
    pub version: &'static CStr,
    /// CLAP's features ("audio-effect" first).
    pub clap_features: &'static [&'static CStr],
    /// VST3's sub-categories ("Fx|Filter").
    pub vst3_categories: &'static CStr,
    pub devices: &'static [Device],
}

/// What every plug-in says it is made by.
pub const VENDOR: &CStr = c"Ripple";
pub const URL: &CStr = c"https://github.com/eleadlau-commits/Ripple-DAW";

/// A parameter's id: its device's place in the plug-in and its field's in the device, so ids
/// stay the same as long as the devices and layouts do (fields are only ever added at the end).
pub const fn param_id(device: usize, field: usize) -> u32 {
    (device as u32) << 8 | field as u32
}

impl PluginInfo {
    /// Every parameter, in order: (id, device index, field).
    pub fn params(&self) -> impl Iterator<Item = (u32, usize, &'static Field)> + '_ {
        self.devices.iter().enumerate().flat_map(|(d, dev)| {
            dev.fields
                .iter()
                .enumerate()
                .map(move |(f, field)| (param_id(d, f), d, field))
        })
    }

    pub fn param_count(&self) -> usize {
        self.devices.iter().map(|d| d.fields.len()).sum()
    }

    /// The flat index (as in [`PluginInfo::params`]) of parameter `id`.
    pub fn index_of(&self, id: u32) -> Option<usize> {
        let (d, f) = ((id >> 8) as usize, (id & 0xff) as usize);
        let dev = self.devices.get(d)?;
        if f >= dev.fields.len() {
            return None;
        }
        Some(
            self.devices[..d]
                .iter()
                .map(|x| x.fields.len())
                .sum::<usize>()
                + f,
        )
    }

    /// The field at flat index `i`, and its device's index.
    pub fn field(&self, i: usize) -> Option<(usize, &'static Field)> {
        let mut i = i;
        for (d, dev) in self.devices.iter().enumerate() {
            if i < dev.fields.len() {
                return Some((d, &dev.fields[i]));
            }
            i -= dev.fields.len();
        }
        None
    }

    /// The name a host shows for a parameter: the field's, after its device's title when the
    /// plug-in has more than one.
    pub fn param_name(&self, d: usize, field: &Field) -> String {
        if self.devices.len() > 1 {
            format!("{} {}", self.devices[d].title, field.name)
        } else {
            field.name.to_string()
        }
    }

    /// Every field's default, flat.
    pub fn defaults(&self) -> Vec<f64> {
        self.params().map(|(_, _, f)| f.default).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DECAY: Field = Field::log("decay", "Decay", 10.0, 20000.0, 800.0, "ms");
    const MIX: Field = Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "%");
    const ON: Field = Field::flag("on", "On", true);
    const N: Field = Field::int("harmonics", "Harmonics", 1.0, 64.0, 24.0);

    const DEVICES: &[Device] = &[
        Device {
            kind: "a",
            title: "A",
            fields: &[ON, MIX],
        },
        Device {
            kind: "b",
            title: "B",
            fields: &[ON, DECAY, N],
        },
    ];
    const PLUGIN: PluginInfo = PluginInfo {
        name: c"Test",
        clap_id: c"test",
        vst3_cid: [0; 16],
        description: c"",
        version: c"0",
        clap_features: &[c"audio-effect"],
        vst3_categories: c"Fx",
        devices: DEVICES,
    };

    #[test]
    fn parameters_are_numbered_by_device_and_field() {
        let ids: Vec<u32> = PLUGIN.params().map(|p| p.0).collect();
        assert_eq!(ids, [0, 1, 256, 257, 258]);
        assert_eq!(PLUGIN.param_count(), 5);
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(PLUGIN.index_of(*id), Some(i));
        }
        assert_eq!(PLUGIN.index_of(2), None);
        assert_eq!(PLUGIN.index_of(512), None);
        assert_eq!(PLUGIN.field(3).map(|f| (f.0, f.1.key)), Some((1, "decay")));
        assert_eq!(PLUGIN.param_name(1, &DECAY), "B Decay");
        assert_eq!(PLUGIN.defaults(), [1.0, 0.5, 1.0, 800.0, 24.0]);
    }
}
