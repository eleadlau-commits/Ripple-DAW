//! A track's own instrument as song commands (M30 songinst; docs/song.md "Instruments"): what a
//! track plays (core/lite.js setInstrument), its instrument card's fields (lite.js setTrack for
//! `instrument`, `instrumentKind` and each instrument's field), the 16 pads of older Drum Racks
//! (setPad), Slice to Drum Rack, MIDI effects (addMidiFx), presets and kits (presets.js
//! applyPreset), and a modulator's targets (the Map list of devices4.js mapLister). Each makes
//! the decisions the JS made; what a kind holds is the registry's, as for every device command.

use std::collections::HashSet;

use super::cmd::Ctx;
use super::norm::*;
use super::owner::{self, top_instrument, Edit, Owner, Who};
use super::schema::Reg;
use super::*;
use crate::js::truthy;
use crate::json::{Obj, Value};
use crate::song::{err, Error, Tx};

const COMMANDS: [&str; 9] = [
    "setInstrument",
    "setTrackInstrument",
    "setPad",
    "slicesToDrumRack",
    "addMidiFx",
    "applyPreset",
    "addModMap",
    "setModMap",
    "removeModMap",
];

/// Whether `name` is one of this module's commands.
pub fn is_command(name: &str) -> bool {
    COMMANDS.contains(&name)
}

fn spread(a: &Value, b: &Value) -> Value {
    let mut o = obj(a);
    for (k, v) in obj(b).iter() {
        o.insert(k.clone(), v.clone());
    }
    Value::Obj(o)
}
fn with(a: &Value, k: &str, v: Value) -> Value {
    let mut o = obj(a);
    o.insert(k, v);
    Value::Obj(o)
}
fn done(lane: f64) -> Value {
    let mut r = Obj::new();
    r.insert("lane", lane);
    Value::Obj(r)
}

/// lite.js drumsOf(x).pads: 16 pads made valid.
fn pads_of(reg: &Reg, x: Option<&Value>) -> Result<Vec<Value>, Error> {
    let saved = match at(x, "pads") {
        Some(Value::Arr(p)) => Some(p),
        _ => None,
    };
    (0..PADS)
        .map(|i| reg.pad(saved.and_then(|p| p.get(i))).map(Value::Obj))
        .collect()
}
fn drums(pads: Vec<Value>) -> Value {
    let mut o = Obj::new();
    o.insert("pads", Value::Arr(pads));
    Value::Obj(o)
}

