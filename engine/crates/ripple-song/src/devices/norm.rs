//! A device, a rack and a chain made valid, and the walks over a chain, as core/lite.js has them
//! (deviceOf, rackChainOf, chainRackOf, macroOf, pluginOf, sidechainOf, flatDevices, mapDevices,
//! placeOf, newDeviceId, chainFix, uidsFix). What each kind holds is the registry's (`Reg`).

use std::collections::HashSet;

use super::schema::Reg;
use super::*;
use crate::js::{clamp, finite, max, round, slice16, truthy};
use crate::json::{Obj, Value};
use crate::song::Error;

// ---- Small pieces ----

/// `x?.[k]` (undefined for anything that isn't an object).
pub fn at<'a>(v: Option<&'a Value>, k: &str) -> Option<&'a Value> {
    v.and_then(|v| v.as_obj()).and_then(|o| o.get(k))
}
pub fn num(v: Option<&Value>, d: f64) -> f64 {
    finite(v, d)
}
pub fn share(v: Option<&Value>, d: f64) -> f64 {
    clamp(num(v, d), 0.0, 1.0)
}
pub fn s(x: &str) -> Value {
    Value::Str(x.to_string())
}
pub fn kind_of(d: &Value) -> &str {
    d.get("kind").and_then(Value::as_str).unwrap_or("")
}
pub fn id_of(d: &Value) -> &str {
    d.get("id").and_then(Value::as_str).unwrap_or("")
}
pub fn arr(v: Option<&Value>) -> &[Value] {
    match v {
        Some(Value::Arr(a)) => a,
        _ => &[],
    }
}
/// `nameOf`: a string's first 80 units, '' for anything else.
pub fn name_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(x)) => slice16(x, 80),
        _ => String::new(),
    }
}
/// `nameOf(v) || d`.
fn name_or(v: Option<&Value>, d: impl FnOnce() -> String) -> Value {
    let n = name_of(v);
    Value::Str(if n.is_empty() { d() } else { n })
}
/// `Number.isInteger(v)`.
pub fn is_int(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Num(x)) if x.is_finite() && x.fract() == 0.0 => Some(*x),
        _ => None,
    }
}
/// lite.js laneOrNull.
pub fn lane_or_null(v: Option<&Value>) -> Option<f64> {
    is_int(v).filter(|x| *x >= 0.0 && *x < MAX_TRACKS)
}
/// `typeof v === 'object' && v` (an object or an array).
pub fn is_object(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::Obj(_)) | Some(Value::Arr(_)))
}
/// lite.js ID: `/^[A-Za-z][\w.-]{0,47}$/`.
pub fn is_id(v: Option<&Value>) -> bool {
    let Some(Value::Str(x)) = v else { return false };
    let b = x.as_bytes();
    !b.is_empty()
        && b.len() <= 48
        && b[0].is_ascii_alphabetic()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
}
/// lite.js isUid: `/^[\w.~-]{1,64}$/`.
pub fn is_uid(v: Option<&Value>) -> bool {
    let Some(Value::Str(x)) = v else { return false };
    let b = x.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'~' | b'-'))
}
/// core/notes.js noteName.
pub fn note_name(n: f64) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let r = round(n);
    let i = (((r % 12.0) + 12.0) % 12.0) as usize;
    format!(
        "{}{}",
        NAMES[i],
        crate::json::num_to_string((r / 12.0).floor() - 2.0)
    )
}
pub fn obj(v: &Value) -> Obj {
    v.as_obj().cloned().unwrap_or_default()
}

// ---- Sidechains and plug-ins ----

/// lite.js sidechainOf.
pub fn sidechain_of(x: Option<&Value>) -> Value {
    let mapped: Vec<Option<f64>> = arr(at(x, "from"))
        .iter()
        .map(|l| lane_or_null(Some(l)))
        .collect();
    let mut from = Vec::new();
    for (i, l) in mapped.iter().enumerate() {
        if let Some(l) = l {
            if mapped.iter().position(|y| y == &Some(*l)) == Some(i) {
                from.push(Value::Num(*l));
            }
        }
    }
    from.truncate(KEY_SOURCES);
    let mut o = Obj::new();
    o.insert("from", Value::Arr(from));
    o.insert("pre", truthy(at(x, "pre")));
    Value::Obj(o)
}

