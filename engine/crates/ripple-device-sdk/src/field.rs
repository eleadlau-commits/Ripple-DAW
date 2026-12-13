//! A device's settings as fields: each of the numbers its `Unit::set` reads, in order, with its
//! key (the page's saved field), the name hosts and the page show, its range, default, unit and
//! shape, and what the page does with it (an automatable parameter, how it is saved). A
//! [`crate::Manifest`] lists them; the plug-in shell (`ripple-plugin`) shows them to hosts and
//! the page's modules are generated from them (`docs/device-sdk.md`). Pure arithmetic and
//! `const` data: nothing here runs on the audio thread.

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
    /// What the page lets automation, rack macros, clip envelopes, modulators and knob surfaces
    /// move ([`Field::param`]); `None`: it doesn't move.
    pub param: Option<Param>,
    /// How the page reads the saved value ([`Saved`]).
    pub saved: Saved,
}

/// A field as the page's automatable parameter (the page's `kp(field, name, min, max, unit,
/// log)`): its name there and its range, unit and curve (the field's own unless set).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Param {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub unit: &'static str,
    pub log: bool,
}

/// How the page keeps a field in its settings (the generated settings maker,
/// `core/devices/generated/<key>.js`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Saved {
    /// Saved under its key: a number held to its range (`Int`: rounded), a switch, a choice's
    /// name.
    Plain,
    /// A switch read as the boolean it is, anything else its default (`typeof v === 'boolean'`).
    StrictFlag,
    /// A switch whose missing value (`null`, absent) reads as its default, and any other as
    /// true or false (`v == null ? d : !!v`).
    Truthy,
    /// A choice whose saved value is read as text, so a number finds its entry (48 is '48').
    TextChoice,
    /// A choice saved as its entry's number (`[1, 2, 4, 24]`), not as a name.
    NumericChoice,
    /// One of these numbers (a Looper's bars: 0, 1, 2, 4, 8, 16), sent as itself; its default
    /// when it is any other.
    OneOf(&'static [f64]),
    /// One of these numbers as it is saved (a number written as text is not one): its default
    /// when it is any other (a Glue Compressor's ratio: 2, 4 or 10).
    Exactly(&'static [f64]),
    /// A count of presses the engine acts on when it changes (a Looper's Clear): a whole
    /// number from 0 up, with no top (`max` is only for hosts).
    Counter,
    /// Not saved: the page's own code works this number out (a sidechain's key, a patch's
    /// hash, an interface channel) in its `floats`; the layout names it, the settings don't.
    Computed,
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
            param: None,
            saved: Saved::Plain,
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

    /// This field with a unit (a whole number's: `Field::int` takes none).
    pub const fn with_unit(self, unit: &'static str) -> Self {
        Self { unit, ..self }
    }

    /// This field as one of the page's automatable parameters, named `name` there, with its
    /// own range, unit (but `%`, which the page doesn't show) and curve.
    pub const fn param(self, name: &'static str) -> Self {
        let unit = if is_percent(self.unit) { "" } else { self.unit };
        Self {
            param: Some(Param {
                name,
                min: self.min,
                max: self.max,
                unit,
                log: matches!(self.shape, Shape::Log),
            }),
            ..self
        }
    }

    /// Its parameter's range, when it differs from the field's.
    pub const fn param_range(self, min: f64, max: f64) -> Self {
        let Some(p) = self.param else {
            panic!("param_range before param")
        };
        Self {
            param: Some(Param { min, max, ..p }),
            ..self
        }
    }

    /// Its parameter's unit, when it differs from the field's.
    pub const fn param_unit(self, unit: &'static str) -> Self {
        let Some(p) = self.param else {
            panic!("param_unit before param")
        };
        Self {
            param: Some(Param { unit, ..p }),
            ..self
        }
    }

    /// Its parameter's curve, when it differs from the field's (`true`: moves in ratio).
    pub const fn param_log(self, log: bool) -> Self {
        let Some(p) = self.param else {
            panic!("param_log before param")
        };
        Self {
            param: Some(Param { log, ..p }),
            ..self
        }
    }

    /// The page reads it as [`Saved`] says.
    pub const fn saved(self, saved: Saved) -> Self {
        Self { saved, ..self }
    }

    /// A number the page's own code works out (not a saved field; [`Saved::Computed`]).
    pub const fn computed(self) -> Self {
        self.saved(Saved::Computed)
    }

    /// Whether the page saves it ([`Saved::Computed`] numbers it works out instead).
    pub const fn is_saved(&self) -> bool {
        !matches!(self.saved, Saved::Computed)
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

const fn is_percent(unit: &str) -> bool {
    let b = unit.as_bytes();
    b.len() == 1 && b[0] == b'%'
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
}