/// lite.js drumRackFromPads: a Drum Rack holding these pads (drumsOf's, made valid), one chain
/// per loaded pad on its note with a Drum Sampler and the pad's choke group. Given `rack`, its
/// chains on those notes take the pads' settings (keeping their effects and sends), and new pads
/// become chains. `used`: the ids taken (the rack's own are added).
pub(super) fn drum_rack(
    reg: &Reg,
    pads: &[Value],
    rack: Option<&Value>,
    used: &mut HashSet<String>,
) -> Result<Value, Error> {
    if let Some(r) = rack {
        for x in flat_devices(std::slice::from_ref(r)) {
            used.insert(id_of(x).to_string());
        }
        for c in sub_chains(r) {
            used.insert(c.get("id").and_then(Value::as_str).unwrap_or("").into());
        }
    }
    let mut fresh = |kind: &str| {
        let id = fresh_id(used, kind);
        used.insert(id.clone());
        id
    };
    let mut chains: Vec<Value> = rack
        .map(|r| arr(r.get("chains")).to_vec())
        .unwrap_or_default();
    for (i, p) in pads.iter().enumerate() {
        let note = FIRST_PAD + i as f64;
        let at = chains
            .iter()
            .position(|c| c.get("note") == Some(&Value::Num(note)));
        let was = at.map(|i| chains[i].clone());
        let inst = was
            .as_ref()
            .and_then(|w| owner::chain_instrument(reg, w))
            .cloned();
        let sampled = inst.as_ref().is_some_and(|x| kind_of(x) == "drumSampler");
        if !truthy(p.get("media")) && !sampled {
            continue;
        }
        let mut sampler = Obj::new();
        sampler.insert(
            "id",
            if sampled {
                id_of(inst.as_ref().unwrap_or(&Value::Null)).to_string()
            } else {
                fresh("drumSampler")
            },
        );
        sampler.insert("kind", "drumSampler");
        sampler.insert(
            "on",
            inst.as_ref()
                .and_then(|x| x.get("on"))
                .filter(|v| !v.is_null())
                .cloned()
                .unwrap_or(Value::Bool(true)),
        );
        for (k, v) in reg.pad(Some(p))?.iter() {
            if k != "choke" {
                sampler.insert(k.clone(), v.clone());
            }
        }
        let named = matches!(p.get("name"), Some(Value::Str(n)) if !n.is_empty());
        let mut c = match &was {
            Some(w) => obj(w),
            None => {
                let mut c = Obj::new();
                c.insert("id", fresh("pad"));
                c.insert(
                    "name",
                    if named {
                        p.get("name").cloned().unwrap_or_default()
                    } else {
                        s(&note_name(note))
                    },
                );
                c.insert("note", note);
                c.insert("volume", 1.0);
                c.insert("pan", 0.0);
                c.insert("mute", false);
                c.insert("solo", false);
                c.insert("sends", Value::Arr(vec![Value::Num(0.0); DRUM_RETURNS]));
                c.insert("devices", Value::Arr(Vec::new()));
                c
            }
        };
        c.insert("choke", p.get("choke").cloned().unwrap_or_default());
        let mut devices = vec![Value::Obj(sampler)];
        devices.extend(
            arr(c.get("devices"))
                .iter()
                .filter(|d| !reg.s().is_plain(kind_of(d)))
                .cloned(),
        );
        c.insert("devices", Value::Arr(devices));
        match at {
            Some(i) => chains[i] = Value::Obj(c),
            None => chains.push(Value::Obj(c)),
        }
    }
    chains.truncate(DRUM_CHAINS);
    let mut base = match rack {
        Some(r) => obj(r),
        None => {
            let mut o = Obj::new();
            o.insert("id", fresh("drumRack"));
            o.insert("kind", "drumRack");
            o.insert("on", true);
            o.insert("name", "Drum Rack");
            o.insert("macros", Value::Arr(Vec::new()));
            o.insert("returns", Value::Arr(Vec::new()));
            o.insert("selector", 0.0);
            o.insert("variations", Value::Arr(Vec::new()));
            o
        }
    };
    base.insert("chains", Value::Arr(chains));
    Ok(Value::Obj(base))
}

// ---- A track as tracksOf reads its instrument ----

/// A track's saved entry and its devices as setTrack reads them (normCached's: no uids).
struct Saved {
    lane: usize,
    saved: Obj,
    devices: Vec<Value>,
}

impl Saved {
    fn read(tx: &Tx, reg: &Reg, lane: usize) -> Result<Saved, Error> {
        let saved = owner::saved_track(tx, lane);
        let devices = owner::saved_devices(reg, &saved)?.0;
        Ok(Saved {
            lane,
            saved,
            devices,
        })
    }
    fn midi(&self) -> bool {
        truthy(self.saved.get("instrument")) && !truthy(self.saved.get("group"))
    }
    /// The instrument-family field `k` as the track reads it (normTrack): from its playing
    /// instrument on an instrument track, else its saved field made valid.
    fn field(&self, reg: &Reg, k: &str) -> Result<Value, Error> {
        if self.midi() {
            let top = top_instrument(reg, &self.devices);
            if let Some((_, v)) = owner::instrument_fields(reg, top)?
                .into_iter()
                .find(|x| x.0 == k)
            {
                return Ok(v);
            }
        }
        norm_field(reg, k, self.saved.get(k))
    }
}

/// A saved instrument-family field made valid as normTrackFields does.
fn norm_field(reg: &Reg, k: &str, v: Option<&Value>) -> Result<Value, Error> {
    Ok(match k {
        "instrument" => {
            if truthy(v) {
                reg.instrument("synth", v)?
            } else {
                Value::Null
            }
        }
        "instrumentKind" => match v {
            Some(Value::Str(x)) if reg.s().is_track_instrument(x) => v.cloned().unwrap_or_default(),
            _ => s("synth"),
        },
        "drums" => drums(pads_of(reg, v)?),
        f => match reg.s().instruments.iter().find(|i| i.field == f) {
            Some(i) => reg.instrument(&i.key.clone(), v)?,
            None => return err(format!("{f:?} is no instrument's field")),
        },
    })
}