fn id_map(o: Option<&Value>, f: impl Fn(&Value) -> Option<Value>) -> Value {
    let mut out = Obj::new();
    let entries: Vec<(String, Value)> = match o {
        Some(Value::Obj(m)) => m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Some(Value::Arr(a)) => a
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v.clone()))
            .collect(),
        _ => Vec::new(),
    };
    for (k, v) in entries {
        if k.is_empty() || !k.bytes().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Some(x) = f(&v) {
            out.insert(k, x);
        }
    }
    Value::Obj(out)
}

/// lite.js pluginOf: a VST3 plug-in in a slot (or a chain's, slot -1) made valid, or None.
pub fn plugin_of(p: Option<&Value>) -> Option<Value> {
    let path = match at(p, "path") {
        Some(Value::Str(x)) if !x.is_empty() => x.clone(),
        _ => return None,
    };
    let slot = is_int(at(p, "slot")).filter(|s| *s >= -1.0 && *s < INSERTS)?;
    let cid = match at(p, "cid") {
        Some(Value::Str(c))
            if c.len() == 32
                && c.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
        {
            s(c)
        }
        _ => Value::Null,
    };
    let name = match at(p, "name") {
        Some(Value::Str(n)) if !n.is_empty() => slice16(n, 80),
        _ => {
            let base = path.rsplit(['\\', '/']).next().unwrap_or("").to_string();
            let low = base.to_ascii_lowercase();
            if low.ends_with(".vst3") {
                base[..base.len() - 5].to_string()
            } else {
                base
            }
        }
    };
    let mut o = Obj::new();
    o.insert("slot", slot);
    o.insert("path", path);
    o.insert("cid", cid);
    o.insert("name", name);
    o.insert("instrument", truthy(at(p, "instrument")));
    if at(p, "inApp") == Some(&Value::Bool(true)) {
        o.insert("inApp", true);
    }
    o.insert(
        "state",
        match at(p, "state") {
            Some(Value::Str(x)) => s(x),
            _ => Value::Null,
        },
    );
    o.insert(
        "names",
        id_map(at(p, "names"), |v| match v {
            Value::Str(x) => Some(Value::Str(slice16(x, 60))),
            _ => None,
        }),
    );
    o.insert(
        "values",
        id_map(at(p, "values"), |v| {
            let x = crate::js::to_number(Some(v));
            x.is_finite().then(|| Value::Num(clamp(x, 0.0, 1.0)))
        }),
    );
    Some(Value::Obj(o))
}

/// lite.js pluginsOf: one per slot, by slot.
pub fn plugins_of(list: Option<&Value>) -> Vec<Value> {
    let mut by: Vec<(f64, Value)> = Vec::new();
    for p in arr(list) {
        if let Some(q) = plugin_of(Some(p)) {
            let slot = q.get("slot").and_then(Value::as_f64).unwrap_or(0.0);
            if let Some(e) = by.iter_mut().find(|e| e.0 == slot) {
                e.1 = q;
            } else {
                by.push((slot, q));
            }
        }
    }
    by.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    by.into_iter().map(|e| e.1).collect()
}

// ---- Racks ----

/// lite.js zoneRangeOf.
pub fn zone_range_of(z: Option<&Value>, lo: f64, hi: f64) -> Value {
    let k = |v: Option<&Value>, d: f64| clamp(round(num(v, d)), 0.0, 127.0);
    let a = k(at(z, "lo"), lo);
    let b = max(a, k(at(z, "hi"), hi));
    let mut o = Obj::new();
    o.insert("lo", a);
    o.insert("hi", b);
    o.insert(
        "fadeLo",
        clamp(round(num(at(z, "fadeLo"), 0.0)), 0.0, b - a),
    );
    o.insert(
        "fadeHi",
        clamp(round(num(at(z, "fadeHi"), 0.0)), 0.0, b - a),
    );
    Value::Obj(o)
}

/// lite.js macroMapOf.
pub fn macro_map_of(x: &Value) -> Value {
    let mut o = Obj::new();
    o.insert("device", x.get("device").cloned().unwrap_or_default());
    o.insert("field", x.get("field").cloned().unwrap_or_default());
    o.insert("min", num(x.get("min"), 0.0));
    o.insert("max", num(x.get("max"), 1.0));
    let curve = clamp(num(x.get("curve"), 0.0), -1.0, 1.0);
    if curve != 0.0 && !curve.is_nan() {
        o.insert("curve", curve);
    }
    if x.get("shape") == Some(&s("s")) {
        o.insert("shape", "s");
    }
    Value::Obj(o)
}

