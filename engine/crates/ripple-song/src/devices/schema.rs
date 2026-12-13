//! The device registry as the song asks it: data about each kind (core/song-devices.js
//! deviceSchema) and its normalisers (deviceHook), handed in by whoever embeds the song.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::json::{Obj, Value};
use crate::song::Error;

/// One kind of device as the song needs to know it.
#[derive(Clone, Debug, Default)]
pub struct Kind {
    /// 'audio', 'midi', 'instrument', 'rack', 'plugin', 'modulator'...
    pub role: String,
    /// It can hear a sidechain of its own (lite.js KEYED_KINDS).
    pub keyed: bool,
    /// Its automatable parameters: (field, min, max, log).
    pub params: Vec<(String, f64, f64, bool)>,
    /// A modulator: its `maps` move other devices' parameters (sound4.js isModulator).
    pub modulator: bool,
}

/// An instrument a track plays (core/devices/registry.js INSTRUMENTS), in picker order.
#[derive(Clone, Debug, Default)]
pub struct Instrument {
    pub key: String,
    pub field: String,
    pub deep: Vec<String>,
    pub rack: bool,
    /// It plays a sample of its own (a preset without one keeps the one playing).
    pub media: bool,
}

/// The registry's data (core/song-devices.js deviceSchema).
#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub kinds: HashMap<String, Kind>,
    pub plain: Vec<String>,
    pub legacy: Vec<String>,
    pub device_keys: Vec<String>,
    pub midi_fx: Vec<String>,
    pub effect_keys: Vec<String>,
    pub instruments: Vec<Instrument>,
    pub track_keys: Vec<String>,
    pub automatable: Vec<(String, String, String)>,
    pub auto_keys: Vec<String>,
    pub return_keys: Vec<String>,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

pub const RACKS: [&str; 4] = ["rack", "instrumentRack", "drumRack", "midiRack"];
pub const CHAIN_RACKS: [&str; 3] = ["instrumentRack", "drumRack", "midiRack"];