/// What a new track holds in an instrument-family field (setTrack leaves those out).
fn base_field(reg: &Reg, k: &str) -> Result<Value, Error> {
    Ok(match k {
        "instrument" => Value::Null,
        "instrumentKind" => s("synth"),
        f => match reg.s().instruments.iter().find(|i| i.field == f) {
            Some(i) => owner::default_instrument(reg, &i.key.clone())?,
            None => Value::Null,
        },
    })
}

fn is_inst_key(reg: &Reg, k: &str) -> bool {
    k == "instrument" || k == "instrumentKind" || reg.s().instruments.iter().any(|i| i.field == k)
}

/// lite.js legacyInstrumentChanges: the per-kind changes as changes to an instrument track's
/// instrument device.
fn instrument_changes(
    reg: &Reg,
    devs: &[Value],
    changes: &Obj,
    merged: &Obj,
) -> Result<Vec<Value>, Error> {
    let sch = reg.s();
    let Some(i) = devs
        .iter()
        .position(|d| sch.is_instrument(kind_of(d)) && kind_of(d) != "drumSampler")
    else {
        return Ok(devs.to_vec());
    };
    if !truthy(merged.get("instrument")) {
        return Ok(devs.to_vec());
    }
    let mut d = devs[i].clone();
    let kind = changes
        .get("instrumentKind")
        .filter(|k| truthy(Some(k)))
        .and_then(Value::as_str);
    let now = owner::instrument_fields(reg, Some(&d))?
        .into_iter()
        .find(|x| x.0 == "instrumentKind")
        .and_then(|x| x.1.as_str().map(String::from));
    match kind {
        Some(k) if Some(k) != now.as_deref() && sch.is_track_instrument(k) => {
            if k == "drums" {
                let mut used = all_ids(devs);
                d = drum_rack(reg, &pads_of(reg, merged.get("drums"))?, None, &mut used)?;
            } else {
                let rest: Vec<Value> = devs
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, x)| x.clone())
                    .collect();
                let field = sch.inst_field(k).unwrap_or("instrument").to_string();
                let mut o = Obj::new();
                o.insert("id", fresh_id(&all_ids(&rest), k));
                o.insert("kind", k);
                o.insert("on", true);
                d = spread(&Value::Obj(o), &reg.instrument(k, merged.get(&field))?);
            }
        }
        _ => {
            let dk = kind_of(&d).to_string();
            if let Some(field) = sch.inst_field(&dk).map(String::from) {
                if truthy(changes.get(&field)) {
                    d = spread(&d, &reg.instrument(&dk, merged.get(&field))?);
                }
            }
            if truthy(changes.get("drums")) && dk == "drumRack" {
                let pads = pads_of(reg, merged.get("drums"))?;
                d = drum_rack(reg, &pads, Some(&d), &mut HashSet::new())?;
            }
        }
    }
    let mut out = devs.to_vec();
    out[i] = d;
    Ok(out)
}

/// lite.js setTrack for a track's instrument-family fields (`instrument`, `instrumentKind`,
/// each instrument's field, `drums`): merged as setTrack merges them, the instrument device
/// changed with them, the track written as setTrack writes it.
fn set_track_instrument(cx: &Ctx, tx: &mut Tx, lane: usize, changes: &Obj) -> Result<Value, Error> {
    let t = Saved::read(tx, cx.reg, lane)?;
    set_track_instrument_from(cx, tx, t, changes)
}
/// set_track_instrument with the track already read.
fn set_track_instrument_from(
    cx: &Ctx,
    tx: &mut Tx,
    t: Saved,
    changes: &Obj,
) -> Result<Value, Error> {
    let reg = cx.reg;
    let lane = t.lane;
    if let Some(k) = changes.keys().find(|k| !is_inst_key(reg, k)) {
        return err(format!(
            "setTrackInstrument takes a track's instrument fields, not {k:?}"
        ));
    }
    let mut merged = t.saved.clone();
    for (k, v) in changes.iter() {
        merged.insert(k.clone(), v.clone());
    }
    if truthy(changes.get("instrument")) {
        let now = t.field(reg, "instrument")?;
        merged.insert(
            "instrument",
            spread(&now, changes.get("instrument").unwrap_or(&Value::Null)),
        );
    }
    for inst in &reg.s().instruments {
        if inst.field == "instrument" || inst.rack || !truthy(changes.get(&inst.field)) {
            continue;
        }
        let now = t.field(reg, &inst.field)?;
        let ch = changes.get(&inst.field).unwrap_or(&Value::Null);
        let mut out = spread(&now, ch);
        for k in &inst.deep {
            out = with(
                &out,
                k,
                spread(
                    now.get(k).unwrap_or(&Value::Null),
                    ch.get(k).unwrap_or(&Value::Null),
                ),
            );
        }
        merged.insert(inst.field.clone(), out);
    }
    let devices = instrument_changes(reg, &t.devices, changes, &merged)?;
    // What normTrack makes of the fields changed (setTrack keeps what differs from a new track's).
    for k in changes.keys() {
        let v = norm_field(reg, k, merged.get(k))?;
        if v == base_field(reg, k)? {
            merged.remove(k);
        } else {
            merged.insert(k.clone(), v);
        }
    }
    owner::write_track_as(
        tx,
        reg,
        t.lane,
        Some(merged),
        Edit {
            devices: Some(devices),
            ..Edit::default()
        },
        t.devices,
        cx.now,
    )?;
    Ok(done(lane as f64))
}