fn macro_of(m: Option<&Value>, i: usize) -> Value {
    let maps: Vec<Value> = arr(at(m, "maps"))
        .iter()
        .filter(|x| {
            matches!(x.get("device"), Some(Value::Str(_)))
                && matches!(x.get("field"), Some(Value::Str(_)))
        })
        .take(MACRO_MAPS)
        .map(macro_map_of)
        .collect();
    let mut o = Obj::new();
    o.insert(
        "name",
        name_or(at(m, "name"), || format!("Macro {}", i + 1)),
    );
    o.insert("value", clamp(num(at(m, "value"), 0.0), 0.0, 1.0));
    o.insert("maps", Value::Arr(maps));
    Value::Obj(o)
}

fn macros_of(d: &Value) -> Value {
    let list = d.get("macros").and_then(Value::as_arr);
    Value::Arr(
        (0..MACROS)
            .map(|i| macro_of(list.and_then(|l| l.get(i)), i))
            .collect(),
    )
}

/// lite.js macroCountOf.
pub fn macro_count_of(r: &Value) -> f64 {
    clamp(
        round(num(r.get("macroCount"), DEFAULT_MACROS)),
        1.0,
        MACROS as f64,
    )
}

fn with_macro_count(mut out: Obj, d: &Value) -> Obj {
    let n = macro_count_of(d);
    if n != DEFAULT_MACROS {
        out.insert("macroCount", n);
    }
    out
}

fn variations_of(v: Option<&Value>) -> Value {
    Value::Arr(
        arr(v)
            .iter()
            .take(MAX_VARIATIONS)
            .enumerate()
            .map(|(i, x)| {
                let mut o = Obj::new();
                o.insert(
                    "name",
                    name_or(x.get("name"), || format!("Variation {}", i + 1)),
                );
                o.insert(
                    "values",
                    Value::Arr(
                        arr(at(Some(x), "values"))
                            .iter()
                            .take(MACROS)
                            .map(|y| Value::Num(clamp(num(Some(y), 0.0), 0.0, 1.0)))
                            .collect(),
                    ),
                );
                Value::Obj(o)
            })
            .collect(),
    )
}

/// The normaliser's state for one chain: the ids seen (a repeat is dropped), returns' wetness.
pub struct Norm<'a> {
    pub reg: &'a Reg,
    pub wet: bool,
    pub ids: HashSet<String>,
    /// Devices known to be valid already (their JSON): a leaf among them is kept as it is
    /// (deviceOf gives a valid device back unchanged), not asked of the registry again.
    pub trusted: HashSet<String>,
}

impl<'a> Norm<'a> {
    pub fn new(reg: &'a Reg, wet: bool) -> Self {
        Norm {
            reg,
            wet,
            ids: HashSet::new(),
            trusted: HashSet::new(),
        }
    }

    /// lite.js listOf.
    pub fn list(&mut self, list: Option<&Value>, depth: usize) -> Result<Vec<Value>, Error> {
        let mut out = Vec::new();
        for d in arr(list) {
            if let Some(x) = self.device(d, depth)? {
                out.push(x);
            }
        }
        Ok(out)
    }

    /// lite.js deviceOf.
    pub fn device(&mut self, d: &Value, depth: usize) -> Result<Option<Value>, Error> {
        let Some(mut out) = self.body(d, depth)? else {
            return Ok(None);
        };
        if kind_of(&out) != "plugin" && is_uid(d.get("uid")) {
            if let Value::Obj(o) = &mut out {
                o.insert("uid", d.get("uid").cloned().unwrap_or_default());
            }
        }
        Ok(Some(out))
    }

