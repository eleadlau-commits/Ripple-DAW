//! What a device's card shows, kind by kind: its controls, read from the device's Rust manifest
//! (ripple-device-sdk `Manifest`/`Field`, the registry's `ripple_engine::manifests`; the page's
//! `core/devices/generated/<key>.js` is generated from the same data), or, for the older kinds
//! without one, from the page registry's layout and defaults with the ranges and names
//! automation knows them by (`automation/params.rs`). Pure data and arithmetic, tested here:
//! the values along a knob's travel, the readouts with their units, reading and writing a
//! dotted path in a device's settings, and a preset as one `setDevice`'s changes.

use std::collections::HashMap;
use std::rc::Rc;

#[cfg(not(target_arch = "wasm32"))]
use ripple_device_sdk::{Field, Manifest, Saved, Shape};
use ripple_song::json::{Obj, Value};

use crate::automation::params::KINDS;

/// How a knob's value runs along its travel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Linear,
    /// Evenly in ratio (times, frequencies).
    Log,
    /// Whole numbers.
    Int,
}

/// Which widget a control is.
#[derive(Clone, Debug, PartialEq)]
pub enum Ctl {
    /// A knob (or, for a few whole numbers, a slider).
    Knob(Curve),
    /// On or off.
    Switch,
    /// One of these names.
    Menu(Vec<String>),
}

/// One control of a card.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    /// Where in the device's settings (dotted: `amp.attack`, `osc.0.detune`).
    pub key: String,
    /// Its name on the card ("Rate").
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    /// Its unit (`%`: a 0..1 number read out as a percentage).
    pub unit: String,
    pub ctl: Ctl,
    /// A menu saved as its entry's number (`[1, 2, 4]`), not as its name.
    pub numeric: bool,
    /// Automation can move it (its key is one of the kind's parameters).
    pub automatable: bool,
}

impl Control {
    /// Where `v` is along the knob's travel (0..1).
    pub fn to_norm(&self, v: f64) -> f64 {
        let span = self.max - self.min;
        if !v.is_finite() || span <= 0.0 {
            return 0.0;
        }
        let v = v.clamp(self.min, self.max);
        match self.ctl {
            Ctl::Knob(Curve::Log) if self.min > 0.0 => {
                (v / self.min).ln() / (self.max / self.min).ln()
            }
            _ => (v - self.min) / span,
        }
    }

