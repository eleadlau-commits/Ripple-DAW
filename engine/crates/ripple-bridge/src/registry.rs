//! The page's device registry as data (`page_registry.json`, written by
//! `scripts/bridge-registry.mjs` from core/lite.js and core/devices/): what ripple-song asks the
//! registry (core/song-devices.js deviceSchema and deviceHook) when it reads a song's devices,
//! and what the engine sync reads of each kind (its engine code and `layout`, core/lite.js
//! deviceFloats) and of each instrument (its code, whether it plays a sample of its own, the
//! numbers a registered one sends).
//!
//! The settings makers aren't data: here a kind's settings are its defaults with what the value
//! has of each (of the same type, nested objects and lists of objects merged the same way).
//! For a song the page or ripple-song wrote, whose devices are saved normalised, that is what
//! the page reads; values out of range in a hand-made song aren't held to their ranges here.

use ripple_song::devices::{Registry, Schema};
use ripple_song::json::{parse, Obj, Value};
use ripple_song::Error;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

const DATA: &str = include_str!("page_registry.json");

/// One kind's entry in a layout: a dotted path into its settings and, for a choice, its list.
pub type Field = (String, Option<Vec<String>>);

/// A kind of device as the engine sync reads it.
#[derive(Clone, Debug, Default)]
pub struct KindData {
    /// The engine's code (none: no engine unit of its own, a plug-in's entry).
    pub code: Option<u16>,
    pub role: String,
    pub layout: Vec<Field>,
    /// Its numbers are more than its layout (core/lite.js DEVICE_KINDS[kind].floats).
    pub custom: bool,
    pub defaults: Value,
    /// A return's defaults where they differ (its Reverb and Delay all wet).
    pub wet: Option<Value>,
}

/// An instrument a track plays.
#[derive(Clone, Debug, Default)]
pub struct InstrumentData {
    pub code: u16,
    /// It plays a sample of the song's (its settings' `media`).
    pub media: bool,
    /// A registered engine instrument (rl_synth3): its numbers are `layout` over its settings.
    pub synth3: bool,
    pub custom: bool,
    pub defaults: Value,
    pub layout: Vec<Field>,
}

/// The whole registry.
pub struct PageData {
    pub schema: Schema,
    pub kinds: HashMap<String, KindData>,
    pub instruments: HashMap<String, InstrumentData>,
    pub pad: Value,
}

fn layout_of(v: Option<&Value>) -> Vec<Field> {
    v.and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let e = e.as_arr()?;
                    let path = e.first()?.as_str()?.to_string();
                    let list = e.get(1).and_then(Value::as_arr).map(|l| {
                        l.iter()
                            .map(|x| x.as_str().unwrap_or("").to_string())
                            .collect()
                    });
                    Some((path, list))
                })
                .collect()
        })
        .unwrap_or_default()
}

impl PageData {
    fn load() -> PageData {
        let v = parse(DATA).expect("page_registry.json");
        let schema = Schema::from_value(v.get("schema").expect("schema")).expect("schema");
        let mut kinds = HashMap::new();
        for (k, x) in v
            .get("kinds")
            .and_then(Value::as_obj)
            .into_iter()
            .flat_map(Obj::iter)
        {
            kinds.insert(
                k.clone(),
                KindData {
                    code: x.get("code").and_then(Value::as_f64).map(|c| c as u16),
                    role: x.get("role").and_then(Value::as_str).unwrap_or("").into(),
                    layout: layout_of(x.get("layout")),
                    custom: x.get("custom") == Some(&Value::Bool(true)),
                    defaults: x.get("defaults").cloned().unwrap_or(Value::Null),
                    wet: x.get("wet").cloned(),
                },
            );
        }
        let mut instruments = HashMap::new();
        for (k, x) in v
            .get("instruments")
            .and_then(Value::as_obj)
            .into_iter()
            .flat_map(Obj::iter)
        {
            let t = |n: &str| x.get(n) == Some(&Value::Bool(true));
            instruments.insert(
                k.clone(),
                InstrumentData {
                    code: x.get("code").and_then(Value::as_f64).unwrap_or(0.0) as u16,
                    media: t("media"),
                    synth3: t("synth3"),
                    custom: t("custom"),
                    defaults: x.get("defaults").cloned().unwrap_or(Value::Null),
                    layout: layout_of(x.get("layout")),
                },
            );
        }
        PageData {
            schema,
            kinds,
            instruments,
            pad: v.get("pad").cloned().unwrap_or(Value::Null),
        }
    }

    pub fn kind(&self, kind: &str) -> Option<&KindData> {
        self.kinds.get(kind)
    }
    pub fn instrument(&self, kind: &str) -> Option<&InstrumentData> {
        self.instruments.get(kind)
    }
}

/// The registry's data, read once.
pub fn data() -> &'static PageData {
    static D: OnceLock<PageData> = OnceLock::new();
    D.get_or_init(PageData::load)
}

fn same_type(a: &Value, b: &Value) -> bool {
    matches!(
        (a, b),
        (Value::Num(_), Value::Num(_))
            | (Value::Bool(_), Value::Bool(_))
            | (Value::Str(_), Value::Str(_))
            | (Value::Arr(_), Value::Arr(_))
            | (Value::Obj(_), Value::Obj(_))
    ) || (a.is_null() && matches!(b, Value::Str(_) | Value::Null))
}

