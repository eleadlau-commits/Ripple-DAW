//! The device commands (core/lite.js's device edits, named and argued as the JS functions are,
//! with `lane` for the track, return or master): docs/song.md "Devices".

use std::collections::HashSet;

use super::norm::*;
use super::owner::{self, chain_instrument, top_instrument, Edit, Owner};
use super::schema::Reg;
use super::*;
use crate::js::{clamp, round, truthy};
use crate::json::{Obj, Value};
use crate::song::{err, Error, Root, Seg, Tx};

const COMMANDS: [&str; 33] = [
    "insertDevice",
    "addDevice",
    "deleteDevice",
    "removeDevice",
    "setDevice",
    "duplicateDevice",
    "placeDevice",
    "moveDevice",
    "groupDevices",
    "addRackChain",
    "setRackChain",
    "removeRackChain",
    "setRackSplit",
    "setDrumPad",
    "addDrumReturn",
    "setDrumReturn",
    "removeDrumReturn",
    "setChainPlugin",
    "setChainPluginState",
    "setMacro",
    "mapMacro",
    "unmapMacro",
    "setMacroMap",
    "setMacroCount",
    "moveMacro",
    "storeVariation",
    "recallVariation",
    "deleteVariation",
    "randomizeMacros",
    "setInstrumentDevice",
    "setPlugin",
    "setPluginState",
    "nameParam",
];

/// Whether `name` is one of the device commands.
pub fn is_command(name: &str) -> bool {
    COMMANDS.contains(&name) || super::inst::is_command(name)
}

fn str_arg<'a>(c: &'a Obj, k: &str) -> &'a str {
    c.get(k).and_then(Value::as_str).unwrap_or("")
}
fn num_arg(c: &Obj, k: &str) -> Option<f64> {
    c.get(k).and_then(Value::as_f64)
}
fn obj_arg(c: &Obj, k: &str) -> Obj {
    c.get(k)
        .and_then(Value::as_obj)
        .cloned()
        .unwrap_or_default()
}
fn into_arg(c: &Obj) -> Option<(String, usize)> {
    let i = c.get("into")?.as_obj()?;
    Some((
        i.get("rack")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        i.get("chain")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0) as usize,
    ))
}
fn done(o: &Owner, id: Option<&str>) -> Value {
    let mut r = Obj::new();
    r.insert("lane", o.lane);
    if let Some(id) = id {
        r.insert("id", id);
    }
    Value::Obj(r)
}
fn ids_of(list: &[Value]) -> HashSet<String> {
    all_ids(list)
}
fn merge(d: &Value, changes: &Obj) -> Value {
    let mut o = obj(d);
    for (k, v) in changes.iter() {
        o.insert(k.clone(), v.clone());
    }
    o.insert("id", d.get("id").cloned().unwrap_or_default());
    o.insert("kind", d.get("kind").cloned().unwrap_or_default());
    Value::Obj(o)
}
fn spread(a: &Value, b: &Obj) -> Value {
    let mut o = obj(a);
    for (k, v) in b.iter() {
        o.insert(k.clone(), v.clone());
    }
    Value::Obj(o)
}
fn with(a: &Value, k: &str, v: Value) -> Value {
    let mut o = obj(a);
    o.insert(k, v);
    Value::Obj(o)
}
fn is_rack(d: Option<&Value>) -> bool {
    d.is_some_and(|d| schema::RACKS.contains(&kind_of(d)))
}
use super::schema;

/// lite.js setDevice's list: one device's settings merged, anywhere in the chain.
fn set_device_list(list: &[Value], id: &str, changes: &Obj) -> Option<Vec<Value>> {
    find_device(list, id)?;
    Some(map_devices(list, &mut |d| {
        Some(if id_of(d) == id {
            merge(d, changes)
        } else {
            d.clone()
        })
    }))
}

/// lite.js copyDevice: a copy (racks with copies of what they hold), new ids throughout, no
/// uids, its macros moving the copies.
fn copy_device(d: &Value, list: &[Value]) -> Value {
    let mut taken = all_ids(list);
    let mut map: Vec<(String, String)> = Vec::new();
    fn walk(x: &Value, taken: &mut HashSet<String>, map: &mut Vec<(String, String)>) -> Value {
        let k = if kind_of(x) == "plugin" {
            "plug"
        } else {
            kind_of(x)
        };
        let id = fresh_id(taken, k);
        taken.insert(id.clone());
        map.push((id_of(x).to_string(), id.clone()));
        let me = with(x, "id", s(&id));
        if !schema::RACKS.contains(&kind_of(x)) {
            return me;
        }
        let subs: Vec<Value> = sub_chains(x)
            .into_iter()
            .map(|c| {
                let cid = fresh_id(taken, "chain");
                taken.insert(cid.clone());
                let devices: Vec<Value> = arr(c.get("devices"))
                    .iter()
                    .map(|y| walk(y, taken, map))
                    .collect();
                let mut c2 = obj(c);
                c2.insert("id", cid);
                c2.insert("devices", Value::Arr(devices));
                Value::Obj(c2)
            })
            .collect();
        with_sub_chains(&me, subs)
    }
    let out = walk(d, &mut taken, &mut map);
    let out = map_devices(&[out], &mut |x| {
        let mut o = obj(x);
        o.remove("uid");
        Some(Value::Obj(o))
    });
    map_devices(&out, &mut |x| {
        if !schema::RACKS.contains(&kind_of(x)) || !truthy(x.get("macros")) {
            return Some(x.clone());
        }
        let macros: Vec<Value> = arr(x.get("macros"))
            .iter()
            .map(|m| {
                let maps: Vec<Value> = arr(m.get("maps"))
                    .iter()
                    .map(|p| {
                        let dev = p.get("device").and_then(Value::as_str).unwrap_or("");
                        match map.iter().find(|e| e.0 == dev) {
                            Some(e) if !e.1.is_empty() => with(p, "device", s(&e.1)),
                            _ => p.clone(),
                        }
                    })
                    .collect();
                with(m, "maps", Value::Arr(maps))
            })
            .collect();
        Some(with(x, "macros", Value::Arr(macros)))
    })
    .into_iter()
    .next()
    .unwrap_or_default()
}

pub(super) struct Ctx<'a> {
    pub(super) reg: &'a Reg,
    pub(super) now: f64,
}