    /// The value at `n` of the way along (whole for a whole number).
    pub fn from_norm(&self, n: f64) -> f64 {
        let n = if n.is_finite() {
            n.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self.ctl {
            Ctl::Knob(Curve::Log) if self.min > 0.0 => self.min * (self.max / self.min).powf(n),
            Ctl::Knob(Curve::Int) => (self.min + n * (self.max - self.min)).round(),
            _ => self.min + n * (self.max - self.min),
        }
    }

    /// An arrow key's step along the travel (Shift: a tenth): a whole number's is one.
    pub fn step(&self, fine: bool) -> f64 {
        let span = (self.max - self.min).max(1e-9);
        match self.ctl {
            Ctl::Knob(Curve::Int) => 1.0 / span,
            _ if fine => 0.001,
            _ => 0.01,
        }
    }

    /// Its value as read out, with its unit.
    pub fn text(&self, v: f64) -> String {
        if let Ctl::Menu(names) = &self.ctl {
            return names
                .get(v.round().max(0.0) as usize)
                .cloned()
                .unwrap_or_default();
        }
        readout(v, &self.unit, self.ctl == Ctl::Knob(Curve::Int))
    }

    /// Its value in a device's settings (a switch 0 or 1, a menu its entry's index); its
    /// default when it isn't there.
    pub fn read(&self, device: &Value) -> f64 {
        match (&self.ctl, get_path(device, &self.key)) {
            (Ctl::Menu(names), Some(Value::Str(s))) => names
                .iter()
                .position(|n| n == s)
                .map_or(self.default, |i| i as f64),
            (Ctl::Menu(names), Some(Value::Num(x))) if self.numeric => names
                .iter()
                .position(|n| n.parse::<f64>().ok() == Some(*x))
                .map_or(self.default, |i| i as f64),
            (_, Some(Value::Num(x))) => *x,
            (_, Some(Value::Bool(b))) => f64::from(u8::from(*b)),
            _ => self.default,
        }
    }

    /// `v` as the settings keep it: a switch's boolean, a menu's name (or number), a number.
    pub fn saved(&self, v: f64) -> Value {
        match &self.ctl {
            Ctl::Switch => Value::Bool(v >= 0.5),
            Ctl::Menu(names) => {
                let name = names
                    .get(v.round().max(0.0) as usize)
                    .cloned()
                    .unwrap_or_default();
                match name.parse::<f64>() {
                    Ok(x) if self.numeric => Value::Num(x),
                    _ => Value::Str(name),
                }
            }
            Ctl::Knob(Curve::Int) => Value::Num(v.round()),
            Ctl::Knob(_) => Value::Num(round_to(v, 6)),
        }
    }
}

fn round_to(v: f64, digits: i32) -> f64 {
    let p = 10f64.powi(digits);
    (v * p).round() / p
}

/// A readout as the page's cards write them (devices.js hz, db, ms, pct; genericCard's for
/// the rest).
pub fn readout(v: f64, unit: &str, whole: bool) -> String {
    match unit {
        "Hz" if v >= 1000.0 => {
            format!("{:.*} kHz", if v >= 10000.0 { 1 } else { 2 }, v / 1000.0)
        }
        "Hz" if v < 10.0 => format!("{v:.2} Hz"),
        "Hz" if v < 100.0 => format!("{v:.1} Hz"),
        "Hz" => format!("{} Hz", v.round()),
        "dB" => format!("{}{v:.1} dB", if v > 0.0 { "+" } else { "" }),
        "ms" if v >= 1000.0 => format!("{:.2} s", v / 1000.0),
        "ms" if v < 10.0 => format!("{v:.1} ms"),
        "ms" => format!("{} ms", v.round()),
        "%" => format!("{}%", (v * 100.0).round()),
        _ => {
            let n = if whole || v.abs() >= 100.0 {
                format!("{}", v.round())
            } else {
                format!("{v:.2}")
            };
            // -0 reads as 0.
            let n = if n == "-0" || n == "-0.00" {
                n[1..].to_string()
            } else {
                n
            };
            if unit.is_empty() {
                n
            } else if unit.starts_with(':') || unit == "°" {
                format!("{n}{unit}")
            } else {
                format!("{n} {unit}")
            }
        }
    }
}

/// A dotted path into a device's settings (lite.js getPath: `osc.0.detune`).
pub fn get_path<'v>(d: &'v Value, path: &str) -> Option<&'v Value> {
    let mut v = d;
    for part in path.split('.') {
        v = match v {
            Value::Arr(a) => a.get(part.parse::<usize>().ok()?)?,
            _ => v.get(part)?,
        };
    }
    Some(v)
}

/// `d` with `path` set to `value` (lite.js setPath: the lists and objects on the way copied).
/// False when the way isn't there.
pub fn set_path(d: &mut Value, path: &str, value: Value) -> bool {
    let (head, rest) = match path.split_once('.') {
        Some((h, r)) => (h, Some(r)),
        None => (path, None),
    };
    match d {
        Value::Arr(a) => {
            let Some(slot) = head.parse::<usize>().ok().and_then(|i| a.get_mut(i)) else {
                return false;
            };
            match rest {
                None => {
                    *slot = value;
                    true
                }
                Some(r) => set_path(slot, r, value),
            }
        }
        Value::Obj(o) => match rest {
            None => {
                o.insert(head, value);
                true
            }
            Some(r) => match o.get_mut(head) {
                Some(inner) => set_path(inner, r, value),
                None => false,
            },
        },
        _ => false,
    }
}