/// `defaults` with what `value` has of each of its fields (same type; objects merged; a fixed
/// list of objects merged entry by entry, other lists taken as they are).
pub fn merged(defaults: &Value, value: Option<&Value>) -> Value {
    let Some(v) = value else {
        return defaults.clone();
    };
    match (defaults, v) {
        (Value::Obj(d), Value::Obj(x)) => {
            let mut out = Obj::new();
            for (k, dv) in d.iter() {
                out.insert(k.clone(), merged(dv, x.get(k)));
            }
            Value::Obj(out)
        }
        (Value::Arr(d), Value::Arr(x)) => {
            // A fixed list of objects (oscillators, envelopes, slots): as long as the default,
            // each merged; any other list as the value has it.
            if !matches!(d.first(), Some(Value::Obj(_))) {
                return v.clone();
            }
            Value::Arr(
                d.iter()
                    .enumerate()
                    .map(|(i, base)| match x.get(i) {
                        Some(e) if same_type(base, e) => merged(base, Some(e)),
                        _ => base.clone(),
                    })
                    .collect(),
            )
        }
        (d, x) if same_type(d, x) => x.clone(),
        (d, _) => d.clone(),
    }
}

/// A settings maker as data: [`merged`] defaults, and a patch device's abstractions kept
/// (pd-patch.js patchOf's `files`, which no default has).
pub fn settings_with(defaults: &Value, value: Option<&Value>) -> Value {
    let mut out = merged(defaults, value);
    if let (Value::Obj(o), Some(files)) = (
        &mut out,
        crate::pd::files_of(
            value
                .and_then(|v| v.get("patch"))
                .and_then(|p| p.get("files")),
        ),
    ) {
        // Only where the patch is the value's own (patchOf: the default's otherwise).
        let own = value
            .and_then(|v| v.get("patch"))
            .and_then(|p| p.get("text"))
            .is_some_and(|t| matches!(t, Value::Str(_)));
        if let (true, Some(Value::Obj(p))) = (own, o.get_mut("patch")) {
            p.insert("files", Value::Obj(files));
        }
    }
    out
}

/// lite.js hybridOf: a Hybrid Reverb keeps its own impulse response (`ir`, a media id, and
/// `irName`, at most 80 characters), which no default has.
fn keep_ir(out: &mut Value, value: Option<&Value>) {
    let (Value::Obj(o), Some(v)) = (out, value) else {
        return;
    };
    let Some(ir) = v
        .get("ir")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
    else {
        return;
    };
    let name: String = match v.get("irName") {
        Some(Value::Str(n)) => n.chars().take(80).collect(),
        _ => String::new(),
    };
    // In hybridOf's order: on, space, ir, irName, the rest.
    let at = o
        .keys()
        .position(|k| k == "space")
        .map_or(o.len(), |i| i + 1);
    o.insert_at(at, "ir".into(), ir.into());
    o.insert_at(at + 1, "irName".into(), name.into());
}

/// The page's registry for ripple-song: deviceSchema's data, and its settings makers as
/// [`merged`] defaults.
pub struct PageRegistry;

impl Registry for PageRegistry {
    fn schema(&self) -> &Schema {
        &data().schema
    }
    fn ask(&self, req: &Value) -> Result<Value, Error> {
        let d = data();
        let what = req.get("what").and_then(Value::as_str).unwrap_or("");
        let kind = req.get("kind").and_then(Value::as_str).unwrap_or("");
        let value = req.get("value").filter(|v| !v.is_null());
        let wet = req.get("wet") == Some(&Value::Bool(true));
        Ok(match what {
            "settings" => match d.kind(kind) {
                Some(k) => {
                    let base = if wet { k.wet.as_ref() } else { None }.unwrap_or(&k.defaults);
                    let mut out = settings_with(base, value);
                    if kind == "hybrid" {
                        keep_ir(&mut out, value);
                    }
                    out
                }
                None => Value::Null,
            },
            "instrument" => match d.instrument(kind) {
                Some(i) => settings_with(&i.defaults, value),
                None => Value::Null,
            },
            "pad" => merged(&d.pad, value),
            "split" => value.cloned().unwrap_or(Value::Null),
            "splitNames" => Value::Arr(Vec::new()),
            "splitName" => Value::Bool(false),
            w => return Err(Error(format!("no such device question: {w}"))),
        })
    }
}

/// Hands ripple-song the page's registry unless one is in already (the UI's own).
pub fn install() {
    if ripple_song::devices::registry().is_err() {
        ripple_song::devices::set_registry(Rc::new(PageRegistry));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_reads() {
        let d = data();
        assert_eq!(d.kind("synth").and_then(|k| k.code), Some(96));
        assert!(d.kind("comp").unwrap().custom);
        assert!(d.instrument("analog").unwrap().synth3);
        assert!(!d.kind("autoPan").unwrap().layout.is_empty());
        let m = merged(
            &parse(r#"{"a":1,"b":{"c":2,"d":"x"},"e":[{"f":1,"g":2},{"f":0,"g":0}],"h":[]}"#)
                .unwrap(),
            Some(&parse(r#"{"a":5,"b":{"c":"no"},"e":[{"f":3}],"h":[1,2],"z":1}"#).unwrap()),
        );
        assert_eq!(
            m.to_json(),
            r#"{"a":5,"b":{"c":2,"d":"x"},"e":[{"f":3,"g":2},{"f":0,"g":0}],"h":[1,2]}"#
        );
    }

    #[test]
    fn a_hybrid_reverb_keeps_its_own_impulse_response() {
        let ask = |v: &str| {
            PageRegistry
                .ask(
                    &parse(&format!(
                        r#"{{"what":"settings","kind":"hybrid","value":{v}}}"#
                    ))
                    .unwrap(),
                )
                .unwrap()
        };
        let x = ask(r#"{"space":"user","ir":"m-1","irName":"Hall"}"#);
        assert_eq!(x.get("ir").and_then(Value::as_str), Some("m-1"));
        assert_eq!(x.get("irName").and_then(Value::as_str), Some("Hall"));
        assert!(ask(r#"{"space":"user"}"#).get("ir").is_none());
    }
}