impl Ctx<'_> {
    fn write(&self, tx: &mut Tx, o: &Owner, e: Edit) -> Result<(), Error> {
        owner::write(tx, self.reg, o, e, self.now)
    }
    pub(super) fn devices(&self, tx: &mut Tx, o: &Owner, devices: Vec<Value>) -> Result<(), Error> {
        self.write(
            tx,
            o,
            Edit {
                devices: Some(devices),
                ..Edit::default()
            },
        )
    }
    /// setDevice; Null when there is no such device.
    pub(super) fn set_device(
        &self,
        tx: &mut Tx,
        o: &Owner,
        id: &str,
        changes: &Obj,
    ) -> Result<Value, Error> {
        match set_device_list(&o.devices, id, changes) {
            Some(l) => {
                self.devices(tx, o, l)?;
                Ok(done(o, None))
            }
            None => Ok(Value::Null),
        }
    }
    fn rack<'o>(&self, o: &'o Owner, id: &str) -> Option<&'o Value> {
        find_device(&o.devices, id).filter(|r| is_rack(Some(r)))
    }

    /// lite.js insertDevice.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn insert(
        &self,
        tx: &mut Tx,
        o: &Owner,
        kind: &str,
        index: Option<f64>,
        into: Option<(String, usize)>,
        settings: Option<&Value>,
        want: Option<&str>,
    ) -> Result<Value, Error> {
        let sch = self.reg.s();
        if !sch.known(kind) || kind == "plugin" {
            return Ok(Value::Null);
        }
        let host = into
            .as_ref()
            .and_then(|(r, _)| find_device(&o.devices, r))
            .cloned();
        if into.is_some() && !is_rack(host.as_ref()) {
            return Ok(Value::Null);
        }
        let hk = host.as_ref().map(|h| kind_of(h).to_string());
        let role = sch.role(kind);
        let refused = match hk.as_deref() {
            Some("midiRack") => role != "midi",
            Some(h) => {
                role == "midi" || sch.is_chain_rack(kind) || (sch.is_plain(kind) && h == "rack")
            }
            None => false,
        };
        if refused
            || (hk.is_none()
                && (sch.is_midi_side(kind) || sch.is_instrument(kind))
                && !o.inst_track())
            || (hk.is_none() && kind == "drumSampler")
            || (hk.as_deref() == Some("instrumentRack") && kind == "drumSampler")
            || flat_devices(&o.devices).len() >= DEVICE_SLOTS
        {
            return Ok(Value::Null);
        }
        let settings: Option<Value> = settings.filter(|v| !v.is_null()).map(|v| {
            let mut o = obj(v);
            o.remove("uid");
            Value::Obj(o)
        });
        let used = ids_of(&o.devices);
        let id = match want {
            Some(w) if !used.contains(w) && w.split('-').next() == Some(kind) => w.to_string(),
            _ => fresh_id(&used, kind),
        };
        let wet = o.ret();
        let mut with_id = o.devices.clone();
        with_id.push({
            let mut x = Obj::new();
            x.insert("id", id.as_str());
            x.insert("kind", "plugin");
            Value::Obj(x)
        });
        let base = if sch.is_rack(kind) {
            let st = settings.clone().unwrap_or(Value::Obj(Obj::new()));
            let fresh = if truthy(at(Some(&st), "chains")) {
                let fix = |v: Option<&Value>| -> Value {
                    Value::Arr(
                        arr(v)
                            .iter()
                            .map(|c| with(c, "devices", Value::Arr(arr(c.get("devices")).to_vec())))
                            .collect(),
                    )
                };
                let mut x = obj(&st);
                x.insert("id", id.as_str());
                x.insert("kind", kind);
                x.insert("chains", fix(st.get("chains")));
                x.insert("returns", fix(st.get("returns")));
                Some(copy_device(&Value::Obj(x), &with_id))
            } else {
                None
            };
            let first = match kind {
                "instrumentRack" => {
                    let mut syn = Obj::new();
                    syn.insert("id", fresh_id(&all_ids(&with_id), "synth"));
                    syn.insert("kind", "synth");
                    syn.insert("on", true);
                    for (k, v) in self
                        .reg
                        .instrument("synth", None)?
                        .as_obj()
                        .cloned()
                        .unwrap_or_default()
                        .iter()
                    {
                        syn.insert(k.clone(), v.clone());
                    }
                    let mut c = Obj::new();
                    c.insert("name", "Chain 1");
                    c.insert("devices", Value::Arr(vec![Value::Obj(syn)]));
                    vec![Value::Obj(c)]
                }
                "drumRack" => Vec::new(),
                _ => {
                    let mut c = Obj::new();
                    c.insert("name", "Chain 1");
                    vec![Value::Obj(c)]
                }
            };
            let mut b = obj(&st);
            b.insert("id", id.as_str());
            b.insert("kind", kind);
            b.insert("on", true);
            b.insert(
                "chains",
                fresh
                    .as_ref()
                    .and_then(|f| f.get("chains").cloned())
                    .unwrap_or(Value::Arr(first)),
            );
            b.insert(
                "returns",
                fresh
                    .as_ref()
                    .and_then(|f| f.get("returns").cloned())
                    .unwrap_or(Value::Arr(Vec::new())),
            );
            match fresh
                .as_ref()
                .and_then(|f| f.get("macros"))
                .filter(|m| !m.is_null())
                .or_else(|| st.get("macros"))
            {
                Some(m) => {
                    b.insert("macros", m.clone());
                }
                None => {
                    b.remove("macros");
                }
            }
            Value::Obj(b)
        } else {
            let mut b = self.reg.settings(kind, settings.as_ref(), wet)?;
            if let Some(Value::Obj(st)) = &settings {
                for (k, v) in st.iter() {
                    b.insert(k.clone(), v.clone());
                }
            }
            b.insert("id", id.as_str());
            b.insert("kind", kind);
            b.insert("on", true);
            if sch.keyed(kind) && !o.ret() && !o.master() {
                b.insert(
                    "sidechain",
                    sidechain_of(at(settings.as_ref(), "sidechain")),
                );
            }
            Value::Obj(b)
        };
        let mut n = Norm::new(self.reg, wet);
        n.ids = ids_of(&o.devices);
        let Some(d) = n.device(&base, 0)? else {
            return Ok(Value::Null);
        };
        let devices = if hk.is_none() && sch.is_instrument(kind) {
            match top_instrument(self.reg, &o.devices).map(id_of) {
                Some(top) => o
                    .devices
                    .iter()
                    .map(|x| {
                        if id_of(x) == top {
                            d.clone()
                        } else {
                            x.clone()
                        }
                    })
                    .collect(),
                None => {
                    let mut l: Vec<Value> = o
                        .devices
                        .iter()
                        .filter(|x| sch.is_midi_side(kind_of(x)))
                        .cloned()
                        .collect();
                    l.push(d.clone());
                    l.extend(
                        o.devices
                            .iter()
                            .filter(|x| !sch.is_midi_side(kind_of(x)))
                            .cloned(),
                    );
                    l
                }
            }
        } else {
            let (rack, chain) = match &into {
                Some((r, c)) => (Some(r.as_str()), *c),
                None => (None, 0),
            };
            let into_some = into.is_some();
            with_list(&o.devices, rack, chain, |l| {
                if sch.is_plain(kind) {
                    let mut out = vec![d.clone()];
                    out.extend(l.iter().filter(|x| !sch.is_plain(kind_of(x))).cloned());
                    return out;
                }
                let midi_end = l
                    .iter()
                    .filter(|x| sch.is_midi_side(kind_of(x)) || sch.is_instrument(kind_of(x)))
                    .count();
                let inst_end = l.iter().filter(|x| sch.is_plain(kind_of(x))).count();
                let (lo, hi) = if sch.is_midi_side(kind) {
                    (0, l.iter().filter(|x| sch.is_midi_side(kind_of(x))).count())
                } else {
                    (if into_some { inst_end } else { midi_end }, l.len())
                };
                let at = clamp(index.unwrap_or(hi as f64), lo as f64, hi as f64);
                let at = if at.is_nan() { lo } else { at as usize };
                let mut out = l.to_vec();
                out.insert(at.min(out.len()), d.clone());
                out
            })
        };
        self.devices(tx, o, devices)?;
        Ok(done(o, Some(&id)))
    }

    /// lite.js deleteDevice.
    fn delete(&self, tx: &mut Tx, o: &Owner, id: &str) -> Result<Value, Error> {
        let Some(d) = find_device(&o.devices, id) else {
            return Ok(Value::Null);
        };
        if kind_of(d) == "plugin" {
            return Ok(Value::Null);
        }
        if !o.ret() && !o.master() && top_instrument(self.reg, &o.devices).map(id_of) == Some(id) {
            return Ok(Value::Null);
        }
        let mut gone: HashSet<String> = HashSet::from([id.to_string()]);
        if is_rack(Some(d)) {
            let inner: Vec<Value> = sub_chains(d)
                .into_iter()
                .flat_map(|c| arr(c.get("devices")).to_vec())
                .collect();
            for x in flat_devices(&inner) {
                gone.insert(id_of(x).to_string());
            }
        }
        let devices = map_devices(&o.devices, &mut |x| {
            if gone.contains(id_of(x)) {
                return None;
            }
            if !is_rack(Some(x)) {
                return Some(x.clone());
            }
            Some(with(
                x,
                "macros",
                Value::Arr(
                    arr(x.get("macros"))
                        .iter()
                        .map(|m| keep_maps(m, &gone))
                        .collect(),
                ),
            ))
        });
        let automation = if o.ret() || o.master() {
            None
        } else {
            let mut a = Obj::new();
            for (k, v) in o.automation.iter() {
                if !dev_id(k).is_some_and(|i| gone.contains(i)) {
                    a.insert(k.clone(), v.clone());
                }
            }
            Some(a)
        };
        self.write(
            tx,
            o,
            Edit {
                devices: Some(devices),
                automation,
                ..Edit::default()
            },
        )?;
        Ok(done(o, None))
    }

    /// lite.js duplicateDevice.
    fn duplicate(&self, tx: &mut Tx, o: &Owner, id: &str) -> Result<Value, Error> {
        let Some(at) = place_of(&o.devices, id) else {
            return Ok(Value::Null);
        };
        let list = list_at(&o.devices, at.rack.as_deref(), at.chain).unwrap_or(&[]);
        let d = list[at.index].clone();
        if kind_of(&d) == "plugin"
            || flat_devices(&o.devices).len() + flat_devices(std::slice::from_ref(&d)).len()
                > DEVICE_SLOTS
        {
            return Ok(Value::Null);
        }
        let copy = copy_device(&d, &o.devices);
        let cid = id_of(&copy).to_string();
        let devices = with_list(&o.devices, at.rack.as_deref(), at.chain, |l| {
            let mut out = l.to_vec();
            out.insert((at.index + 1).min(out.len()), copy.clone());
            out
        });
        self.devices(tx, o, devices)?;
        Ok(done(o, Some(&cid)))
    }

    /// lite.js placeDevice.
    fn place(
        &self,
        tx: &mut Tx,
        o: &Owner,
        id: &str,
        index: Option<f64>,
        into: Option<(String, usize)>,
    ) -> Result<Value, Error> {
        let sch = self.reg.s();
        let Some(at) = place_of(&o.devices, id) else {
            return Ok(Value::Null);
        };
        let d = list_at(&o.devices, at.rack.as_deref(), at.chain).unwrap_or(&[])[at.index].clone();
        let dk = kind_of(&d).to_string();
        let host = into
            .as_ref()
            .and_then(|(r, _)| find_device(&o.devices, r))
            .cloned();
        if let Some((r, _)) = &into {
            if host.is_none()
                || id_of(&d) == r
                || (sch.is_rack(&dk) && find_device(std::slice::from_ref(&d), r).is_some())
            {
                return Ok(Value::Null);
            }
        }
        let hk = host.as_ref().map(|h| kind_of(h).to_string());
        let refused = match hk.as_deref() {
            Some("midiRack") => !sch.is_midi(&dk),
            Some(h) => {
                sch.is_midi_side(&dk)
                    || sch.is_chain_rack(&dk)
                    || (dk == "plugin" && h == "rack")
                    || (sch.is_plain(&dk) && h == "rack")
            }
            None => false,
        };
        if refused
            || (into.is_none() && at.rack.is_some() && (sch.is_midi(&dk) || sch.is_plain(&dk)))
        {
            return Ok(Value::Null);
        }
        if into.is_some() && top_instrument(self.reg, &o.devices).map(id_of) == Some(id) {
            return Ok(Value::Null);
        }
        let mut index = index;
        if sch.is_plain(&dk) {
            if let (Some((_, c)), Some(h)) = (&into, &host) {
                let subs = sub_chains(h);
                let Some(target) = subs.get(*c) else {
                    return Ok(Value::Null);
                };
                if chain_instrument(self.reg, target).is_some_and(|x| id_of(x) != id) {
                    return Ok(Value::Null);
                }
                index = Some(0.0);
            }
        }
        let devices = with_list(&o.devices, at.rack.as_deref(), at.chain, |l| {
            l.iter().filter(|x| id_of(x) != id).cloned().collect()
        });
        let (rack, chain) = match &into {
            Some((r, c)) => (Some(r.clone()), *c),
            None => (None, 0),
        };
        let same = at.rack == rack && at.chain == chain;
        let devices = with_list(&devices, rack.as_deref(), chain, |l| {
            let i = clamp(index.unwrap_or(l.len() as f64), 0.0, l.len() as f64);
            let i = if i.is_nan() { 0 } else { i as usize };
            let mut out = l.to_vec();
            out.insert(i, d.clone());
            out
        });
        if same && index == Some(at.index as f64) {
            return Ok(done(o, None));
        }
        self.devices(tx, o, devices)?;
        Ok(done(o, None))
    }

    /// lite.js groupDevices.
    fn group(&self, tx: &mut Tx, o: &Owner, ids: &[String]) -> Result<Value, Error> {
        let sch = self.reg.s();
        let picked: Vec<&Value> = o
            .devices
            .iter()
            .filter(|d| {
                ids.iter().any(|i| i == id_of(d))
                    && !sch.is_midi(kind_of(d))
                    && kind_of(d) != "plugin"
            })
            .collect();
        if picked.is_empty() || flat_devices(&o.devices).len() >= DEVICE_SLOTS {
            return Ok(Value::Null);
        }
        let used = ids_of(&o.devices);
        let id = fresh_id(&used, "rack");
        let cid = fresh_id(&used, "chain");
        let mut chain = Obj::new();
        chain.insert("id", cid.as_str());
        chain.insert("name", "Chain 1");
        chain.insert(
            "devices",
            Value::Arr(picked.iter().map(|d| (*d).clone()).collect()),
        );
        let mut r = Obj::new();
        r.insert("id", id.as_str());
        r.insert("kind", "rack");
        r.insert("on", true);
        r.insert("chains", Value::Arr(vec![Value::Obj(chain)]));
        let mut n = Norm::new(self.reg, o.ret());
        let Some(rack) = n.device(&Value::Obj(r), 0)? else {
            return Ok(Value::Null);
        };
        let first = o
            .devices
            .iter()
            .position(|d| std::ptr::eq(d, picked[0]))
            .unwrap_or(0);
        let devices: Vec<Value> = o
            .devices
            .iter()
            .enumerate()
            .flat_map(|(i, d)| {
                if i == first {
                    vec![rack.clone()]
                } else if picked.iter().any(|p| std::ptr::eq(*p, d)) {
                    vec![]
                } else {
                    vec![d.clone()]
                }
            })
            .collect();
        self.devices(tx, o, devices)?;
        Ok(done(o, Some(&id)))
    }

    fn chains_of(r: &Value) -> Vec<Value> {
        arr(r.get("chains")).to_vec()
    }

    /// lite.js addRackChain.
    fn add_chain(&self, tx: &mut Tx, o: &Owner, rack: &str, chain: &Obj) -> Result<Value, Error> {
        let Some(r) = self.rack(o, rack) else {
            return Ok(Value::Null);
        };
        let most = match kind_of(r) {
            "rack" => RACK_CHAINS,
            "instrumentRack" => INST_CHAINS,
            "midiRack" => MIDI_CHAINS,
            _ => DRUM_CHAINS,
        };
        let mut chains = Self::chains_of(r);
        if chains.len() >= most {
            return Ok(Value::Null);
        }
        let n = chains.len() + 1;
        let used = ids_of(&o.devices);
        let mut cid = format!("chain{n}");
        let mut k = n + 1;
        while used.contains(&cid) {
            cid = format!("chain{k}");
            k += 1;
        }
        let mut c = Obj::new();
        c.insert("name", format!("Chain {n}"));
        for (a, b) in chain.iter() {
            c.insert(a.clone(), b.clone());
        }
        c.insert("id", cid);
        chains.push(Value::Obj(c));
        let mut ch = Obj::new();
        ch.insert("chains", Value::Arr(chains));
        self.set_device(tx, o, rack, &ch)
    }

    fn drum_sampler_of(&self, x: &Value) -> Result<Obj, Error> {
        let mut p = self.reg.pad(Some(x))?;
        p.remove("choke");
        Ok(p)
    }

    /// lite.js setDrumPad.
    fn drum_pad(
        &self,
        tx: &mut Tx,
        o: &Owner,
        rack: &str,
        note: Option<f64>,
        changes: &Obj,
    ) -> Result<Value, Error> {
        let Some(r) = find_device(&o.devices, rack).filter(|r| kind_of(r) == "drumRack") else {
            return Ok(Value::Null);
        };
        let Some(note) = note.filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n <= 127.0) else {
            return Ok(Value::Null);
        };
        let chains = Self::chains_of(r);
        let at = chains
            .iter()
            .position(|c| c.get("note") == Some(&Value::Num(note)));
        let mut used = ids_of(&o.devices);
        let mut fresh = |kind: &str| {
            let id = fresh_id(&used, kind);
            used.insert(id.clone());
            id
        };
        let ch = Value::Obj(changes.clone());
        let new_sampler = |id: String, me: &Self| -> Result<Value, Error> {
            let mut s0 = Obj::new();
            s0.insert("id", id);
            s0.insert("kind", "drumSampler");
            s0.insert("on", true);
            for (k, v) in me.drum_sampler_of(&ch)?.iter() {
                s0.insert(k.clone(), v.clone());
            }
            Ok(Value::Obj(s0))
        };
        let chains = match at {
            None => {
                if chains.len() >= DRUM_CHAINS {
                    return Ok(Value::Null);
                }
                let pid = fresh("pad");
                let sid = fresh("drumSampler");
                let mut c = Obj::new();
                c.insert("id", pid);
                c.insert(
                    "name",
                    if truthy(changes.get("name")) {
                        changes.get("name").cloned().unwrap_or_default()
                    } else {
                        s(&note_name(note))
                    },
                );
                c.insert("note", note);
                c.insert("devices", Value::Arr(vec![new_sampler(sid, self)?]));
                let mut out = chains;
                out.push(Value::Obj(c));
                out
            }
            Some(at) => {
                let c = &chains[at];
                let inst = chain_instrument(self.reg, c).cloned();
                let ds = inst.as_ref().is_some_and(|i| kind_of(i) == "drumSampler");
                let sampler = if ds {
                    let inst = inst.clone().unwrap_or_default();
                    let mut x = obj(&inst);
                    for (k, v) in changes.iter() {
                        x.insert(k.clone(), v.clone());
                    }
                    let mut amp = obj(inst.get("amp").unwrap_or(&Value::Null));
                    for (k, v) in obj(changes.get("amp").unwrap_or(&Value::Null)).iter() {
                        amp.insert(k.clone(), v.clone());
                    }
                    x.insert("amp", Value::Obj(amp));
                    spread(&inst, &self.drum_sampler_of(&Value::Obj(x))?)
                } else {
                    let sid = fresh("drumSampler");
                    new_sampler(sid, self)?
                };
                let sch = self.reg.s();
                chains
                    .iter()
                    .enumerate()
                    .map(|(i, x)| {
                        if i != at {
                            return x.clone();
                        }
                        let mut y = obj(x);
                        if truthy(changes.get("name")) && ds {
                            y.insert("name", changes.get("name").cloned().unwrap_or_default());
                        }
                        let mut devs = vec![sampler.clone()];
                        devs.extend(
                            arr(x.get("devices"))
                                .iter()
                                .filter(|d| !sch.is_plain(kind_of(d)))
                                .cloned(),
                        );
                        y.insert("devices", Value::Arr(devs));
                        Value::Obj(y)
                    })
                    .collect()
            }
        };
        let mut c = Obj::new();
        c.insert("chains", Value::Arr(chains));
        self.set_device(tx, o, rack, &c)
    }

    /// lite.js setRackSplit.
    fn split(
        &self,
        tx: &mut Tx,
        o: &Owner,
        rack: &str,
        split: Option<&Value>,
    ) -> Result<Value, Error> {
        let Some(r) = find_device(&o.devices, rack).filter(|r| kind_of(r) == "rack") else {
            return Ok(Value::Null);
        };
        let next = if truthy(split) {
            let mut x = obj(r.get("split").unwrap_or(&Value::Null));
            for (k, v) in obj(split.unwrap_or(&Value::Null)).iter() {
                x.insert(k.clone(), v.clone());
            }
            self.reg.split(Some(&Value::Obj(x)))?
        } else {
            Value::Null
        };
        let names = self.reg.split_names(&next)?;
        let mut chains = Vec::new();
        for (i, c) in Self::chains_of(r).into_iter().enumerate() {
            let name = c
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let auto = is_chain_n(&name) || self.reg.split_name(&name)?;
            chains.push(match names.get(i) {
                Some(n) if !n.is_empty() && auto => with(&c, "name", s(n)),
                _ => c,
            });
        }
        let mut used = ids_of(&o.devices);
        #[allow(clippy::needless_range_loop)]
        for i in chains.len()..names.len() {
            let mut cid = format!("chain{}", i + 1);
            let mut k = i + 2;
            while used.contains(&cid) {
                cid = format!("chain{k}");
                k += 1;
            }
            used.insert(cid.clone());
            let mut c = Obj::new();
            c.insert("id", cid);
            c.insert("name", names[i].as_str());
            c.insert("volume", 1.0);
            c.insert("pan", 0.0);
            c.insert("mute", false);
            c.insert("solo", false);
            c.insert("devices", Value::Arr(Vec::new()));
            chains.push(Value::Obj(c));
        }
        let mut ch = Obj::new();
        ch.insert("split", next);
        ch.insert("chains", Value::Arr(chains));
        self.set_device(tx, o, rack, &ch)
    }

    /// lite.js mapMacro.
    #[allow(clippy::too_many_arguments)]
    fn map_macro(
        &self,
        tx: &mut Tx,
        o: &Owner,
        rack: &str,
        m: usize,
        device: &str,
        field: &str,
        range: Option<&Value>,
    ) -> Result<Value, Error> {
        let r = find_device(&o.devices, rack);
        let rk = is_rack(r);
        let inside: Vec<Value> = if rk {
            sub_chains(r.unwrap_or(&Value::Null))
                .into_iter()
                .flat_map(|c| arr(c.get("devices")).to_vec())
                .collect()
        } else {
            Vec::new()
        };
        let is_param = field
            .strip_prefix("param:")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()));
        let plug = is_param
            && (all_plugins(&inside).iter().any(|x| id_of(x) == device)
                || all_plugins(&o.devices).iter().any(|x| id_of(x) == device));
        let own = if rk && device == rack {
            macro_index_of(field)
        } else {
            None
        };
        let p = if plug || own.is_some() {
            Some((0.0, 1.0))
        } else if rk {
            find_device(&inside, device)
                .and_then(|t| self.reg.s().param(kind_of(t), field))
                .map(|p| (p.0, p.1))
        } else {
            None
        };
        let Some(p) = p else { return Ok(Value::Null) };
        let Some(r) = r.filter(|_| rk) else {
            return Ok(Value::Null);
        };
        let macros = arr(r.get("macros"));
        if m >= macros.len() || own == Some(m) || own.is_some_and(|k| k >= macros.len()) {
            return Ok(Value::Null);
        }
        let not_this =
            |x: &Value| !(x.get("device") == Some(&s(device)) && x.get("field") == Some(&s(field)));
        let mut maps: Vec<Value> = arr(macros[m].get("maps"))
            .iter()
            .filter(|x| not_this(x))
            .cloned()
            .collect();
        let mut nm = Obj::new();
        nm.insert("device", device);
        nm.insert("field", field);
        let pick = |k: &str, d: f64| match at(range, k) {
            Some(v) if !v.is_null() => v.clone(),
            _ => Value::Num(d),
        };
        nm.insert("min", pick("min", p.0));
        nm.insert("max", pick("max", p.1));
        maps.push(Value::Obj(nm));
        let list: Vec<Value> = macros
            .iter()
            .enumerate()
            .map(|(i, x)| {
                if i == m {
                    with(x, "maps", Value::Arr(maps.clone()))
                } else {
                    with(
                        x,
                        "maps",
                        Value::Arr(
                            arr(x.get("maps"))
                                .iter()
                                .filter(|y| not_this(y))
                                .cloned()
                                .collect(),
                        ),
                    )
                }
            })
            .collect();
        let mut c = Obj::new();
        c.insert("macros", Value::Arr(list));
        self.set_device(tx, o, rack, &c)
    }

    /// One macro changed (setMacro).
    fn set_macro(
        &self,
        tx: &mut Tx,
        o: &Owner,
        rack: &str,
        m: usize,
        changes: &Obj,
    ) -> Result<Value, Error> {
        let Some(r) = self.rack(o, rack) else {
            return Ok(Value::Null);
        };
        let macros = arr(r.get("macros"));
        if m >= macros.len() {
            return Ok(Value::Null);
        }
        let list: Vec<Value> = macros
            .iter()
            .enumerate()
            .map(|(i, x)| {
                if i == m {
                    spread(x, changes)
                } else {
                    x.clone()
                }
            })
            .collect();
        let mut c = Obj::new();
        c.insert("macros", Value::Arr(list));
        self.set_device(tx, o, rack, &c)
    }

    /// lite.js moveMacro.
    fn move_macro(
        &self,
        tx: &mut Tx,
        o: &Owner,
        rack: &str,
        from: usize,
        to: usize,
    ) -> Result<Value, Error> {
        let Some(r) = self.rack(o, rack).cloned() else {
            return Ok(Value::Null);
        };
        let macros = arr(r.get("macros")).to_vec();
        if from == to || from >= macros.len() || to >= macros.len() {
            return Ok(Value::Null);
        }
        let mut order: Vec<usize> = (0..macros.len()).collect();
        let x = order.remove(from);
        order.insert(to, x);
        let mut where_ = vec![0usize; macros.len()];
        for (now, old) in order.iter().enumerate() {
            where_[*old] = now;
        }
        let field = |f: &str| -> String {
            match macro_index_of(f) {
                Some(k) => format!("macro{}", where_.get(k).copied().unwrap_or(k)),
                None => f.to_string(),
            }
        };
        let key = |k: &str| -> String {
            if let Some((id, f)) = dev_parts(k) {
                if id == rack {
                    return format!("dev:{rack}:{}", field(f));
                }
            }
            k.to_string()
        };
        let rekey = |v: &Value| -> Value {
            match v {
                Value::Obj(m) => Value::Obj(m.iter().map(|(k, v)| (key(k), v.clone())).collect()),
                v => v.clone(),
            }
        };
        let new_macros: Vec<Value> = order
            .iter()
            .map(|&old| {
                let m = &macros[old];
                let maps: Vec<Value> = arr(m.get("maps"))
                    .iter()
                    .map(|p| {
                        if p.get("device") == Some(&s(rack)) {
                            with(
                                p,
                                "field",
                                s(&field(p.get("field").and_then(Value::as_str).unwrap_or(""))),
                            )
                        } else {
                            p.clone()
                        }
                    })
                    .collect();
                with(m, "maps", Value::Arr(maps))
            })
            .collect();
        let mut changes = Obj::new();
        changes.insert("macros", Value::Arr(new_macros));
        if truthy(r.get("variations")) {
            let vars: Vec<Value> = arr(r.get("variations"))
                .iter()
                .map(|v| {
                    let vals = arr(v.get("values"));
                    let values: Vec<Value> = order
                        .iter()
                        .map(|&old| match vals.get(old) {
                            Some(x) if !x.is_null() => x.clone(),
                            _ => macros[old].get("value").cloned().unwrap_or_default(),
                        })
                        .collect();
                    with(v, "values", Value::Arr(values))
                })
                .collect();
            changes.insert("variations", Value::Arr(vars));
        }
        let devices = map_devices(&o.devices, &mut |d| {
            Some(if id_of(d) == rack {
                merge(d, &changes)
            } else {
                d.clone()
            })
        });
        let automation =
            (!o.ret() && !o.master()).then(|| match rekey(&Value::Obj(o.automation.clone())) {
                Value::Obj(a) => a,
                _ => Obj::new(),
            });
        self.write(
            tx,
            o,
            Edit {
                devices: Some(devices),
                automation,
                ..Edit::default()
            },
        )?;
        // What names the macros by number elsewhere: clip envelopes, Session slots', MIDI
        // mappings.
        let lane = o.lane;
        let track = matches!(o.who, owner::Who::Track(_));
        if let Some(Value::Arr(midi)) = tx.room().get("midi").cloned() {
            if track {
                for (i, c) in midi.iter().enumerate() {
                    if c.get("lane") == Some(&Value::Num(lane)) && truthy(c.get("envelopes")) {
                        let e = rekey(c.get("envelopes").unwrap_or(&Value::Null));
                        tx.put(Root::Room, &["midi".into(), Seg::Idx(i)], "envelopes", e)?;
                    }
                }
                tx.touch(self.now)?;
            }
        }
        let lk = crate::json::num_to_string(lane);
        if let Some(Value::Obj(row)) = at(at(tx.room().get("session"), "slots"), &lk)
            .cloned()
            .as_ref()
        {
            for (id, x) in row.iter() {
                if truthy(x.get("envelopes")) {
                    let e = rekey(x.get("envelopes").unwrap_or(&Value::Null));
                    tx.put(
                        Root::Room,
                        &[
                            "session".into(),
                            "slots".into(),
                            Seg::Key(lk.clone()),
                            Seg::Key(id.clone()),
                        ],
                        "envelopes",
                        e,
                    )?;
                }
            }
            tx.touch(self.now)?;
        }
        if let Some(Value::Arr(maps)) = tx.room().get("midiMap").cloned() {
            let pre = format!("track:{lk}:");
            for (i, m) in maps.iter().enumerate() {
                if let Some(t) = m.get("target").and_then(Value::as_str) {
                    if let Some(rest) = t.strip_prefix(&pre) {
                        tx.put(
                            Root::Room,
                            &["midiMap".into(), Seg::Idx(i)],
                            "target",
                            Value::Str(format!("{pre}{}", key(rest))),
                        )?;
                    }
                }
            }
            tx.touch(self.now)?;
        }
        Ok(done(o, None))
    }

    /// lite.js setInstrumentDevice.
    fn instrument_device(
        &self,
        tx: &mut Tx,
        o: &Owner,
        id: &str,
        changes: &Obj,
    ) -> Result<Value, Error> {
        let Some(d) = find_device(&o.devices, id).cloned() else {
            return Ok(Value::Null);
        };
        let kind = kind_of(&d).to_string();
        if !self.reg.s().is_plain(&kind) {
            return Ok(Value::Null);
        }
        let mut next = d.clone();
        if kind == "synth" && truthy(changes.get("instrument")) {
            let now = self.reg.instrument("synth", Some(&d))?;
            let merged = spread(
                &now,
                &obj(changes.get("instrument").unwrap_or(&Value::Null)),
            );
            next = spread(&d, &obj(&self.reg.instrument("synth", Some(&merged))?));
        }
        if let Some(inst) = self.reg.s().instrument(&kind).cloned() {
            if kind != "synth" && truthy(changes.get(&inst.field)) {
                let now = self.reg.instrument(&kind, Some(&d))?;
                let ch = obj(changes.get(&inst.field).unwrap_or(&Value::Null));
                let mut out = spread(&now, &ch);
                for k in &inst.deep {
                    let mut x = obj(now.get(k).unwrap_or(&Value::Null));
                    for (a, b) in obj(ch.get(k).unwrap_or(&Value::Null)).iter() {
                        x.insert(a.clone(), b.clone());
                    }
                    out = with(&out, k, Value::Obj(x));
                }
                next = spread(&d, &obj(&self.reg.instrument(&kind, Some(&out))?));
            }
        }
        if kind == "drumSampler" && truthy(changes.get("pad")) {
            let now = Value::Obj(self.drum_sampler_of(&d)?);
            let pad = obj(changes.get("pad").unwrap_or(&Value::Null));
            let mut x = spread(&now, &pad);
            let mut amp = obj(now.get("amp").unwrap_or(&Value::Null));
            for (k, v) in obj(pad.get("amp").unwrap_or(&Value::Null)).iter() {
                amp.insert(k.clone(), v.clone());
            }
            x = with(&x, "amp", Value::Obj(amp));
            next = spread(&d, &self.drum_sampler_of(&x)?);
        }
        self.set_device(tx, o, id, &obj(&next))
    }

    /// lite.js setPlugin.
    pub(super) fn set_plugin(
        &self,
        tx: &mut Tx,
        o: &Owner,
        slot: f64,
        plugin: Option<&Value>,
    ) -> Result<Value, Error> {
        if o.master() {
            return Ok(Value::Null);
        }
        let rest: Vec<Value> = o
            .plugins
            .iter()
            .filter(|p| p.get("slot") != Some(&Value::Num(slot)))
            .cloned()
            .collect();
        let was = o
            .plugins
            .iter()
            .find(|p| p.get("slot") == Some(&Value::Num(slot)));
        let next = match plugin.filter(|p| truthy(Some(p))) {
            Some(p) => plugin_of(Some(&with(p, "slot", Value::Num(slot)))),
            None => None,
        };
        let same = matches!((was, &next), (Some(w), Some(n)) if w.get("path") == n.get("path") && w.get("cid") == n.get("cid"));
        let automation = if same {
            o.automation.clone()
        } else {
            o.automation
                .iter()
                .filter(|(k, _)| plug_slot(k) != Some(slot))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        let mut plugins = rest;
        if let Some(n) = next {
            plugins.push(if same {
                let w = was.cloned().unwrap_or_default();
                let mut x = obj(&n);
                x.insert("names", w.get("names").cloned().unwrap_or_default());
                x.insert("values", w.get("values").cloned().unwrap_or_default());
                Value::Obj(x)
            } else {
                n
            });
        }
        self.write(
            tx,
            o,
            Edit {
                devices: None,
                automation: Some(automation),
                plugins: Some(plugins),
            },
        )?;
        Ok(done(o, None))
    }

    fn plugins(&self, tx: &mut Tx, o: &Owner, plugins: Vec<Value>) -> Result<Value, Error> {
        if o.master() {
            return Ok(Value::Null);
        }
        self.write(
            tx,
            o,
            Edit {
                devices: None,
                automation: None,
                plugins: Some(plugins),
            },
        )?;
        Ok(done(o, None))
    }
}