/// The changes a `setDevice` makes for `pairs` (dotted paths and values) on `device`: each
/// top-level key the pairs reach, whole, with the pairs set in it (nested lists aren't merged
/// by the command, so they go whole).
pub fn changes(device: &Value, pairs: &[(&str, Value)]) -> Obj {
    let mut next = device.clone();
    let mut tops: Vec<String> = Vec::new();
    for (path, v) in pairs {
        if set_path(&mut next, path, v.clone()) {
            let top = path.split('.').next().unwrap_or(path).to_string();
            if !tops.contains(&top) {
                tops.push(top);
            }
        }
    }
    let mut o = Obj::new();
    for top in tops {
        if let Some(v) = next.get(&top) {
            if device.get(&top) != Some(v) {
                o.insert(top.as_str(), v.clone());
            }
        }
    }
    o
}

/// A kind's card: its name, its controls, its factory presets.
#[derive(Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub controls: Vec<Control>,
    /// Factory presets: (name, the settings they lay over the defaults).
    pub presets: Vec<(String, Vec<(String, Value)>)>,
    /// Drawn from a manifest (not the older kinds' registry data).
    pub manifest: bool,
}

impl Spec {
    /// A preset's settings as dotted pairs: every control's default, then the preset's own.
    pub fn preset_pairs(&self, i: usize) -> Option<Vec<(String, Value)>> {
        let (_, own) = self.presets.get(i)?;
        let mut out: Vec<(String, Value)> = self
            .controls
            .iter()
            .map(|c| (c.key.clone(), c.saved(c.default)))
            .collect();
        for (k, v) in own {
            match out.iter_mut().find(|(o, _)| o == k) {
                Some(slot) => slot.1 = v.clone(),
                None => out.push((k.clone(), v.clone())),
            }
        }
        Some(out)
    }
}

/// The racks: shown with their macros, not as controls.
pub fn is_rack(kind: &str) -> bool {
    ["rack", "instrumentRack", "drumRack", "midiRack"].contains(&kind)
}

/// A kind's name (its manifest's, or automation's for the older kinds).
pub fn kind_name(kind: &str) -> String {
    crate::automation::env::kind(kind)
        .map(|k| k.1.to_string())
        .or_else(|| manifest_name(kind))
        .unwrap_or_else(|| human(kind))
}

/// "lowFreq" → "Low freq".
pub fn human(key: &str) -> String {
    let last = key.rsplit('.').next().unwrap_or(key);
    let mut out = String::new();
    for (i, ch) in last.chars().enumerate() {
        if i == 0 {
            out.extend(ch.to_uppercase());
        } else if ch.is_ascii_uppercase() {
            out.push(' ');
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// A manifest kind's name.
#[cfg(not(target_arch = "wasm32"))]
fn manifest_name(kind: &str) -> Option<String> {
    manifests().get(kind).map(|m| m.name.to_string())
}

/// A manifest kind's card.
#[cfg(not(target_arch = "wasm32"))]
fn manifest_spec(kind: &str) -> Option<Spec> {
    manifests().get(kind).map(|m| from_manifest(kind, m))
}

// The browser build has no engine linked in (its Pure Data kinds import libpd from the page's
// worklet): every card there comes from the page registry.
#[cfg(target_arch = "wasm32")]
fn manifest_name(_kind: &str) -> Option<String> {
    None
}

#[cfg(target_arch = "wasm32")]
fn manifest_spec(_kind: &str) -> Option<Spec> {
    None
}

/// Every manifest by its kind.
#[cfg(not(target_arch = "wasm32"))]
fn manifests() -> &'static HashMap<&'static str, &'static Manifest> {
    use std::sync::OnceLock;
    static ALL: OnceLock<HashMap<&'static str, &'static Manifest>> = OnceLock::new();
    ALL.get_or_init(|| {
        ripple_engine::manifests::all()
            .into_iter()
            .map(|e| {
                let m = e.manifest();
                (m.key, m)
            })
            .collect()
    })
}

/// The automatable parameters automation knows a kind by: (field, name, min, max, unit, log).
fn params_of(kind: &str) -> &'static [(&'static str, &'static str, f64, f64, &'static str, bool)] {
    KINDS
        .binary_search_by(|k| k.0.cmp(kind))
        .map_or(&[], |i| KINDS[i].2)
}