/// A track's lane that the song has (ownerOf's, without reading the track).
fn track_lane(tx: &Tx, lane: f64) -> Option<usize> {
    match owner::who(lane) {
        Some(Who::Track(l)) if l < crate::lite::track_count(tx.song()) => Some(l),
        _ => None,
    }
}

/// The track on `lane` (a track's lane only: returns and the master play no instrument).
fn track(tx: &Tx, reg: &Reg, lane: f64) -> Result<Option<(usize, Owner)>, Error> {
    match owner::who(lane) {
        Some(Who::Track(l)) => Ok(owner::read(tx, reg, lane)?.map(|o| (l, o))),
        _ => Ok(None),
    }
}

fn changes_of(pairs: &[(&str, Value)]) -> Obj {
    let mut o = Obj::new();
    for (k, v) in pairs {
        o.insert(*k, v.clone());
    }
    o
}

/// lite.js setInstrument: makes a track play `kind` (an instrument, 'instrumentRack',
/// 'drumRack'), or an audio track (None). Its other instruments' settings are kept.
fn set_instrument_of(cx: &Ctx, tx: &mut Tx, lane: f64, kind: Option<&str>) -> Result<Value, Error> {
    let reg = cx.reg;
    let sch = reg.s();
    let Some((l, o)) = track(tx, reg, lane)? else {
        return Ok(Value::Null);
    };
    let Some(mut kind) = kind.filter(|k| !k.is_empty()) else {
        return set_track_instrument(cx, tx, l, &changes_of(&[("instrument", Value::Null)]));
    };
    if kind == "instrumentRack" {
        if !truthy(Some(&o.instrument)) {
            let syn = reg.instrument("synth", None)?;
            set_track_instrument(cx, tx, l, &changes_of(&[("instrument", syn)]))?;
        }
        let Some((_, now)) = track(tx, reg, lane)? else {
            return Ok(Value::Null);
        };
        let top = top_instrument(reg, &now.devices).cloned();
        if top.as_ref().is_some_and(|t| kind_of(t) == "instrumentRack") {
            return Ok(done(lane));
        }
        let inner = match &top {
            Some(t) if sch.is_plain(kind_of(t)) && kind_of(t) != "drumSampler" => t.clone(),
            _ => {
                let mut o = Obj::new();
                o.insert("id", fresh_id(&all_ids(&now.devices), "synth"));
                o.insert("kind", "synth");
                o.insert("on", true);
                let field = Saved::read(tx, reg, l)?.field(reg, "instrument")?;
                spread(&Value::Obj(o), &reg.instrument("synth", Some(&field))?)
            }
        };
        let mut chain = Obj::new();
        chain.insert("id", "chain1");
        chain.insert("name", "Chain 1");
        chain.insert("devices", Value::Arr(vec![inner]));
        let mut rack = Obj::new();
        rack.insert("id", fresh_id(&all_ids(&now.devices), "instrumentRack"));
        rack.insert("kind", "instrumentRack");
        rack.insert("on", true);
        rack.insert("chains", Value::Arr(vec![Value::Obj(chain)]));
        let rack = Value::Obj(rack);
        let top_id = top.as_ref().map(|t| id_of(t).to_string());
        let mut devices: Vec<Value> = now
            .devices
            .iter()
            .map(|d| {
                if top.is_some() && Some(id_of(d)) == top_id.as_deref() {
                    rack.clone()
                } else {
                    d.clone()
                }
            })
            .collect();
        if top.is_none() {
            devices.push(rack);
        }
        cx.devices(tx, &now, devices)?;
        return Ok(done(lane));
    }
    // From an Instrument Rack (or a Drum Rack to another kind): the rack makes way.
    let top = if truthy(Some(&o.instrument)) {
        top_instrument(reg, &o.devices)
    } else {
        None
    };
    if let Some(t) = top {
        let tk = kind_of(t);
        if sch.is_chain_rack(tk)
            && (tk == "instrumentRack" || kind != "drums")
            && (sch.is_track_instrument(kind) || kind == "drumRack")
        {
            let k = if kind == "drums" { "drumRack" } else { kind };
            let r = cx.insert(tx, &o, k, None, None, None, None)?;
            return Ok(if r.is_null() { r } else { done(lane) });
        }
    }
    if kind == "drumRack" {
        kind = "drums";
    }
    let inst = if truthy(Some(&o.instrument)) {
        Saved::read(tx, reg, l)?.field(reg, "instrument")?
    } else {
        reg.instrument("synth", None)?
    };
    let k = if sch.is_track_instrument(kind) {
        kind
    } else {
        "synth"
    };
    set_track_instrument(
        cx,
        tx,
        l,
        &changes_of(&[("instrument", inst), ("instrumentKind", s(k))]),
    )
}