fn is_chain_n(name: &str) -> bool {
    name.strip_prefix("Chain ")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}
/// lite.js macroIndexOf.
fn macro_index_of(field: &str) -> Option<usize> {
    let n = field.strip_prefix("macro")?;
    if n.is_empty() || !n.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    n.parse::<usize>().ok().filter(|k| *k < MACROS)
}
/// lite.js devOfKey: (device id, field).
fn dev_parts(k: &str) -> Option<(&str, &str)> {
    let rest = k.strip_prefix("dev:")?;
    let (id, field) = rest.split_once(':')?;
    let fb = field.as_bytes();
    let ok_field = !fb.is_empty()
        && fb.len() <= 32
        && fb[0].is_ascii_alphabetic()
        && fb
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'.');
    (is_id(Some(&s(id))) && ok_field).then_some((id, field))
}
fn dev_id(k: &str) -> Option<&str> {
    dev_parts(k).map(|p| p.0)
}
/// lite.js plugOfKey(k)?.slot.
fn plug_slot(k: &str) -> Option<f64> {
    let rest = k.strip_prefix("plug:")?;
    let (slot, id) = rest.split_once(':')?;
    let ok = (slot == "-1" || (slot.len() == 1 && slot.as_bytes()[0].is_ascii_digit()))
        && !id.is_empty()
        && id.bytes().all(|c| c.is_ascii_digit());
    ok.then(|| slot.parse::<f64>().unwrap_or(0.0))
}
fn keep_maps(m: &Value, gone: &HashSet<String>) -> Value {
    with(
        m,
        "maps",
        Value::Arr(
            arr(m.get("maps"))
                .iter()
                .filter(|p| {
                    !gone.contains(p.get("device").and_then(Value::as_str).unwrap_or("\u{0}"))
                })
                .cloned()
                .collect(),
        ),
    )
}