    fn body(&mut self, d: &Value, depth: usize) -> Result<Option<Value>, Error> {
        let kind = kind_of(d).to_string();
        if !d.as_obj().is_some()
            || !self.reg.s().known(&kind)
            || !matches!(d.get("id"), Some(Value::Str(_)))
            || !is_id(d.get("id"))
            || self.ids.contains(id_of(d))
        {
            return Ok(None);
        }
        self.ids.insert(id_of(d).to_string());
        let id = d.get("id").cloned().unwrap_or_default();
        if kind == "plugin" {
            let mut o = Obj::new();
            o.insert("id", id);
            o.insert("kind", "plugin");
            o.insert("on", d.get("on") != Some(&Value::Bool(false)));
            o.insert(
                "slot",
                clamp(round(num(d.get("slot"), 0.0)), 0.0, INSERTS - 1.0),
            );
            if is_object(d.get("sidechain")) {
                o.insert("sidechain", sidechain_of(d.get("sidechain")));
            }
            return Ok(Some(Value::Obj(o)));
        }
        if self.reg.s().is_chain_rack(&kind) {
            return self.chain_rack(d, depth);
        }
        if kind == "rack" {
            if depth >= RACK_DEPTH {
                return Ok(None);
            }
            let mut chains = Vec::new();
            for (i, c) in arr(d.get("chains")).iter().take(RACK_CHAINS).enumerate() {
                chains.push(self.rack_chain(c, i, depth)?);
            }
            let mut o = Obj::new();
            o.insert("id", id);
            o.insert("kind", "rack");
            o.insert("on", d.get("on") != Some(&Value::Bool(false)));
            o.insert(
                "name",
                name_or(d.get("name"), || "Audio Effect Rack".into()),
            );
            o.insert("chains", Value::Arr(chains));
            o.insert("macros", macros_of(d));
            let mut o = with_macro_count(o, d);
            if let Some(x @ Value::Obj(_)) = d.get("split") {
                let split = self.reg.split(Some(x))?;
                if truthy(Some(&split)) {
                    o.insert("split", split);
                }
            }
            return Ok(Some(Value::Obj(o)));
        }
        if !self.trusted.is_empty() && self.trusted.contains(&d.to_json()) {
            return Ok(Some(d.clone()));
        }
        let st = self.reg.settings(&kind, Some(d), self.wet)?;
        let mut o = Obj::new();
        o.insert("id", id);
        o.insert("kind", kind.as_str());
        for (k, v) in st.iter() {
            o.insert(k.clone(), v.clone());
        }
        match d.get("on") {
            None | Some(Value::Null) => {}
            v => {
                o.insert("on", truthy(v));
            }
        }
        if self.reg.s().keyed(&kind) && is_object(d.get("sidechain")) {
            o.insert("sidechain", sidechain_of(d.get("sidechain")));
        } else if kind == "vocoder" {
            if let Some(l) = lane_or_null(d.get("source")) {
                let mut x = Obj::new();
                x.insert("from", Value::Arr(vec![Value::Num(l)]));
                x.insert("pre", d.get("sourcePre").cloned().unwrap_or_default());
                o.insert("sidechain", sidechain_of(Some(&Value::Obj(x))));
            }
        }
        Ok(Some(Value::Obj(o)))
    }

    fn chain_id(c: Option<&Value>, i: usize, base: &str) -> Value {
        match c.and_then(|c| c.get("id")) {
            v @ Some(Value::Str(x)) if is_id(v) => s(x),
            _ => Value::Str(format!("{base}{}", i + 1)),
        }
    }

    /// lite.js rackChainOf (an Audio Effect Rack's chain).
    fn rack_chain(&mut self, c: &Value, i: usize, depth: usize) -> Result<Value, Error> {
        let c = Some(c).filter(|c| c.as_obj().is_some());
        let mut o = Obj::new();
        o.insert("id", Self::chain_id(c, i, "chain"));
        o.insert(
            "name",
            name_or(at(c, "name"), || format!("Chain {}", i + 1)),
        );
        o.insert("volume", clamp(num(at(c, "volume"), 1.0), 0.0, 4.0));
        o.insert("pan", clamp(num(at(c, "pan"), 0.0), -1.0, 1.0));
        o.insert("mute", truthy(at(c, "mute")));
        o.insert("solo", truthy(at(c, "solo")));
        let all = self.list(at(c, "devices"), depth + 1)?;
        let s = self.reg.s();
        o.insert(
            "devices",
            Value::Arr(
                all.into_iter()
                    .filter(|d| kind_of(d) != "plugin" && !s.is_midi(kind_of(d)))
                    .collect(),
            ),
        );
        Ok(Value::Obj(o))
    }

    fn fx_role(&self, d: &Value) -> bool {
        matches!(self.reg.s().role(kind_of(d)), "audio" | "rack" | "plugin")
    }