/// lite.js setPad: one of a track's 16 pads changed (`amp` merged).
fn set_pad(
    cx: &Ctx,
    tx: &mut Tx,
    lane: f64,
    pad: Option<&Value>,
    changes: &Obj,
) -> Result<Value, Error> {
    let reg = cx.reg;
    let Some(l) = track_lane(tx, lane) else {
        return Ok(Value::Null);
    };
    let Some(i) = is_int(pad).filter(|i| *i >= 0.0 && *i < PADS as f64) else {
        return Ok(Value::Null);
    };
    let t = Saved::read(tx, reg, l)?;
    let mut pads = arr(t.field(reg, "drums")?.get("pads")).to_vec();
    let p = &pads[i as usize];
    let mut x = spread(p, &Value::Obj(changes.clone()));
    x = with(
        &x,
        "amp",
        spread(
            p.get("amp").unwrap_or(&Value::Null),
            changes.get("amp").unwrap_or(&Value::Null),
        ),
    );
    pads[i as usize] = Value::Obj(reg.pad(Some(&x))?);
    set_track_instrument_from(cx, tx, t, &changes_of(&[("drums", drums(pads))]))
}

/// lite.js slicesToDrumRack: the Sampler's zones on the pads in order (one-shot), and the track
/// plays the Drum Rack.
fn slices_to_drum_rack(cx: &Ctx, tx: &mut Tx, lane: f64) -> Result<Value, Error> {
    let reg = cx.reg;
    let Some(l) = track_lane(tx, lane) else {
        return Ok(Value::Null);
    };
    let t = Saved::read(tx, reg, l)?;
    let sampler = t.field(reg, "sampler")?;
    let zones = arr(sampler.get("zones")).to_vec();
    if zones.is_empty() {
        return Ok(Value::Null);
    }
    let mut pads = Vec::new();
    for i in 0..PADS {
        let p = match zones.get(i) {
            Some(z) => {
                let mut x = Obj::new();
                for k in ["media", "name", "start", "end", "tune", "gain"] {
                    x.insert(k, z.get(k).cloned().unwrap_or_default());
                }
                x.insert("oneShot", true);
                reg.pad(Some(&Value::Obj(x)))?
            }
            None => reg.pad(None)?,
        };
        pads.push(Value::Obj(p));
    }
    set_track_instrument_from(cx, tx, t, &changes_of(&[("drums", drums(pads))]))?;
    set_instrument_of(cx, tx, lane, Some("drums"))
}

/// The track's instrument plug-in (slot -1) taken out, when it has one.
fn drop_instrument_plugin(cx: &Ctx, tx: &mut Tx, lane: f64) -> Result<(), Error> {
    if let Some(o) = owner::read(tx, cx.reg, lane)? {
        if o.plugins
            .iter()
            .any(|p| p.get("slot") == Some(&Value::Num(-1.0)))
        {
            cx.set_plugin(tx, &o, -1.0, None)?;
        }
    }
    Ok(())
}