/// Runs a device command (`is_command(name)`).
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Value, Error> {
    let reg = Reg::get()?;
    let cx = Ctx { reg: &reg, now };
    if super::inst::is_command(name) {
        return super::inst::exec(&cx, tx, name, c);
    }
    let lane = num_arg(c, "lane").unwrap_or(f64::NAN);
    let Some(o) = owner::read(tx, &reg, lane)? else {
        return Ok(Value::Null);
    };
    let id = str_arg(c, "id");
    let rack = str_arg(c, "rack");
    let index = num_arg(c, "index");
    let idx = index
        .filter(|i| *i >= 0.0 && i.fract() == 0.0)
        .map(|i| i as usize)
        .unwrap_or(usize::MAX);
    let changes = obj_arg(c, "changes");
    let r = || {
        find_device(&o.devices, rack)
            .filter(|r| is_rack(Some(r)))
            .cloned()
    };
    let pick = || -> Option<String> {
        find_device(&o.devices, id)
            .or_else(|| o.devices.iter().find(|d| kind_of(d) == id))
            .map(|d| id_of(d).to_string())
    };
    Ok(match name {
        "insertDevice" | "addDevice" => cx.insert(
            tx,
            &o,
            str_arg(c, "kind"),
            index,
            into_arg(c),
            c.get("settings"),
            c.get("want").and_then(Value::as_str),
        )?,
        "deleteDevice" => cx.delete(tx, &o, id)?,
        "removeDevice" => match pick() {
            Some(i) => cx.delete(tx, &o, &i)?,
            None => Value::Null,
        },
        "setDevice" => cx.set_device(tx, &o, id, &changes)?,
        "duplicateDevice" => cx.duplicate(tx, &o, id)?,
        "placeDevice" => cx.place(tx, &o, id, index, into_arg(c))?,
        "moveDevice" => match pick() {
            Some(i) => cx.place(tx, &o, &i, index, None)?,
            None => Value::Null,
        },
        "groupDevices" => {
            let ids: Vec<String> = arr(c.get("ids"))
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect();
            cx.group(tx, &o, &ids)?
        }
        "addRackChain" => cx.add_chain(tx, &o, rack, &obj_arg(c, "chain"))?,
        "setRackChain" => match r() {
            Some(rv) if idx < arr(rv.get("chains")).len() => {
                let chains: Vec<Value> = arr(rv.get("chains"))
                    .iter()
                    .enumerate()
                    .map(|(i, x)| {
                        if i == idx {
                            spread(x, &changes)
                        } else {
                            x.clone()
                        }
                    })
                    .collect();
                let mut ch = Obj::new();
                ch.insert("chains", Value::Arr(chains));
                cx.set_device(tx, &o, rack, &ch)?
            }
            _ => Value::Null,
        },
        "removeRackChain" => match r() {
            Some(rv) if idx < arr(rv.get("chains")).len() => {
                let chains = arr(rv.get("chains"));
                let gone: HashSet<String> = flat_devices(arr(chains[idx].get("devices")))
                    .iter()
                    .map(|d| id_of(d).to_string())
                    .collect();
                let mut ch = Obj::new();
                ch.insert(
                    "chains",
                    Value::Arr(
                        chains
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| *i != idx)
                            .map(|(_, x)| x.clone())
                            .collect(),
                    ),
                );
                ch.insert(
                    "macros",
                    Value::Arr(
                        arr(rv.get("macros"))
                            .iter()
                            .map(|m| keep_maps(m, &gone))
                            .collect(),
                    ),
                );
                cx.set_device(tx, &o, rack, &ch)?
            }
            _ => Value::Null,
        },
        "setRackSplit" => cx.split(tx, &o, rack, c.get("split"))?,
        "setDrumPad" => cx.drum_pad(tx, &o, rack, num_arg(c, "note"), &changes)?,
        "addDrumReturn" => match r().filter(|x| kind_of(x) == "drumRack") {
            Some(rv) if arr(rv.get("returns")).len() < DRUM_RETURNS => {
                let mut rets = arr(rv.get("returns")).to_vec();
                let used = ids_of(&o.devices);
                let mut rid = format!("return{}", rets.len() + 1);
                let mut n = rets.len() + 2;
                while used.contains(&rid) {
                    rid = format!("return{n}");
                    n += 1;
                }
                let key = reg
                    .s()
                    .return_keys
                    .get(rets.len())
                    .cloned()
                    .unwrap_or_default();
                let mut x = Obj::new();
                x.insert("id", rid);
                x.insert("name", format!("Return {key}"));
                x.insert("devices", Value::Arr(Vec::new()));
                rets.push(Value::Obj(x));
                let mut ch = Obj::new();
                ch.insert("returns", Value::Arr(rets));
                cx.set_device(tx, &o, rack, &ch)?
            }
            _ => Value::Null,
        },
        "setDrumReturn" => match r().filter(|x| kind_of(x) == "drumRack") {
            Some(rv) if idx < arr(rv.get("returns")).len() => {
                let rets: Vec<Value> = arr(rv.get("returns"))
                    .iter()
                    .enumerate()
                    .map(|(i, x)| {
                        if i == idx {
                            spread(x, &changes)
                        } else {
                            x.clone()
                        }
                    })
                    .collect();
                let mut ch = Obj::new();
                ch.insert("returns", Value::Arr(rets));
                cx.set_device(tx, &o, rack, &ch)?
            }
            _ => Value::Null,
        },
        "removeDrumReturn" => match r().filter(|x| kind_of(x) == "drumRack") {
            Some(rv) if idx < arr(rv.get("returns")).len() => {
                let rets = arr(rv.get("returns"));
                let gone: HashSet<String> = flat_devices(arr(rets[idx].get("devices")))
                    .iter()
                    .map(|d| id_of(d).to_string())
                    .collect();
                let mut ch = Obj::new();
                ch.insert(
                    "returns",
                    Value::Arr(
                        rets.iter()
                            .enumerate()
                            .filter(|(i, _)| *i != idx)
                            .map(|(_, x)| x.clone())
                            .collect(),
                    ),
                );
                let chains: Vec<Value> = arr(rv.get("chains"))
                    .iter()
                    .map(|c| {
                        let sends = arr(c.get("sends"));
                        let mut out: Vec<Value> = sends.iter().take(idx).cloned().collect();
                        out.extend(sends.iter().skip(idx + 1).cloned());
                        out.push(Value::Num(0.0));
                        with(c, "sends", Value::Arr(out))
                    })
                    .collect();
                ch.insert("chains", Value::Arr(chains));
                ch.insert(
                    "macros",
                    Value::Arr(
                        arr(rv.get("macros"))
                            .iter()
                            .map(|m| keep_maps(m, &gone))
                            .collect(),
                    ),
                );
                cx.set_device(tx, &o, rack, &ch)?
            }
            _ => Value::Null,
        },
        "setChainPlugin" => match find_device(&o.devices, rack).cloned() {
            Some(rv)
                if matches!(kind_of(&rv), "instrumentRack" | "drumRack")
                    && idx < arr(rv.get("chains")).len() =>
            {
                let plugin = c.get("plugin").filter(|p| truthy(Some(p)));
                let next = plugin.and_then(|p| {
                    let mut x = obj(p);
                    x.insert("slot", -1.0);
                    x.insert("instrument", true);
                    plugin_of(Some(&Value::Obj(x)))
                });
                if plugin.is_some() && next.is_none() {
                    Value::Null
                } else {
                    let chains: Vec<Value> = arr(rv.get("chains"))
                        .iter()
                        .enumerate()
                        .map(|(i, x)| {
                            if i != idx {
                                return x.clone();
                            }
                            let mut rest = obj(x);
                            rest.remove("plugin");
                            match &next {
                                Some(n) => {
                                    let devs: Vec<Value> = arr(x.get("devices"))
                                        .iter()
                                        .filter(|d| !reg.s().is_plain(kind_of(d)))
                                        .cloned()
                                        .collect();
                                    rest.insert("devices", Value::Arr(devs));
                                    rest.insert("plugin", n.clone());
                                    Value::Obj(rest)
                                }
                                None => Value::Obj(rest),
                            }
                        })
                        .collect();
                    let mut ch = Obj::new();
                    ch.insert("chains", Value::Arr(chains));
                    cx.set_device(tx, &o, rack, &ch)?
                }
            }
            _ => Value::Null,
        },
        "setChainPluginState" => match find_device(&o.devices, rack).cloned() {
            Some(rv) if idx < arr(rv.get("chains")).len() => {
                let ch0 = &arr(rv.get("chains"))[idx];
                let state = c.get("state").cloned().unwrap_or_default();
                if !truthy(ch0.get("plugin")) || at(ch0.get("plugin"), "state") == Some(&state) {
                    Value::Null
                } else {
                    let chains: Vec<Value> = arr(rv.get("chains"))
                        .iter()
                        .enumerate()
                        .map(|(i, x)| {
                            if i == idx {
                                with(
                                    x,
                                    "plugin",
                                    with(
                                        x.get("plugin").unwrap_or(&Value::Null),
                                        "state",
                                        state.clone(),
                                    ),
                                )
                            } else {
                                x.clone()
                            }
                        })
                        .collect();
                    let mut ch = Obj::new();
                    ch.insert("chains", Value::Arr(chains));
                    cx.set_device(tx, &o, rack, &ch)?
                }
            }
            _ => Value::Null,
        },
        "setMacro" => cx.set_macro(
            tx,
            &o,
            rack,
            num_arg(c, "macro")
                .filter(|m| *m >= 0.0)
                .map(|m| m as usize)
                .unwrap_or(usize::MAX),
            &changes,
        )?,
        "mapMacro" => cx.map_macro(
            tx,
            &o,
            rack,
            num_arg(c, "macro")
                .filter(|m| *m >= 0.0)
                .map(|m| m as usize)
                .unwrap_or(usize::MAX),
            str_arg(c, "device"),
            str_arg(c, "field"),
            c.get("range").filter(|r| !r.is_null()),
        )?,
        "unmapMacro" | "setMacroMap" => {
            let m = num_arg(c, "macro")
                .filter(|m| *m >= 0.0)
                .map(|m| m as usize)
                .unwrap_or(usize::MAX);
            let (dev, field) = (str_arg(c, "device"), str_arg(c, "field"));
            match r() {
                Some(rv) if m < arr(rv.get("macros")).len() => {
                    let maps = arr(arr(rv.get("macros"))[m].get("maps"));
                    let this = |x: &Value| {
                        x.get("device") == Some(&s(dev)) && x.get("field") == Some(&s(field))
                    };
                    if name == "unmapMacro" {
                        let mut ch = Obj::new();
                        ch.insert(
                            "maps",
                            Value::Arr(maps.iter().filter(|x| !this(x)).cloned().collect()),
                        );
                        cx.set_macro(tx, &o, rack, m, &ch)?
                    } else if maps.iter().any(this) {
                        let list: Vec<Value> = maps
                            .iter()
                            .map(|x| {
                                if this(x) {
                                    macro_map_of(&spread(x, &changes))
                                } else {
                                    x.clone()
                                }
                            })
                            .collect();
                        let mut ch = Obj::new();
                        ch.insert("maps", Value::Arr(list));
                        cx.set_macro(tx, &o, rack, m, &ch)?
                    } else {
                        Value::Null
                    }
                }
                _ => Value::Null,
            }
        }
        "setMacroCount" => match r() {
            Some(rv) => {
                let n = clamp(
                    round(num(c.get("count"), DEFAULT_MACROS)),
                    1.0,
                    MACROS as f64,
                );
                if n == macro_count_of(&rv) {
                    Value::Null
                } else {
                    let mut ch = Obj::new();
                    ch.insert("macroCount", n);
                    cx.set_device(tx, &o, rack, &ch)?
                }
            }
            None => Value::Null,
        },
        "moveMacro" => {
            let n = |k: &str| {
                num_arg(c, k)
                    .filter(|m| *m >= 0.0 && m.fract() == 0.0)
                    .map(|m| m as usize)
                    .unwrap_or(usize::MAX)
            };
            cx.move_macro(tx, &o, rack, n("from"), n("to"))?
        }
        "storeVariation" => match r() {
            Some(rv) if arr(rv.get("variations")).len() < MAX_VARIATIONS => {
                let mut list = arr(rv.get("variations")).to_vec();
                let mut v = Obj::new();
                v.insert(
                    "name",
                    if truthy(c.get("name")) {
                        c.get("name").cloned().unwrap_or_default()
                    } else {
                        Value::Str(format!("Variation {}", list.len() + 1))
                    },
                );
                v.insert(
                    "values",
                    Value::Arr(
                        arr(rv.get("macros"))
                            .iter()
                            .map(|m| m.get("value").cloned().unwrap_or_default())
                            .collect(),
                    ),
                );
                list.push(Value::Obj(v));
                let mut ch = Obj::new();
                ch.insert("variations", Value::Arr(list));
                cx.set_device(tx, &o, rack, &ch)?
            }
            _ => Value::Null,
        },
        "recallVariation" => match find_device(&o.devices, rack).cloned() {
            Some(rv) if idx < arr(rv.get("variations")).len() => {
                let vals = arr(arr(rv.get("variations"))[idx].get("values")).to_vec();
                let macros: Vec<Value> = arr(rv.get("macros"))
                    .iter()
                    .enumerate()
                    .map(|(i, m)| match vals.get(i) {
                        Some(v) if !v.is_null() => with(m, "value", v.clone()),
                        _ => with(m, "value", m.get("value").cloned().unwrap_or_default()),
                    })
                    .collect();
                let mut ch = Obj::new();
                ch.insert("macros", Value::Arr(macros));
                cx.set_device(tx, &o, rack, &ch)?
            }
            _ => Value::Null,
        },
        "deleteVariation" => match find_device(&o.devices, rack).cloned() {
            Some(rv) if idx < arr(rv.get("variations")).len() => {
                let list: Vec<Value> = arr(rv.get("variations"))
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != idx)
                    .map(|(_, v)| v.clone())
                    .collect();
                let mut ch = Obj::new();
                ch.insert("variations", Value::Arr(list));
                cx.set_device(tx, &o, rack, &ch)?
            }
            _ => Value::Null,
        },
        "randomizeMacros" => match r() {
            Some(rv) => {
                let mut rnd = arr(c.get("random"))
                    .iter()
                    .map(|v| num(Some(v), 0.5))
                    .collect::<Vec<f64>>()
                    .into_iter();
                let mut rng = crate::js::Rng::new(now as u32);
                let macros: Vec<Value> = arr(rv.get("macros"))
                    .iter()
                    .map(|m| {
                        if arr(m.get("maps")).is_empty() {
                            return m.clone();
                        }
                        let x = rnd.next().unwrap_or_else(|| rng.next_f64());
                        with(m, "value", Value::Num(round(x * 1000.0) / 1000.0))
                    })
                    .collect();
                let mut ch = Obj::new();
                ch.insert("macros", Value::Arr(macros));
                cx.set_device(tx, &o, rack, &ch)?
            }
            None => Value::Null,
        },
        "setInstrumentDevice" => cx.instrument_device(tx, &o, id, &changes)?,
        "setPlugin" => cx.set_plugin(
            tx,
            &o,
            num_arg(c, "slot").unwrap_or(f64::NAN),
            c.get("plugin"),
        )?,
        "setPluginState" => {
            let slot = num_arg(c, "slot").unwrap_or(f64::NAN);
            let state = c.get("state").cloned().unwrap_or_default();
            match o
                .plugins
                .iter()
                .find(|p| p.get("slot") == Some(&Value::Num(slot)))
            {
                Some(p) if p.get("state") != Some(&state) => {
                    let list = o
                        .plugins
                        .iter()
                        .map(|x| {
                            if x.get("slot") == Some(&Value::Num(slot)) {
                                with(x, "state", state.clone())
                            } else {
                                x.clone()
                            }
                        })
                        .collect();
                    cx.plugins(tx, &o, list)?
                }
                _ => Value::Null,
            }
        }
        "nameParam" => {
            let slot = num_arg(c, "slot").unwrap_or(f64::NAN);
            let pid = crate::js::to_string(c.get("param"));
            match o
                .plugins
                .iter()
                .find(|p| p.get("slot") == Some(&Value::Num(slot)))
                .cloned()
            {
                Some(p) => {
                    let mut names = obj(p.get("names").unwrap_or(&Value::Null));
                    names.insert(pid.clone(), c.get("name").cloned().unwrap_or_default());
                    let mut next = with(&p, "names", Value::Obj(names));
                    if let Some(v) = c.get("value").filter(|v| !v.is_null()) {
                        let mut values = obj(p.get("values").unwrap_or(&Value::Null));
                        values.insert(pid, v.clone());
                        next = with(&next, "values", Value::Obj(values));
                    }
                    let list = o
                        .plugins
                        .iter()
                        .map(|x| {
                            if x.get("slot") == Some(&Value::Num(slot)) {
                                next.clone()
                            } else {
                                x.clone()
                            }
                        })
                        .collect();
                    cx.plugins(tx, &o, list)?
                }
                None => Value::Null,
            }
        }
        _ => return err(format!("unknown device command {name:?}")),
    })
}