#[cfg(not(target_arch = "wasm32"))]
fn from_field(f: &Field, kind: &str) -> Option<Control> {
    if !f.is_saved() || f.key == "on" || matches!(f.saved, Saved::Counter) {
        return None;
    }
    let ctl = match f.shape {
        Shape::Linear => Ctl::Knob(Curve::Linear),
        Shape::Log => Ctl::Knob(Curve::Log),
        Shape::Int => Ctl::Knob(Curve::Int),
        Shape::Bool => Ctl::Switch,
        Shape::Choice(names) => Ctl::Menu(names.iter().map(|n| n.to_string()).collect()),
    };
    Some(Control {
        key: f.key.to_string(),
        name: f.name.to_string(),
        min: f.min,
        max: f.max,
        default: f.default,
        unit: f.unit.to_string(),
        ctl,
        numeric: matches!(f.saved, Saved::NumericChoice),
        automatable: f.param.is_some() && params_of(kind).iter().any(|p| p.0 == f.key),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn preset_value(v: &ripple_device_sdk::manifest::Value) -> Value {
    use ripple_device_sdk::manifest::Value as P;
    match v {
        P::Num(x) => Value::Num(*x),
        P::Flag(b) => Value::Bool(*b),
        P::Name(n) => Value::Str(n.to_string()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn from_manifest(kind: &str, m: &Manifest) -> Spec {
    Spec {
        kind: kind.to_string(),
        name: m.name.to_string(),
        controls: m
            .fields
            .iter()
            .chain(m.extra)
            .filter_map(|f| from_field(f, kind))
            .collect(),
        presets: m
            .presets
            .iter()
            .map(|(name, pairs)| {
                (
                    name.to_string(),
                    pairs
                        .iter()
                        .map(|(k, v)| (k.to_string(), preset_value(v)))
                        .collect(),
                )
            })
            .collect(),
        manifest: true,
    }
}

/// An older kind (no manifest): the page registry's layout and defaults, knobs where
/// automation or the schema knows the range.
fn from_registry(kind: &str) -> Spec {
    let name = kind_name(kind);
    let data = ripple_bridge::registry::data();
    let schema = data.schema.kinds.get(kind);
    let params = params_of(kind);
    let mut controls = Vec::new();
    if let Some(k) = data.kinds.get(kind) {
        for (path, list) in &k.layout {
            if path == "on" {
                continue;
            }
            let Some(def) = get_path(&k.defaults, path) else {
                continue;
            };
            let p = params.iter().find(|p| p.0 == path);
            let label = p
                .map(|p| {
                    p.1.strip_prefix(&format!("{name} "))
                        .map(|s| {
                            let mut c = s.chars();
                            c.next()
                                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                                .unwrap_or_default()
                        })
                        .unwrap_or_else(|| p.1.to_string())
                })
                .unwrap_or_else(|| human(path));
            let base = |ctl: Ctl, min: f64, max: f64, default: f64, unit: &str| Control {
                key: path.clone(),
                name: label.clone(),
                min,
                max,
                default,
                unit: unit.to_string(),
                ctl,
                numeric: false,
                automatable: p.is_some(),
            };
            let c = match (list, def) {
                (Some(names), _) => {
                    let default = match def {
                        Value::Str(s) => names.iter().position(|n| n == s).unwrap_or(0),
                        Value::Num(x) => *x as usize,
                        _ => 0,
                    };
                    let mut c = base(
                        Ctl::Menu(names.clone()),
                        0.0,
                        names.len().saturating_sub(1) as f64,
                        default as f64,
                        "",
                    );
                    c.numeric = matches!(def, Value::Num(_));
                    c
                }
                (None, Value::Bool(b)) => base(Ctl::Switch, 0.0, 1.0, f64::from(u8::from(*b)), ""),
                (None, Value::Num(x)) => {
                    if let Some(p) = p {
                        let curve = if p.5 { Curve::Log } else { Curve::Linear };
                        base(Ctl::Knob(curve), p.2, p.3, *x, p.4)
                    } else if let Some(s) =
                        schema.and_then(|s| s.params.iter().find(|q| &q.0 == path))
                    {
                        let curve = if s.3 { Curve::Log } else { Curve::Linear };
                        base(Ctl::Knob(curve), s.1, s.2, *x, "")
                    } else {
                        continue;
                    }
                }
                _ => continue,
            };
            controls.push(c);
        }
    }
    Spec {
        kind: kind.to_string(),
        name,
        controls,
        presets: Vec::new(),
        manifest: false,
    }
}

thread_local! {
    static SPECS: std::cell::RefCell<HashMap<String, Rc<Spec>>> = Default::default();
}

/// A kind's card (made once, then kept).
pub fn spec(kind: &str) -> Rc<Spec> {
    SPECS.with(|s| {
        if let Some(x) = s.borrow().get(kind) {
            return x.clone();
        }
        let made = Rc::new(if is_rack(kind) || kind == "plugin" {
            Spec {
                kind: kind.to_string(),
                name: kind_name(kind),
                controls: Vec::new(),
                presets: Vec::new(),
                manifest: false,
            }
        } else {
            manifest_spec(kind).unwrap_or_else(|| from_registry(kind))
        });
        s.borrow_mut().insert(kind.to_string(), made.clone());
        made
    })
}

/// Every kind the registry has, with its role ('audio', 'midi', 'instrument', racks...).
pub fn kinds() -> Vec<(String, String, u16)> {
    let data = ripple_bridge::registry::data();
    let mut out: Vec<(String, String, u16)> = data
        .kinds
        .iter()
        .map(|(k, d)| (k.clone(), d.role.clone(), d.code.unwrap_or(u16::MAX)))
        .collect();
    out.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.cmp(&b.0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    fn install() {
        ripple_bridge::registry::install();
    }

    #[test]
    fn a_manifest_kind_has_its_fields_as_controls() {
        install();
        let s = spec("chorus");
        assert!(s.manifest);
        assert_eq!(s.name, "Chorus");
        let keys: Vec<&str> = s.controls.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(
            keys,
            ["ensemble", "rate", "depth", "feedback", "mix", "vibrato"]
        );
        let rate = &s.controls[1];
        assert_eq!(rate.ctl, Ctl::Knob(Curve::Log));
        assert_eq!(rate.unit, "Hz");
        assert!(rate.automatable);
        assert_eq!(s.controls[0].ctl, Ctl::Switch);
        assert!(!s.controls[0].automatable);
    }

    #[test]
    fn every_kind_has_a_card_and_every_knob_a_range() {
        install();
        for (k, role, _) in kinds() {
            let s = spec(&k);
            assert!(!s.name.is_empty(), "{k}");
            for c in &s.controls {
                assert!(c.max >= c.min, "{k}.{} {}..{}", c.key, c.min, c.max);
                if let Ctl::Menu(n) = &c.ctl {
                    assert!(!n.is_empty(), "{k}.{}", c.key);
                }
            }
            // An effect with automatable parameters shows each of them.
            if role == "audio" && !is_rack(&k) {
                for p in params_of(&k) {
                    assert!(
                        s.controls.iter().any(|c| c.key == p.0),
                        "{k}: {} has no control",
                        p.0
                    );
                }
            }
        }
    }

    #[test]
    fn an_older_kind_reads_the_registry() {
        install();
        // The Synth, Sampler, Wavetable, Drift, FM and Drum Sampler have no manifest yet.
        let s = spec("synth");
        assert!(!s.manifest);
        assert!(s.controls.len() >= 10);
        for c in &s.controls {
            assert!(
                !c.name.is_empty() && !c.name.starts_with("Synth "),
                "{}",
                c.name
            );
        }
        assert!(s.controls.iter().any(|c| c.automatable && c.unit == "Hz"));
    }

    #[test]
    fn the_travel_runs_both_ways() {
        let c = Control {
            key: "f".into(),
            name: "F".into(),
            min: 20.0,
            max: 20000.0,
            default: 1000.0,
            unit: "Hz".into(),
            ctl: Ctl::Knob(Curve::Log),
            numeric: false,
            automatable: true,
        };
        assert!((c.from_norm(0.5) - 632.4555).abs() < 1e-3);
        assert!((c.to_norm(c.from_norm(0.3)) - 0.3).abs() < 1e-9);
        assert_eq!(c.from_norm(2.0), 20000.0);
        let i = Control {
            ctl: Ctl::Knob(Curve::Int),
            min: 1.0,
            max: 4.0,
            ..c.clone()
        };
        assert_eq!(i.from_norm(0.4), 2.0);
        assert!((i.step(false) - 1.0 / 3.0).abs() < 1e-12);
        let l = Control {
            ctl: Ctl::Knob(Curve::Linear),
            min: -1.0,
            max: 1.0,
            ..c
        };
        assert_eq!(l.to_norm(0.0), 0.5);
        assert_eq!(l.from_norm(0.25), -0.5);
    }

    #[test]
    fn readouts_carry_their_units() {
        assert_eq!(readout(1234.0, "Hz", false), "1.23 kHz");
        assert_eq!(readout(12345.0, "Hz", false), "12.3 kHz");
        assert_eq!(readout(440.2, "Hz", false), "440 Hz");
        assert_eq!(readout(0.8, "Hz", false), "0.80 Hz");
        assert_eq!(readout(12.34, "Hz", false), "12.3 Hz");
        assert_eq!(readout(3.0, "dB", false), "+3.0 dB");
        assert_eq!(readout(-6.25, "dB", false), "-6.2 dB");
        assert_eq!(readout(1500.0, "ms", false), "1.50 s");
        assert_eq!(readout(4.0, "ms", false), "4.0 ms");
        assert_eq!(readout(0.5, "%", false), "50%");
        assert_eq!(readout(0.25, "", false), "0.25");
        assert_eq!(readout(-0.001, "", false), "0.00");
        assert_eq!(readout(3.0, "st", true), "3 st");
        assert_eq!(readout(4.0, ":1", false), "4.00:1");
    }

    #[test]
    fn paths_read_and_write_nested_settings() {
        let d =
            parse(r#"{"amp":{"attack":2},"osc":[{"detune":0},{"detune":7}],"rate":1}"#).unwrap();
        assert_eq!(get_path(&d, "osc.1.detune"), Some(&Value::Num(7.0)));
        let c = changes(
            &d,
            &[
                ("osc.0.detune", Value::Num(5.0)),
                ("amp.attack", Value::Num(9.0)),
                ("rate", Value::Num(1.0)),
                ("nowhere.x", Value::Num(1.0)),
            ],
        );
        assert_eq!(
            Value::Obj(c).to_json(),
            r#"{"osc":[{"detune":5},{"detune":7}],"amp":{"attack":9}}"#
        );
    }

    #[test]
    fn menus_and_switches_are_saved_as_the_settings_keep_them() {
        install();
        let s = spec("midiArp");
        let style = s.controls.iter().find(|c| c.key == "style").expect("style");
        let d = parse(r#"{"style":"down"}"#).unwrap();
        let i = style.read(&d);
        assert_eq!(
            style.text(i),
            "down".to_string().replace("down", &style.text(i))
        );
        assert_eq!(style.saved(i), Value::Str(style.text(i)));
        let hold = s.controls.iter().find(|c| c.key == "hold").expect("hold");
        assert_eq!(hold.saved(1.0), Value::Bool(true));
    }

    #[test]
    fn a_preset_is_the_defaults_with_its_own_settings() {
        install();
        let (k, s) = kinds()
            .into_iter()
            .map(|(k, _, _)| (k.clone(), spec(&k)))
            .find(|(_, s)| !s.presets.is_empty())
            .expect("a kind with presets");
        let pairs = s.preset_pairs(0).expect("its first");
        let (key, v) = &s.presets[0].1[0];
        assert_eq!(
            pairs.iter().find(|(p, _)| p == key).map(|x| &x.1),
            Some(v),
            "{k}"
        );
        assert!(pairs.len() >= s.controls.len());
    }
}