/// presets.js applyPreset: an instrument preset becomes what the track plays (a VST3 instrument
/// there makes way); an Instrument or Drum Rack too, a MIDI Effect Rack goes with its MIDI
/// effects; a device preset comes in as a new device at the end of the chain.
fn apply_preset(
    cx: &Ctx,
    tx: &mut Tx,
    lane: f64,
    kind: &str,
    settings: Option<&Value>,
) -> Result<Value, Error> {
    let reg = cx.reg;
    let sch = reg.s();
    let Some(o) = owner::read(tx, reg, lane)? else {
        return Ok(Value::Null);
    };
    if o.group {
        return Ok(Value::Null);
    }
    if sch.is_track_instrument(kind) {
        let Some(Who::Track(l)) = owner::who(lane) else {
            return Ok(Value::Null);
        };
        let inst = sch.instrument(kind).cloned().unwrap_or_default();
        let was = Saved::read(tx, reg, l)?.field(reg, &inst.field)?;
        drop_instrument_plugin(cx, tx, lane)?;
        set_instrument_of(cx, tx, lane, Some(kind))?;
        let mut st = obj(settings.unwrap_or(&Value::Null));
        // A sample-playing instrument's preset without a sample keeps the one playing.
        if inst.media && !truthy(st.get("media")) {
            st.insert(
                "media",
                was.get("media")
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            st.insert(
                "name",
                was.get("name")
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or(s("")),
            );
        }
        return set_track_instrument(
            cx,
            tx,
            l,
            &changes_of(&[(inst.field.as_str(), Value::Obj(st))]),
        );
    }
    if sch.is_chain_rack(kind) {
        if o.ret() || o.master() {
            return Ok(Value::Null);
        }
        if !truthy(Some(&o.instrument)) {
            set_instrument_of(cx, tx, lane, Some("synth"))?;
        }
        if kind != "midiRack" {
            drop_instrument_plugin(cx, tx, lane)?;
        }
    }
    let Some(o) = owner::read(tx, reg, lane)? else {
        return Ok(Value::Null);
    };
    let r = cx.insert(tx, &o, kind, None, None, settings, None)?;
    Ok(if r.is_null() { r } else { done(lane) })
}

// ---- A modulator's targets ----

/// What a modulator `id` among `devices` can move: every parameter of the other devices (not
/// racks, not plug-ins), as (device, field, min, max), in chain order.
fn mod_targets(reg: &Reg, devices: &[Value], id: &str) -> Vec<(String, String, f64, f64)> {
    let mut out = Vec::new();
    for d in flat_devices(devices) {
        let k = kind_of(d);
        if id_of(d) == id || reg.s().is_rack(k) || k == "plugin" {
            continue;
        }
        for p in reg
            .s()
            .kinds
            .get(k)
            .map(|x| x.params.as_slice())
            .unwrap_or(&[])
        {
            out.push((id_of(d).to_string(), p.0.clone(), p.1, p.2));
        }
    }
    out
}
fn map_of(t: &(String, String, f64, f64)) -> Value {
    let mut m = Obj::new();
    m.insert("device", t.0.as_str());
    m.insert("field", t.1.as_str());
    m.insert("min", t.2);
    m.insert("max", t.3);
    Value::Obj(m)
}

/// The modulator commands: a mapping added (the first parameter not yet moved), retargeted (its
/// range the new parameter's whole range) or its range set, or taken away.
fn mod_map(cx: &Ctx, tx: &mut Tx, name: &str, c: &Obj) -> Result<Value, Error> {
    let reg = cx.reg;
    let lane = c.get("lane").and_then(Value::as_f64).unwrap_or(f64::NAN);
    let Some(o) = owner::read(tx, reg, lane)? else {
        return Ok(Value::Null);
    };
    let id = c.get("id").and_then(Value::as_str).unwrap_or("");
    let Some(d) = find_device(&o.devices, id).filter(|d| reg.s().is_modulator(kind_of(d))) else {
        return Ok(Value::Null);
    };
    let maps = arr(d.get("maps")).to_vec();
    let targets = mod_targets(reg, &o.devices, id);
    let index = is_int(c.get("index"))
        .filter(|i| *i >= 0.0 && (*i as usize) < maps.len())
        .map(|i| i as usize);
    let next: Vec<Value> = match name {
        "addModMap" => {
            if targets.is_empty() || maps.len() >= MOD_MAPS {
                return Ok(Value::Null);
            }
            let free = targets
                .iter()
                .find(|t| {
                    !maps.iter().any(|m| {
                        m.get("device").and_then(Value::as_str) == Some(&t.0)
                            && m.get("field").and_then(Value::as_str) == Some(&t.1)
                    })
                })
                .unwrap_or(&targets[0]);
            let mut l = maps.clone();
            l.push(map_of(free));
            l
        }
        "setModMap" => {
            let Some(i) = index else {
                return Ok(Value::Null);
            };
            let mut l = maps.clone();
            if c.has("device") || c.has("field") {
                let dev = c.get("device").and_then(Value::as_str);
                let field = c.get("field").and_then(Value::as_str);
                let Some(t) = targets
                    .iter()
                    .find(|t| Some(t.0.as_str()) == dev && Some(t.1.as_str()) == field)
                else {
                    return Ok(Value::Null);
                };
                l[i] = map_of(t);
            } else {
                for k in ["min", "max"] {
                    if let Some(v) = c.get(k).filter(|v| matches!(v, Value::Num(_))) {
                        l[i] = with(&l[i], k, v.clone());
                    }
                }
            }
            l
        }
        _ => {
            let Some(i) = index else {
                return Ok(Value::Null);
            };
            let mut l = maps.clone();
            l.remove(i);
            l
        }
    };
    let mut ch = Obj::new();
    ch.insert("maps", Value::Arr(next));
    cx.set_device(tx, &o, id, &ch)
}

/// lite.js setInstrument as a step of another command (insertTrack's MIDI track).
pub fn set_instrument(tx: &mut Tx, lane: f64, kind: &str, now: f64) -> Result<Value, Error> {
    let reg = Reg::get()?;
    let cx = Ctx { reg: &reg, now };
    set_instrument_of(&cx, tx, lane, Some(kind))
}

/// Runs one of this module's commands.
pub(super) fn exec(cx: &Ctx, tx: &mut Tx, name: &str, c: &Obj) -> Result<Value, Error> {
    let lane = c.get("lane").and_then(Value::as_f64).unwrap_or(f64::NAN);
    let changes = c
        .get("changes")
        .and_then(Value::as_obj)
        .cloned()
        .unwrap_or_default();
    match name {
        "setInstrument" => set_instrument_of(cx, tx, lane, c.get("kind").and_then(Value::as_str)),
        // As setTrack, on any track's lane (one past the song's tracks makes it longer).
        "setTrackInstrument" => match owner::who(lane) {
            Some(Who::Track(l)) => set_track_instrument(cx, tx, l, &changes),
            _ => Ok(Value::Null),
        },
        "setPad" => set_pad(cx, tx, lane, c.get("pad"), &changes),
        "slicesToDrumRack" => slices_to_drum_rack(cx, tx, lane),
        "addMidiFx" => {
            let key = c.get("key").and_then(Value::as_str).unwrap_or("");
            if !cx.reg.s().midi_fx.iter().any(|k| k == key) {
                return Ok(Value::Null);
            }
            let Some(o) = owner::read(tx, cx.reg, lane)? else {
                return Ok(Value::Null);
            };
            let index = c.get("index").and_then(Value::as_f64);
            let r = cx.insert(tx, &o, key, index, None, None, None)?;
            Ok(if r.is_null() { r } else { done(lane) })
        }
        "applyPreset" => {
            let p = c.get("preset");
            let kind = at(p, "kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            apply_preset(cx, tx, lane, &kind, at(p, "settings"))
        }
        _ => mod_map(cx, tx, name, c),
    }
}

/// The device questions a view asks without a song (`{ what, ... }`):
/// `{ what: 'modTargets', devices, id }` → `[{ device, field, min, max }]`, what modulator `id`
/// can move.
pub fn query(q: &Value) -> Result<Value, Error> {
    let reg = Reg::get()?;
    match q.get("what").and_then(Value::as_str) {
        Some("modTargets") => {
            let devices = arr(q.get("devices"));
            let id = q.get("id").and_then(Value::as_str).unwrap_or("");
            Ok(Value::Arr(
                mod_targets(&reg, devices, id).iter().map(map_of).collect(),
            ))
        }
        w => err(format!("no such device question: {w:?}")),
    }
}
