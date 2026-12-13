//! A device's manifest: everything about it that is data, written once beside its DSP (M28,
//! `docs/device-sdk.md`). Its fields are its settings' numbers in `from_floats` order; the
//! page's module (`core/devices/generated/<key>.js`: code, name, role, layout, parameters, the
//! settings maker, presets) is generated from it by `ripple-engine`'s `manifests` example, and
//! the plug-in shell takes its field list from it. `const` data: reading it costs nothing.
//!
//! A kind points at its manifest with [`crate::KindInfo::manifest`], an instrument with
//! [`crate::InstrumentInfo::manifest`] (its parameters' holder takes the same fields).
//!
//! Rules carried over: codes and keys are saved (never change them); fields are only ever
//! added at the end; a field's key is the saved JSON key (never rename it).

use crate::field::{Field, Shape};
use crate::Role;

/// A value in a preset or a check: a number, a switch or a choice's name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Num(f64),
    Flag(bool),
    Name(&'static str),
}

/// A factory preset: its name and the settings it lays over the defaults.
pub type Preset = (&'static str, &'static [(&'static str, Value)]);

/// What the page's browser check (`scripts/check-lite.cjs`) needs: its card's class and
/// settings that make it heard.
#[derive(Debug, Clone, Copy)]
pub struct Check {
    pub card: &'static str,
    pub heard: &'static [(&'static str, Value)],
}

/// A settings struct reading numbers and writing them back ([`Manifest::round_trip`]).
pub type RoundTrip = fn(&[f32]) -> Vec<f32>;

/// One device's data. Write it as `Manifest { code, key, name, role, fields, ..Manifest::NONE }`
/// so fields added here later need no change.
#[derive(Clone, Copy)]
pub struct Manifest {
    /// Its device code, saved by the page in songs (an instrument's: its parameters' holder's).
    pub code: u16,
    /// The page's saved `kind`.
    pub key: &'static str,
    /// What the page and hosts call it.
    pub name: &'static str,
    /// What it does (an instrument's: [`Role::Params`], its holder's).
    pub role: Role,
    /// A sentence or three for the browser's info view.
    pub about: &'static str,
    /// Words the browser finds it by.
    pub tags: &'static [&'static str],
    /// Its settings' numbers, in `from_floats` order (the page's `layout`, the plug-in's
    /// parameters). Only ever added at the end.
    pub fields: &'static [Field],
    /// Saved settings that are not numbers the engine reads (a unit to show a time in), in the
    /// order the page keeps them after the fields.
    pub extra: &'static [Field],
    /// The order the page writes its saved settings in, by key (dotted for a nested one), when
    /// it isn't the fields' and then the extras' (the rest follow in that order).
    pub saved_order: &'static [&'static str],
    /// The order of its automatable parameters when it isn't the fields' (by key).
    pub param_order: &'static [&'static str],
    /// Factory presets: settings over the defaults.
    pub presets: &'static [Preset],
    /// For the page's browser check.
    pub check: Check,
    /// Its settings struct reading numbers and writing them back
    /// (`|v| S::from_floats(v).to_floats()`), for the check that the fields and the struct
    /// agree: defaults come back as they went, numbers out of range come back held to it.
    pub round_trip: Option<RoundTrip>,
}

impl Manifest {
    /// Nothing: the base of a manifest written with `..Manifest::NONE`.
    pub const NONE: Manifest = Manifest {
        code: 0,
        key: "",
        name: "",
        role: Role::Audio,
        about: "",
        tags: &[],
        fields: &[],
        extra: &[],
        saved_order: &[],
        param_order: &[],
        presets: &[],
        check: Check {
            card: "",
            heard: &[],
        },
        round_trip: None,
    };

    /// Every field's default as the engine's number (a switch 0 or 1, a choice its index).
    pub fn defaults(&self) -> Vec<f32> {
        self.fields.iter().map(|f| f.default as f32).collect()
    }

    /// The field saved as `key`.
    pub fn field(&self, key: &str) -> Option<&'static Field> {
        self.fields.iter().chain(self.extra).find(|f| f.key == key)
    }

    /// Its automatable parameters, in the page's order.
    pub fn params(&self) -> Vec<&'static Field> {
        if self.param_order.is_empty() {
            return self.fields.iter().filter(|f| f.param.is_some()).collect();
        }
        self.param_order
            .iter()
            .filter_map(|k| {
                self.fields
                    .iter()
                    .find(|f| f.key == *k && f.param.is_some())
            })
            .collect()
    }

    /// What is wrong with it as data, if anything: keys saved twice, defaults out of range, a
    /// parameter order that misses one, presets and checks naming fields it hasn't.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let saved: Vec<&Field> = self
            .fields
            .iter()
            .chain(self.extra)
            .filter(|f| f.is_saved())
            .collect();
        for (i, f) in saved.iter().enumerate() {
            if saved[..i].iter().any(|o| o.key == f.key) {
                out.push(format!("{}: {} is saved twice", self.key, f.key));
            }
            if !(f.min <= f.default && f.default <= f.max) {
                out.push(format!("{}: {}'s default is out of range", self.key, f.key));
            }
            if let Shape::Choice(names) = f.shape {
                if names.is_empty() {
                    out.push(format!("{}: {} has no choices", self.key, f.key));
                }
            }
        }
        for k in self.saved_order {
            if !saved.iter().any(|f| f.key == *k) {
                out.push(format!("{}: saved_order names no field {k}", self.key));
            }
        }
        let params = self.fields.iter().filter(|f| f.param.is_some()).count();
        if !self.param_order.is_empty() && self.params().len() != params {
            out.push(format!("{}: param_order misses a parameter", self.key));
        }
        let named = self
            .presets
            .iter()
            .flat_map(|p| p.1.iter())
            .chain(self.check.heard);
        for (k, v) in named {
            match (self.field(k), v) {
                (None, _) => out.push(format!("{}: no field {k}", self.key)),
                (Some(f), Value::Name(n))
                    if f.is_saved()
                        && !matches!(f.shape, Shape::Choice(names) if names.contains(n)) =>
                {
                    out.push(format!("{}: {k} has no choice {n}", self.key));
                }
                _ => {}
            }
        }
        out
    }
}

impl std::fmt::Debug for Manifest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.key, self.code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: Manifest = Manifest {
        code: 1,
        key: "test",
        name: "Test",
        fields: &[
            Field::flag("on", "On", true),
            Field::linear("mix", "Mix", 0.0, 1.0, 0.5, "%").param("Test mix"),
            Field::log("time", "Time", 1.0, 1000.0, 10.0, "ms").param("Test time"),
            Field::choice("shape", "Shape", &["sine", "square"], 1),
        ],
        param_order: &["time", "mix"],
        presets: &[("Square", &[("shape", Value::Name("square"))])],
        ..Manifest::NONE
    };

    #[test]
    fn a_manifest_reads_as_data() {
        assert_eq!(M.defaults(), [1.0, 0.5, 10.0, 1.0]);
        let p: Vec<_> = M.params().iter().map(|f| f.key).collect();
        assert_eq!(p, ["time", "mix"]);
        let mix = M.field("mix").unwrap().param.unwrap();
        // The page shows no `%`; a log field's parameter is log.
        assert_eq!((mix.unit, mix.log), ("", false));
        assert!(M.field("time").unwrap().param.unwrap().log);
        assert!(M.problems().is_empty(), "{:?}", M.problems());
        let bad = Manifest {
            presets: &[(
                "Odd",
                &[("shape", Value::Name("saw")), ("nope", Value::Num(1.0))],
            )],
            ..M
        };
        assert_eq!(bad.problems().len(), 2);
    }
}
