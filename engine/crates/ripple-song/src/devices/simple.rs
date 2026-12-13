//! A small device registry for Rust's own tests and benches: a dozen kinds, each kind's settings
//! made valid by taking its defaults and what the value has of each (same type). The page's
//! registry (core/song-devices.js) is the real one; core/tests/song-devices.test.js holds Rust's
//! commands to lite.js with it.

use super::schema::{Registry, Schema};
use crate::json::{parse, Obj, Value};
use crate::song::Error;

const SCHEMA: &str = r#"{
 "kinds": {
  "eq": {"role": "audio", "params": [["low", -24, 24], ["mid", -24, 24], ["high", -24, 24]]},
  "comp": {"role": "audio", "keyed": true, "params": [["threshold", -60, 0], ["ratio", 1, 20, true]]},
  "saturator": {"role": "audio", "params": [["drive", 0, 36]]},
  "reverb": {"role": "audio", "params": [["size", 0, 1], ["mix", 0, 1]]},
  "rack": {"role": "rack", "params": []},
  "instrumentRack": {"role": "rack", "params": []},
  "drumRack": {"role": "rack", "params": []},
  "midiRack": {"role": "rack", "params": []},
  "midiArp": {"role": "midi", "params": [["rate", 0, 1]]},
  "synth": {"role": "instrument", "params": [["cutoff", 20, 20000, true]]},
  "drumSampler": {"role": "instrument", "params": [["gain", -60, 12]]},
  "plugin": {"role": "plugin", "params": []},
  "lfo": {"role": "audio", "modulator": true, "params": [["rate", 0, 1]]}
 },
 "plain": ["synth", "drumSampler"],
 "legacy": ["eq", "comp", "saturator", "reverb"],
 "deviceKeys": ["eq", "comp", "saturator", "reverb"],
 "midiFx": ["midiArp"],
 "effectKeys": ["reverb"],
 "instruments": [{"key": "synth", "field": "instrument", "deep": [], "rack": false}, {"key": "drums", "field": "drums", "deep": [], "rack": true}],
 "trackKeys": ["name", "color", "gain", "pan", "mute", "solo", "active", "sends", "sendsPre", "eq", "comp", "saturator", "reverb", "chain", "group", "folded", "output", "extOut", "sidechain", "input", "midiFrom", "midiTo", "xfade", "monitor", "instrument", "instrumentKind", "drums", "plugins", "automation", "takeLanes", "frozen", "midiChain", "midiArp", "devices"],
 "automatable": [["eqMid", "eq", "mid"]],
 "autoKeys": ["gain", "pan", "eqMid"],
 "returnKeys": ["name", "gain", "pan", "mute", "devices"]
}"#;

const DEFAULTS: &str = r#"{
 "eq": {"on": false, "low": 0, "mid": 0, "high": 0},
 "comp": {"on": false, "threshold": -18, "ratio": 4},
 "saturator": {"on": true, "drive": 6},
 "reverb": {"on": false, "size": 0.5, "mix": 0.3},
 "midiArp": {"on": true, "rate": 0.25},
 "synth": {"cutoff": 2400, "gain": -12},
 "drumSampler": {"media": null, "name": "", "gain": 0},
 "lfo": {"on": true, "rate": 0.5, "maps": []},
 "pad": {"media": null, "name": "", "gain": 0, "choke": 0}
}"#;

/// The registry: a dozen kinds with simple settings.
pub struct Simple {
    schema: Schema,
    defaults: Obj,
}

impl Default for Simple {
    fn default() -> Self {
        let schema = Schema::from_value(&parse(SCHEMA).expect("schema")).expect("schema");
        let defaults = parse(DEFAULTS)
            .expect("defaults")
            .as_obj()
            .cloned()
            .unwrap_or_default();
        Simple { schema, defaults }
    }
}

fn same_type(a: &Value, b: &Value) -> bool {
    matches!(
        (a, b),
        (Value::Num(_), Value::Num(_))
            | (Value::Bool(_), Value::Bool(_))
            | (Value::Str(_), Value::Str(_))
            | (Value::Arr(_), Value::Arr(_))
    ) || (a.is_null() && (b.is_null() || matches!(b, Value::Str(_))))
}

impl Simple {
    fn merged(&self, kind: &str, value: Option<&Value>) -> Value {
        let mut out = self
            .defaults
            .get(kind)
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default();
        if let Some(v) = value.and_then(Value::as_obj) {
            for (k, d) in out.clone().iter() {
                if let Some(x) = v.get(k) {
                    if same_type(d, x) {
                        out.insert(k.clone(), x.clone());
                    }
                }
            }
        }
        Value::Obj(out)
    }
}

impl Registry for Simple {
    fn schema(&self) -> &Schema {
        &self.schema
    }
    fn ask(&self, req: &Value) -> Result<Value, Error> {
        let what = req.get("what").and_then(Value::as_str).unwrap_or("");
        let kind = req.get("kind").and_then(Value::as_str).unwrap_or("");
        let value = req.get("value");
        Ok(match what {
            "settings" | "instrument" => self.merged(kind, value),
            "pad" => self.merged("pad", value),
            "splitNames" => Value::Arr(Vec::new()),
            "splitName" => Value::Bool(false),
            _ => Value::Null,
        })
    }
}