impl Schema {
    /// From deviceSchema()'s JSON.
    pub fn from_value(v: &Value) -> Result<Schema, Error> {
        let Some(o) = v.as_obj() else {
            return Err(Error("a device schema is an object".into()));
        };
        let mut kinds = HashMap::new();
        for (k, x) in o
            .get("kinds")
            .and_then(Value::as_obj)
            .into_iter()
            .flat_map(Obj::iter)
        {
            let params = x
                .get("params")
                .and_then(Value::as_arr)
                .map(|a| {
                    a.iter()
                        .filter_map(|p| {
                            let p = p.as_arr()?;
                            Some((
                                p.first()?.as_str()?.to_string(),
                                p.get(1)?.as_f64()?,
                                p.get(2)?.as_f64()?,
                                p.get(3) == Some(&Value::Bool(true)),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            kinds.insert(
                k.clone(),
                Kind {
                    role: x.get("role").and_then(Value::as_str).unwrap_or("").into(),
                    keyed: x.get("keyed") == Some(&Value::Bool(true)),
                    params,
                    modulator: x.get("modulator") == Some(&Value::Bool(true)),
                },
            );
        }
        let instruments = o
            .get("instruments")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .map(|i| Instrument {
                        key: i.get("key").and_then(Value::as_str).unwrap_or("").into(),
                        field: i.get("field").and_then(Value::as_str).unwrap_or("").into(),
                        deep: strings(i.get("deep")),
                        rack: i.get("rack") == Some(&Value::Bool(true)),
                        media: i.get("media") == Some(&Value::Bool(true)),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let automatable = o
            .get("automatable")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .filter_map(|x| {
                        let x = x.as_arr()?;
                        Some((
                            x.first()?.as_str()?.into(),
                            x.get(1)?.as_str()?.into(),
                            x.get(2)?.as_str()?.into(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Schema {
            kinds,
            plain: strings(o.get("plain")),
            legacy: strings(o.get("legacy")),
            device_keys: strings(o.get("deviceKeys")),
            midi_fx: strings(o.get("midiFx")),
            effect_keys: strings(o.get("effectKeys")),
            instruments,
            track_keys: strings(o.get("trackKeys")),
            automatable,
            auto_keys: strings(o.get("autoKeys")),
            return_keys: strings(o.get("returnKeys")),
        })
    }

    pub fn known(&self, kind: &str) -> bool {
        self.kinds.contains_key(kind)
    }
    pub fn role(&self, kind: &str) -> &str {
        self.kinds.get(kind).map(|k| k.role.as_str()).unwrap_or("")
    }
    pub fn keyed(&self, kind: &str) -> bool {
        self.kinds.get(kind).is_some_and(|k| k.keyed)
    }
    /// lite.js isRackKind, isChainRack.
    pub fn is_rack(&self, kind: &str) -> bool {
        RACKS.contains(&kind)
    }
    pub fn is_chain_rack(&self, kind: &str) -> bool {
        CHAIN_RACKS.contains(&kind)
    }
    /// lite.js isPlainInstrument, isInstrumentKind, isMidiKind, isMidiSide.
    pub fn is_plain(&self, kind: &str) -> bool {
        self.plain.iter().any(|k| k == kind)
    }
    pub fn is_instrument(&self, kind: &str) -> bool {
        self.is_plain(kind) || kind == "instrumentRack" || kind == "drumRack"
    }
    pub fn is_midi(&self, kind: &str) -> bool {
        self.role(kind) == "midi"
    }
    pub fn is_midi_side(&self, kind: &str) -> bool {
        self.is_midi(kind) || kind == "midiRack"
    }
    /// An instrument by its key.
    pub fn instrument(&self, kind: &str) -> Option<&Instrument> {
        self.instruments.iter().find(|i| i.key == kind)
    }
    /// lite.js INST_FIELD: the track field a plain instrument device writes (not the Drum Rack).
    pub fn inst_field(&self, kind: &str) -> Option<&str> {
        self.instrument(kind)
            .filter(|i| !i.rack)
            .map(|i| i.field.as_str())
    }
    /// A modulator kind (its `maps` move other devices' parameters).
    pub fn is_modulator(&self, kind: &str) -> bool {
        self.kinds.get(kind).is_some_and(|k| k.modulator)
    }
    /// lite.js INSTRUMENT_KINDS: what a track can play.
    pub fn is_track_instrument(&self, kind: &str) -> bool {
        self.instruments.iter().any(|i| i.key == kind)
    }
    /// A kind's automatable parameter.
    pub fn param(&self, kind: &str, field: &str) -> Option<(f64, f64, bool)> {
        self.kinds
            .get(kind)?
            .params
            .iter()
            .find(|p| p.0 == field)
            .map(|p| (p.1, p.2, p.3))
    }
}

/// The device registry: its data and its normalisers (core/song-devices.js deviceHook).
pub trait Registry {
    fn schema(&self) -> &Schema;
    /// `{ what, kind?, value?, wet? }` → the answer (see deviceHook).
    fn ask(&self, req: &Value) -> Result<Value, Error>;
}

thread_local! {
    static REGISTRY: RefCell<Option<Rc<dyn Registry>>> = const { RefCell::new(None) };
}

/// Hands in the device registry the device commands ask (once, as the song module loads).
pub fn set_registry(r: Rc<dyn Registry>) {
    REGISTRY.with(|x| *x.borrow_mut() = Some(r));
}

/// The registry handed in, or an error the page can read.
pub fn registry() -> Result<Rc<dyn Registry>, Error> {
    REGISTRY
        .with(|x| x.borrow().clone())
        .ok_or_else(|| Error("the device registry isn't loaded".into()))
}

/// The registry with its questions as calls.
pub(crate) struct Reg(pub Rc<dyn Registry>);

impl Reg {
    pub fn get() -> Result<Reg, Error> {
        registry().map(Reg)
    }
    pub fn s(&self) -> &Schema {
        self.0.schema()
    }
    fn ask(
        &self,
        what: &str,
        kind: Option<&str>,
        value: Option<&Value>,
        wet: bool,
    ) -> Result<Value, Error> {
        let mut q = Obj::new();
        q.insert("what", what);
        if let Some(k) = kind {
            q.insert("kind", k);
        }
        q.insert("value", value.cloned().unwrap_or(Value::Null));
        if wet {
            q.insert("wet", true);
        }
        self.0.ask(&Value::Obj(q))
    }
    /// A kind's settings made valid (DEVICE_KINDS[kind].settings(value, wet)).
    pub fn settings(&self, kind: &str, value: Option<&Value>, wet: bool) -> Result<Obj, Error> {
        match self.ask("settings", Some(kind), value, wet)? {
            Value::Obj(o) => Ok(o),
            _ => Err(Error(format!("no settings for {kind}"))),
        }
    }
    /// An instrument's settings (INSTRUMENTS[kind].of(value)).
    pub fn instrument(&self, kind: &str, value: Option<&Value>) -> Result<Value, Error> {
        self.ask("instrument", Some(kind), value, false)
    }
    /// A Drum Rack pad's settings (padOf).
    pub fn pad(&self, value: Option<&Value>) -> Result<Obj, Error> {
        match self.ask("pad", None, value, false)? {
            Value::Obj(o) => Ok(o),
            _ => Err(Error("no pad".into())),
        }
    }
    /// A rack's split made valid (tension.js splitOf), null for none.
    pub fn split(&self, value: Option<&Value>) -> Result<Value, Error> {
        self.ask("split", None, value, false)
    }
    /// The names of a split's chains (tension.js splitNames).
    pub fn split_names(&self, value: &Value) -> Result<Vec<String>, Error> {
        Ok(strings(Some(&self.ask(
            "splitNames",
            None,
            Some(value),
            false,
        )?)))
    }
    /// Whether a chain's name is one a split gives (tension.js SPLIT_NAME).
    pub fn split_name(&self, name: &str) -> Result<bool, Error> {
        Ok(self.ask("splitName", None, Some(&Value::from(name)), false)? == Value::Bool(true))
    }
}