    /// lite.js rackChainOfKind (an Instrument, Drum or MIDI Effect Rack's chain).
    fn kind_chain(&mut self, kind: &str, c: &Value, i: usize) -> Result<Value, Error> {
        let c = Some(c).filter(|c| c.as_obj().is_some());
        let drum = kind == "drumRack";
        let note = clamp(round(num(at(c, "note"), 36.0 + i as f64)), 0.0, 127.0);
        let mut base = Obj::new();
        base.insert("id", Self::chain_id(c, i, "chain"));
        base.insert(
            "name",
            name_or(at(c, "name"), || {
                if drum {
                    note_name(note)
                } else {
                    format!("Chain {}", i + 1)
                }
            }),
        );
        base.insert("volume", clamp(num(at(c, "volume"), 1.0), 0.0, 4.0));
        base.insert("pan", clamp(num(at(c, "pan"), 0.0), -1.0, 1.0));
        base.insert("mute", truthy(at(c, "mute")));
        base.insert("solo", truthy(at(c, "solo")));
        let all = self.list(at(c, "devices"), 1)?;
        let sch = self.reg.s();
        if kind == "midiRack" {
            base.insert("key", zone_range_of(at(c, "key"), 0.0, 127.0));
            base.insert("vel", zone_range_of(at(c, "vel"), 1.0, 127.0));
            base.insert("sel", zone_range_of(at(c, "sel"), 0.0, 127.0));
            base.insert(
                "devices",
                Value::Arr(
                    all.into_iter()
                        .filter(|d| sch.is_midi(kind_of(d)))
                        .collect(),
                ),
            );
            return Ok(Value::Obj(base));
        }
        let inst = all
            .iter()
            .find(|d| sch.is_plain(kind_of(d)) && (drum || kind_of(d) != "drumSampler"))
            .cloned();
        let mut devices: Vec<Value> = inst.into_iter().collect();
        devices.extend(all.into_iter().filter(|d| self.fx_role(d)));
        if truthy(at(c, "plugin")) {
            let mut p = at(c, "plugin")
                .and_then(Value::as_obj)
                .cloned()
                .unwrap_or_default();
            p.insert("slot", -1.0);
            p.insert("instrument", true);
            if let Some(plug) = plugin_of(Some(&Value::Obj(p))) {
                base.insert("plugin", plug);
            }
        }
        if drum {
            base.insert("note", note);
            base.insert("choke", clamp(round(num(at(c, "choke"), 0.0)), 0.0, 16.0));
            let sends = at(c, "sends").and_then(Value::as_arr);
            base.insert(
                "sends",
                Value::Arr(
                    (0..DRUM_RETURNS)
                        .map(|r| {
                            Value::Num(share(
                                Some(sends.and_then(|a| a.get(r)).unwrap_or(&Value::Num(0.0))),
                                0.0,
                            ))
                        })
                        .collect(),
                ),
            );
        } else {
            base.insert("key", zone_range_of(at(c, "key"), 0.0, 127.0));
            base.insert("vel", zone_range_of(at(c, "vel"), 1.0, 127.0));
            base.insert("sel", zone_range_of(at(c, "sel"), 0.0, 127.0));
        }
        base.insert("devices", Value::Arr(devices));
        Ok(Value::Obj(base))
    }

    /// lite.js chainRackOf.
    fn chain_rack(&mut self, d: &Value, depth: usize) -> Result<Option<Value>, Error> {
        if depth > 0 {
            return Ok(None);
        }
        let kind = kind_of(d).to_string();
        let most = match kind.as_str() {
            "drumRack" => DRUM_CHAINS,
            "midiRack" => MIDI_CHAINS,
            _ => INST_CHAINS,
        };
        let mut chains = Vec::new();
        for (i, c) in arr(d.get("chains")).iter().take(most).enumerate() {
            chains.push(self.kind_chain(&kind, c, i)?);
        }
        let name = match kind.as_str() {
            "drumRack" => "Drum Rack",
            "midiRack" => "MIDI Effect Rack",
            _ => "Instrument Rack",
        };
        let mut o = Obj::new();
        o.insert("id", d.get("id").cloned().unwrap_or_default());
        o.insert("kind", kind.as_str());
        o.insert("on", d.get("on") != Some(&Value::Bool(false)));
        o.insert("name", name_or(d.get("name"), || name.into()));
        o.insert("chains", Value::Arr(chains));
        o.insert("macros", macros_of(d));
        o.insert(
            "selector",
            clamp(round(num(d.get("selector"), 0.0)), 0.0, 127.0),
        );
        o.insert("variations", variations_of(d.get("variations")));
        let mut o = with_macro_count(o, d);
        if d.get("roundRobin") == Some(&Value::Bool(true)) && kind != "drumRack" {
            o.insert("roundRobin", true);
        }
        if kind == "drumRack" {
            let keys = self.reg.s().return_keys.clone();
            let mut rets = Vec::new();
            for (i, r) in arr(d.get("returns")).iter().take(DRUM_RETURNS).enumerate() {
                let r = Some(r).filter(|r| r.as_obj().is_some());
                let mut x = Obj::new();
                x.insert("id", Self::chain_id(r, i, "return"));
                x.insert(
                    "name",
                    name_or(at(r, "name"), || {
                        format!("Return {}", keys.get(i).map(String::as_str).unwrap_or(""))
                    }),
                );
                x.insert("volume", clamp(num(at(r, "volume"), 1.0), 0.0, 4.0));
                x.insert("pan", clamp(num(at(r, "pan"), 0.0), -1.0, 1.0));
                x.insert("mute", truthy(at(r, "mute")));
                let all = self.list(at(r, "devices"), 1)?;
                x.insert(
                    "devices",
                    Value::Arr(all.into_iter().filter(|d| self.fx_role(d)).collect()),
                );
                rets.push(Value::Obj(x));
            }
            o.insert("returns", Value::Arr(rets));
        }
        Ok(Some(Value::Obj(o)))
    }
}

