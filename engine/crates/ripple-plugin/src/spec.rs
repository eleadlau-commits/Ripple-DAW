//! What a plug-in is made of: registry kinds in series, each with its settings' fields in the
//! page's `layout` order (the numbers its `Unit::set` reads), and how each field shows to a
//! host: its range, its default, its unit and its shape. Pure arithmetic, tested here.

use std::ffi::CStr;

/// How a field moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// Evenly across its range.
    Linear,
    /// Evenly in ratio (times, frequencies): `min` above zero.
    Log,
    /// Whole numbers.
    Int,
    /// Off (0) or on (1).
    Bool,
    /// One of these names (the number is its index; the settings JSON keeps the name).
    Choice(&'static [&'static str]),
}

/// One of a device's numbers: the page's saved field `key`, what hosts call it, its range,
/// default and unit (`%` shows a 0..1 field as a percentage).
#[derive(Debug, Clone, Copy)]
pub struct Field {
    pub key: &'static str,
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub unit: &'static str,
    pub shape: Shape,
}

impl Field {
    pub const fn linear(
        key: &'static str,
        name: &'static str,
        min: f64,
        max: f64,
        default: f64,
        unit: &'static str,
    ) -> Self {
        Self {
            key,
            name,
            min,
            max,
            default,
            unit,
            shape: Shape::Linear,
        }
    }
    pub const fn log(
        key: &'static str,
        name: &'static str,
        min: f64,
        max: f64,
        default: f64,
        unit: &'static str,
    ) -> Self {
        Self {
            shape: Shape::Log,
            ..Self::linear(key, name, min, max, default, unit)
        }
    }
    pub const fn int(
        key: &'static str,
        name: &'static str,
        min: f64,
        max: f64,
        default: f64,
    ) -> Self {
        Self {
            shape: Shape::Int,
            ..Self::linear(key, name, min, max, default, "")
        }
    }
    pub const fn flag(key: &'static str, name: &'static str, default: bool) -> Self {
        Self {
            shape: Shape::Bool,
            ..Self::linear(key, name, 0.0, 1.0, if default { 1.0 } else { 0.0 }, "")
        }
    }
    pub const fn choice(
        key: &'static str,
        name: &'static str,
        names: &'static [&'static str],
        default: usize,
    ) -> Self {
        Self {
            shape: Shape::Choice(names),
            ..Self::linear(key, name, 0.0, (names.len() - 1) as f64, default as f64, "")
        }
    }

    /// Whether it moves in steps (whole numbers, a switch, a choice).
    pub fn stepped(&self) -> bool {
        matches!(self.shape, Shape::Int | Shape::Bool | Shape::Choice(_))
    }

    /// Its steps across the range (VST3's `stepCount`; 0 when it is continuous).
    pub fn steps(&self) -> i32 {
        if self.stepped() {
            (self.max - self.min).round() as i32
        } else {
            0
        }
    }

    /// `v` held to the field: in range, on a step, finite (anything else is the default).
    pub fn hold(&self, v: f64) -> f64 {
        if !v.is_finite() {
            return self.default;
        }
        let v = v.clamp(self.min, self.max);
        if self.stepped() {
            v.round()
        } else {
            v
        }
    }

    /// The value at `n` of the way along (0..1, as VST3 hosts move parameters).
    pub fn from_normal(&self, n: f64) -> f64 {
        let n = if n.is_finite() {
            n.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self.shape {
            Shape::Log => self.hold(self.min * (self.max / self.min).powf(n)),
            _ => self.hold(self.min + n * (self.max - self.min)),
        }
    }

    /// How far along the range `v` is (0..1).
    pub fn to_normal(&self, v: f64) -> f64 {
        let v = self.hold(v);
        let n = match self.shape {
            Shape::Log => (v / self.min).ln() / (self.max / self.min).ln(),
            _ => (v - self.min) / (self.max - self.min),
        };
        n.clamp(0.0, 1.0)
    }

    /// CLAP's value for `v`: the value itself (CLAP hosts move parameters in their own units,
    /// so a value set comes back exactly).
    pub fn to_clap(&self, v: f64) -> f64 {
        self.hold(v)
    }

    /// The value of CLAP's `c`.
    pub fn from_clap(&self, c: f64) -> f64 {
        self.hold(c)
    }

    /// CLAP's range for this field: (min, max, default).
    pub fn clap_range(&self) -> (f64, f64, f64) {
        (self.min, self.max, self.default)
    }

    /// The value as a host shows it ("800 ms", "50.0 %", "On", "Sine").
    pub fn text(&self, v: f64) -> String {
        let v = self.hold(v);
        match self.shape {
            Shape::Bool => (if v >= 0.5 { "On" } else { "Off" }).into(),
            Shape::Choice(names) => names[(v as usize).min(names.len() - 1)].into(),
            Shape::Int => with_unit(format!("{v:.0}"), self.unit),
            Shape::Linear | Shape::Log => {
                if self.unit == "%" {
                    return format!("{:.1} %", v * 100.0);
                }
                let a = v.abs();
                let digits = if a >= 1000.0 {
                    0
                } else if a >= 100.0 {
                    1
                } else {
                    2
                };
                // No "-0.00".
                let s = format!("{v:.digits$}");
                let s = if s
                    .trim_start_matches('-')
                    .chars()
                    .all(|c| c == '0' || c == '.')
                {
                    s.trim_start_matches('-').to_string()
                } else {
                    s
                };
                with_unit(s, self.unit)
            }
        }
    }

    /// The value a person typed (with or without its unit; a choice by name or number; a
    /// switch as on/off, yes/no, true/false or 1/0), held to the field.
    pub fn parse(&self, text: &str) -> Option<f64> {
        let t = text.trim();
        match self.shape {
            Shape::Bool => match t.to_ascii_lowercase().as_str() {
                "on" | "yes" | "true" | "1" => Some(1.0),
                "off" | "no" | "false" | "0" => Some(0.0),
                _ => None,
            },
            Shape::Choice(names) => names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(t))
                .map(|i| i as f64)
                .or_else(|| t.parse::<f64>().ok().map(|v| self.hold(v))),
            _ => {
                let mut t = t;
                if !self.unit.is_empty() {
                    let lower = t.to_ascii_lowercase();
                    if lower.ends_with(&self.unit.to_ascii_lowercase()) {
                        t = t[..t.len() - self.unit.len()].trim_end();
                    }
                }
                let v: f64 = t.parse().ok()?;
                Some(self.hold(if self.unit == "%" { v / 100.0 } else { v }))
            }
        }
    }
}