// ---- Walks ----

/// lite.js subChains: a rack's chains (a Drum Rack's returns after its pads).
pub fn sub_chains(d: &Value) -> Vec<&Value> {
    let mut out: Vec<&Value> = arr(d.get("chains")).iter().collect();
    if kind_of(d) == "drumRack" {
        out.extend(arr(d.get("returns")).iter());
    }
    out
}

/// lite.js withSubChains.
pub fn with_sub_chains(d: &Value, list: Vec<Value>) -> Value {
    let mut o = obj(d);
    if kind_of(d) != "drumRack" {
        o.insert("chains", Value::Arr(list));
        return Value::Obj(o);
    }
    let n = arr(d.get("chains")).len().min(list.len());
    let mut list = list;
    let rest = list.split_off(n);
    o.insert("chains", Value::Arr(list));
    o.insert("returns", Value::Arr(rest));
    Value::Obj(o)
}

/// lite.js flatDevices (`plugins`: keyableDevices, the plug-ins' entries too).
pub fn flat<'v>(list: &'v [Value], plugins: bool, out: &mut Vec<&'v Value>) {
    for d in list {
        if kind_of(d) == "plugin" {
            if plugins {
                out.push(d);
            }
            continue;
        }
        out.push(d);
        if super::schema::RACKS.contains(&kind_of(d)) {
            for c in sub_chains(d) {
                flat(arr(c.get("devices")), plugins, out);
            }
        }
    }
}
pub fn flat_devices(list: &[Value]) -> Vec<&Value> {
    let mut out = Vec::new();
    flat(list, false, &mut out);
    out
}
/// lite.js allPlugins.
pub fn all_plugins(list: &[Value]) -> Vec<&Value> {
    let mut all = Vec::new();
    flat(list, true, &mut all);
    all.into_iter().filter(|d| kind_of(d) == "plugin").collect()
}
/// lite.js findDevice.
pub fn find_device<'v>(list: &'v [Value], id: &str) -> Option<&'v Value> {
    flat_devices(list)
        .into_iter()
        .find(|d| id_of(d) == id)
        .or_else(|| list.iter().find(|d| id_of(d) == id))
}
/// lite.js allIds.
pub fn all_ids(list: &[Value]) -> HashSet<String> {
    let mut out = HashSet::new();
    let fl = flat_devices(list);
    for d in &fl {
        out.insert(id_of(d).to_string());
    }
    for d in all_plugins(list) {
        out.insert(id_of(d).to_string());
    }
    for d in fl {
        if super::schema::RACKS.contains(&kind_of(d)) {
            for c in sub_chains(d) {
                out.insert(
                    c.get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                );
            }
        }
    }
    out
}
/// lite.js newDeviceId (`used`: allIds of the chain).
pub fn fresh_id(used: &HashSet<String>, kind: &str) -> String {
    if !used.contains(kind) {
        return kind.to_string();
    }
    (2..)
        .map(|n| format!("{kind}-{n}"))
        .find(|x| !used.contains(x))
        .unwrap_or_default()
}

/// lite.js mapDevices: `f` gives the new device, or None to take it out.
pub fn map_devices(list: &[Value], f: &mut dyn FnMut(&Value) -> Option<Value>) -> Vec<Value> {
    let mut out = Vec::new();
    for d in list {
        let Some(n) = f(d) else { continue };
        if super::schema::RACKS.contains(&kind_of(&n)) {
            let subs: Vec<Value> = sub_chains(&n)
                .into_iter()
                .map(|c| {
                    let mut c2 = obj(c);
                    c2.insert("devices", Value::Arr(map_devices(arr(c.get("devices")), f)));
                    Value::Obj(c2)
                })
                .collect();
            out.push(with_sub_chains(&n, subs));
        } else {
            out.push(n);
        }
    }
    out
}

/// Where a device sits (lite.js placeOf): (rack id, chain) of its list, None at the top; index.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub rack: Option<String>,
    pub chain: usize,
    pub index: usize,
}
pub fn place_of(list: &[Value], id: &str) -> Option<Place> {
    fn walk(l: &[Value], id: &str, rack: Option<&str>, chain: usize) -> Option<Place> {
        if let Some(i) = l.iter().position(|d| id_of(d) == id) {
            return Some(Place {
                rack: rack.map(String::from),
                chain,
                index: i,
            });
        }
        for d in l {
            if super::schema::RACKS.contains(&kind_of(d)) {
                for (c, ch) in sub_chains(d).into_iter().enumerate() {
                    if let Some(p) = walk(arr(ch.get("devices")), id, Some(id_of(d)), c) {
                        return Some(p);
                    }
                }
            }
        }
        None
    }
    walk(list, id, None, 0)
}
/// The list at a place, read.
pub fn list_at<'v>(list: &'v [Value], rack: Option<&str>, chain: usize) -> Option<&'v [Value]> {
    match rack {
        None => Some(list),
        Some(r) => find_device(list, r)
            .and_then(|d| sub_chains(d).get(chain).map(|c| arr(c.get("devices")))),
    }
}
/// lite.js withList: the list at a place replaced by `f`'s.
pub fn with_list(
    list: &[Value],
    rack: Option<&str>,
    chain: usize,
    f: impl FnOnce(&[Value]) -> Vec<Value>,
) -> Vec<Value> {
    let Some(r) = rack else {
        return f(list);
    };
    let mut f = Some(f);
    map_devices(list, &mut |d| {
        // As lite.js: whatever has that id (a device that isn't a rack gets an empty chain
        // list, and what was put into it is lost).
        if id_of(d) != r {
            return Some(d.clone());
        }
        let subs: Vec<Value> = sub_chains(d)
            .into_iter()
            .enumerate()
            .map(|(i, c)| {
                if i == chain {
                    if let Some(f) = f.take() {
                        let mut c2 = obj(c);
                        c2.insert("devices", Value::Arr(f(arr(c.get("devices")))));
                        return Value::Obj(c2);
                    }
                }
                c.clone()
            })
            .collect();
        Some(with_sub_chains(d, subs))
    })
}