fn with_unit(s: String, unit: &str) -> String {
    if unit.is_empty() {
        s
    } else {
        format!("{s} {unit}")
    }
}

/// One registry kind in a plug-in: its name in the registry (`chain::kind_named`, the page's
/// saved `kind`), what the plug-in calls it, and its fields in the order its unit reads them.
#[derive(Debug, Clone, Copy)]
pub struct Device {
    pub kind: &'static str,
    pub title: &'static str,
    pub fields: &'static [Field],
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
    const SHIFT: Field = Field::linear("shift", "Shift", -24.0, 24.0, 0.0, "st");
    const ON: Field = Field::flag("on", "On", true);
    const N: Field = Field::int("harmonics", "Harmonics", 1.0, 64.0, 24.0);
    const SHAPE: Field = Field::choice("shape", "Shape", &["sine", "square"], 0);

    #[test]
    fn normal_values_go_and_come_back() {
        for f in [DECAY, MIX, SHIFT, ON, N, SHAPE] {
            for k in 0..=20 {
                let n = k as f64 / 20.0;
                let v = f.from_normal(n);
                assert!(v >= f.min && v <= f.max, "{f:?} {n}");
                if !f.stepped() {
                    assert!((f.to_normal(v) - n).abs() < 1e-12, "{f:?} {n}");
                }
                assert!(
                    (f.from_normal(f.to_normal(v)) - v).abs() <= v.abs() * 1e-12,
                    "{f:?}"
                );
                assert_eq!(f.from_clap(f.to_clap(v)), v, "{f:?}");
            }
        }
        // Log: the middle is the geometric mean.
        assert!((DECAY.from_normal(0.5) - (10.0f64 * 20000.0).sqrt()).abs() < 1e-9);
        assert_eq!(DECAY.clap_range(), (10.0, 20000.0, 800.0));
        assert_eq!(N.steps(), 63);
        assert_eq!(ON.steps(), 1);
        assert_eq!(MIX.steps(), 0);
    }

    #[test]
    fn held_values_stay_in_range_and_on_steps() {
        assert_eq!(N.hold(3.4), 3.0);
        assert_eq!(N.hold(99.0), 64.0);
        assert_eq!(ON.hold(0.7), 1.0);
        assert_eq!(MIX.hold(f64::NAN), 0.5);
        assert_eq!(SHIFT.hold(-30.0), -24.0);
        assert_eq!(MIX.from_normal(f64::INFINITY), 0.0);
    }

    #[test]
    fn text_goes_and_comes_back_the_same() {
        // What clap-validator checks: value -> text -> value -> the same text.
        for f in [DECAY, MIX, SHIFT, ON, N, SHAPE] {
            for k in 0..=100 {
                let v = f.from_normal(k as f64 / 100.0 + 0.001234);
                let t = f.text(v);
                let back = f.parse(&t).unwrap_or_else(|| panic!("{f:?} {t}"));
                assert_eq!(f.text(back), t, "{f:?}");
            }
        }
        assert_eq!(DECAY.text(800.0), "800.0 ms");
        assert_eq!(DECAY.text(2500.0), "2500 ms");
        assert_eq!(MIX.text(0.5), "50.0 %");
        assert_eq!(SHIFT.text(-0.001), "0.00 st");
        assert_eq!(ON.text(1.0), "On");
        assert_eq!(SHAPE.text(1.0), "square");
        assert_eq!(DECAY.parse("1200ms"), Some(1200.0));
        assert_eq!(DECAY.parse(" 5 "), Some(10.0));
        assert_eq!(MIX.parse("25 %"), Some(0.25));
        assert_eq!(ON.parse("off"), Some(0.0));
        assert_eq!(SHAPE.parse("Square"), Some(1.0));
        assert_eq!(MIX.parse("loud"), None);
    }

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