/// lite.js chainFix: MIDI effects first (instrument tracks only), one instrument, one entry per
/// plug-in slot, at most DEVICE_SLOTS devices.
pub fn chain_fix(reg: &Reg, list: Vec<Value>, midi: bool, plugins: &[Value]) -> Vec<Value> {
    let sch = reg.s();
    let out: Vec<Value> = list
        .into_iter()
        .filter(|d| {
            if sch.is_midi_side(kind_of(d)) || sch.is_instrument(kind_of(d)) {
                midi
            } else {
                true
            }
        })
        .collect();
    let inst = out
        .iter()
        .position(|d| sch.is_instrument(kind_of(d)) && kind_of(d) != "drumSampler");
    let mut ordered: Vec<Value> = out
        .iter()
        .filter(|d| sch.is_midi_side(kind_of(d)))
        .cloned()
        .collect();
    if let Some(i) = inst {
        ordered.push(out[i].clone());
    }
    ordered.extend(
        out.iter()
            .filter(|d| !sch.is_midi_side(kind_of(d)) && !sch.is_instrument(kind_of(d)))
            .cloned(),
    );
    let mut slots: Vec<f64> = Vec::new();
    for p in plugins {
        let sl = p.get("slot").and_then(Value::as_f64).unwrap_or(-1.0);
        if sl >= 0.0 && !slots.contains(&sl) {
            slots.push(sl);
        }
    }
    let mut seen: Vec<f64> = Vec::new();
    fn nest(sch: &super::Schema, l: Vec<Value>, slots: &[f64], seen: &mut Vec<f64>) -> Vec<Value> {
        let kept: Vec<Value> = l
            .into_iter()
            .filter(|d| {
                if kind_of(d) != "plugin" {
                    return true;
                }
                let sl = d.get("slot").and_then(Value::as_f64).unwrap_or(f64::NAN);
                if slots.contains(&sl) && !seen.contains(&sl) {
                    seen.push(sl);
                    true
                } else {
                    false
                }
            })
            .collect();
        kept.into_iter()
            .map(|d| {
                if sch.is_chain_rack(kind_of(&d)) {
                    let subs = sub_chains(&d)
                        .into_iter()
                        .map(|c| {
                            let mut c2 = obj(c);
                            c2.insert(
                                "devices",
                                Value::Arr(nest(sch, arr(c.get("devices")).to_vec(), slots, seen)),
                            );
                            Value::Obj(c2)
                        })
                        .collect();
                    with_sub_chains(&d, subs)
                } else {
                    d
                }
            })
            .collect()
    }
    let mut out = nest(sch, ordered, &slots, &mut seen);
    let mut sorted = slots.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    for sl in sorted {
        if !seen.contains(&sl) {
            let id = fresh_id(
                &all_ids(&out),
                &format!("plug{}", crate::json::num_to_string(sl)),
            );
            let mut o = Obj::new();
            o.insert("id", id);
            o.insert("kind", "plugin");
            o.insert("on", true);
            o.insert("slot", sl);
            out.push(Value::Obj(o));
        }
    }
    let mut n = 0usize;
    fn fit(l: Vec<Value>, n: &mut usize) -> Vec<Value> {
        let mut out = Vec::new();
        for d in l {
            if kind_of(&d) == "plugin" {
                out.push(d);
                continue;
            }
            if *n >= DEVICE_SLOTS {
                continue;
            }
            *n += 1;
            if super::schema::RACKS.contains(&kind_of(&d)) {
                let mut o = obj(&d);
                for key in ["chains", "returns"] {
                    if key == "returns" && kind_of(&d) != "drumRack" {
                        continue;
                    }
                    if let Some(Value::Arr(cs)) = o.get(key).cloned() {
                        let cs: Vec<Value> = cs
                            .into_iter()
                            .map(|c| {
                                let mut c2 = obj(&c);
                                if let Some(Value::Arr(ds)) = c2.get("devices").cloned() {
                                    c2.insert("devices", Value::Arr(fit(ds, n)));
                                }
                                Value::Obj(c2)
                            })
                            .collect();
                        o.insert(key, Value::Arr(cs));
                    }
                }
                out.push(Value::Obj(o));
            } else {
                out.push(d);
            }
        }
        out
    }
    fit(out, &mut n)
}

/// lite.js uidsFix for one owner: `seen` holds the uids kept song-wide (and those filled before
/// this owner); a device whose uid is missing or not its own gets `${prefix}${id}` (~2, ~3...).
/// `keep`: per flat device (flatDevices order), whether it keeps its uid.
pub fn fill_uids(
    devices: &[Value],
    prefix: &str,
    keep: &[bool],
    seen: &mut HashSet<String>,
) -> Vec<Value> {
    if keep.iter().all(|k| *k) {
        return devices.to_vec();
    }
    let mut j = 0usize;
    map_devices(devices, &mut |d| {
        if kind_of(d) == "plugin" {
            return Some(d.clone());
        }
        let k = keep.get(j).copied().unwrap_or(false);
        j += 1;
        if k {
            return Some(d.clone());
        }
        let base = slice16(&format!("{prefix}{}", id_of(d)), 60);
        let mut uid = base.clone();
        let mut n = 2;
        while seen.contains(&uid) {
            uid = format!("{base}~{n}");
            n += 1;
        }
        seen.insert(uid.clone());
        let mut o = obj(d);
        o.insert("uid", uid);
        Some(Value::Obj(o))
    })
}

/// Which of a chain's flat devices keep their uid (the first of each song-wide), marking them
/// seen.
pub fn keeps(devices: &[Value], seen: &mut HashSet<String>) -> Vec<bool> {
    flat_devices(devices)
        .into_iter()
        .map(|d| {
            if !is_uid(d.get("uid")) {
                return false;
            }
            let u = d
                .get("uid")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            seen.insert(u)
        })
        .collect()
}
