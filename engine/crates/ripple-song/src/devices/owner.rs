//! A track's, a return's or the master's devices as core/lite.js reads them (ownerOf: tracksOf,
//! returnsOf, masterOf), and written back with every field written from them (setTrack,
//! setReturn, setMaster): the per-kind fields of songs from before devices[] (`eq`, `comp`...,
//! `chain`, `midiChain`), the instrument's fields, the track-level sidechain, the automation.
//!
//! What is saved is trusted to be as the page last wrote it (normalised): only what a command
//! changes is made valid again. Fields a track doesn't know are kept.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use super::norm::*;
use super::schema::Reg;
use super::*;
use crate::js::{clamp, slice16, truthy};
use crate::json::{Obj, Value};
use crate::lite;
use crate::song::{Error, Root, Seg, Tx};

/// Whose devices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Who {
    Track(usize),
    Return(usize),
    Master,
}

/// An owner of devices as the commands read it.
#[derive(Clone, Debug)]
pub struct Owner {
    pub who: Who,
    pub lane: f64,
    /// Its devices as tracksOf (returnsOf, masterOf) gives them: uids filled in, sidechains
    /// as fixRoutes leaves them.
    pub devices: Vec<Value>,
    pub plugins: Vec<Value>,
    pub automation: Obj,
    pub instrument: Value,
    pub group: bool,
}

impl Owner {
    pub fn ret(&self) -> bool {
        matches!(self.who, Who::Return(_))
    }
    pub fn master(&self) -> bool {
        self.who == Who::Master
    }
    /// An instrument track: MIDI effects and an instrument go on it.
    pub fn inst_track(&self) -> bool {
        truthy(Some(&self.instrument)) && !self.group && matches!(self.who, Who::Track(_))
    }
}

/// What a command writes back.
#[derive(Default)]
pub struct Edit {
    pub devices: Option<Vec<Value>>,
    pub automation: Option<Obj>,
    pub plugins: Option<Vec<Value>>,
}

// ---- Defaults, kept (the registry's answers don't change while the page runs) ----

thread_local! {
    static DEFAULTS: RefCell<HashMap<String, Value>> = RefCell::new(HashMap::new());
}
fn cached(key: String, make: impl FnOnce() -> Result<Value, Error>) -> Result<Value, Error> {
    if let Some(v) = DEFAULTS.with(|d| d.borrow().get(&key).cloned()) {
        return Ok(v);
    }
    let v = make()?;
    DEFAULTS.with(|d| d.borrow_mut().insert(key, v.clone()));
    Ok(v)
}
/// A kind's settings at their defaults.
pub fn default_settings(reg: &Reg, kind: &str, wet: bool) -> Result<Value, Error> {
    cached(format!("s|{kind}|{wet}"), || {
        reg.settings(kind, None, wet).map(Value::Obj)
    })
}
fn default_pad(reg: &Reg) -> Result<Value, Error> {
    cached("pad".into(), || reg.pad(None).map(Value::Obj))
}
pub(super) fn default_instrument(reg: &Reg, kind: &str) -> Result<Value, Error> {
    if kind == "drums" {
        return cached("drums".into(), || {
            let p = default_pad(reg)?;
            let mut o = Obj::new();
            o.insert("pads", Value::Arr(vec![p; PADS]));
            Ok(Value::Obj(o))
        });
    }
    cached(format!("i|{kind}"), || reg.instrument(kind, None))
}

/// The device's settings without what isn't one (a canonical device's settings, as
/// DEVICE_SETTINGS gives them).
fn strip(d: &Value, drop: &[&str]) -> Value {
    let mut o = obj(d);
    for k in drop {
        o.remove(k);
    }
    Value::Obj(o)
}

// ---- Chains of songs from before devices[] ----

/// lite.js chainOf (`ret`: returnChainOf for return `i`).
fn chain_of(reg: &Reg, c: Option<&Value>, ret: Option<usize>) -> Vec<String> {
    let Some(Value::Arr(c)) = c else {
        return match ret {
            Some(i) => vec![
                "plugins".into(),
                if i % 2 == 0 { "reverb" } else { "delay" }.into(),
            ],
            None => vec!["plugins".into(), "eq".into(), "comp".into()],
        };
    };
    let mut out: Vec<String> = Vec::new();
    for k in c {
        if let Value::Str(k) = k {
            if reg.s().device_keys.contains(k) && !out.contains(k) {
                out.push(k.clone());
            }
        }
    }
    if !out.iter().any(|k| k == "plugins") {
        out.insert(0, "plugins".into());
    }
    out
}
fn midi_chain_of(reg: &Reg, c: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in c {
        if let Value::Str(k) = k {
            if reg.s().midi_fx.contains(k) && !out.contains(k) {
                out.push(k.clone());
            }
        }
    }
    out
}
fn strs(v: &[String]) -> Value {
    Value::Arr(v.iter().map(|x| s(x)).collect())
}

/// lite.js devicesOf for a song from before devices[] (its per-kind fields).
fn legacy_devices(
    reg: &Reg,
    saved: &Obj,
    wet: bool,
    midi: bool,
    ret: Option<usize>,
    plugins: &[Value],
) -> Result<Vec<Value>, Error> {
    let mut out = Vec::new();
    let one = |k: &str| -> Result<Value, Error> {
        let st = reg.settings(k, saved.get(k), wet)?;
        let mut o = Obj::new();
        o.insert("id", k);
        o.insert("kind", k);
        for (a, b) in st.iter() {
            o.insert(a.clone(), b.clone());
        }
        Ok(Value::Obj(o))
    };
    for k in midi_chain_of(reg, arr(saved.get("midiChain"))) {
        out.push(one(&k)?);
    }
    for k in chain_of(reg, saved.get("chain"), ret) {
        if k == "plugins" {
            for p in plugins {
                let sl = p.get("slot").and_then(Value::as_f64).unwrap_or(-1.0);
                if sl >= 0.0 {
                    let mut o = Obj::new();
                    o.insert("id", format!("plug{}", crate::json::num_to_string(sl)));
                    o.insert("kind", "plugin");
                    o.insert("on", true);
                    o.insert("slot", sl);
                    out.push(Value::Obj(o));
                }
            }
        } else {
            out.push(one(&k)?);
        }
    }
    Ok(chain_fix(reg, out, midi, plugins))
}

// ---- Fields written from the devices ----

/// lite.js legacyOf: the per-kind fields, `chain` and `midiChain` from the devices.
fn legacy_of(
    reg: &Reg,
    devices: &[Value],
    saved: &Obj,
    wet: bool,
) -> Result<Vec<(String, Value)>, Error> {
    let sch = reg.s();
    let top: Vec<&Value> = devices
        .iter()
        .filter(|d| !sch.is_rack(kind_of(d)) && !sch.is_instrument(kind_of(d)))
        .collect();
    let mut out = Vec::new();
    for k in sch.legacy.iter().chain(sch.midi_fx.iter()) {
        let v = match top.iter().find(|d| kind_of(d) == k) {
            Some(d) => strip(d, &["id", "kind", "uid", "sidechain"]),
            None => match saved.get(k) {
                Some(x) if !x.is_null() => x.clone(),
                _ => default_settings(reg, k, wet)?,
            },
        };
        out.push((k.clone(), v));
    }
    let mut chain: Vec<Value> = Vec::new();
    for d in &top {
        let k = if kind_of(d) == "plugin" {
            "plugins"
        } else {
            kind_of(d)
        };
        if !sch.is_midi(k) && !chain.contains(&s(k)) {
            chain.push(s(k));
        }
    }
    let kinds: Vec<Value> = top.iter().map(|d| s(kind_of(d))).collect();
    out.push((
        "chain".into(),
        strs(&chain_of(reg, Some(&Value::Arr(chain)), None)),
    ));
    out.push(("midiChain".into(), strs(&midi_chain_of(reg, &kinds))));
    Ok(out)
}

/// lite.js topInstrument.
pub fn top_instrument<'v>(reg: &Reg, devices: &'v [Value]) -> Option<&'v Value> {
    devices
        .iter()
        .find(|d| reg.s().is_instrument(kind_of(d)) && kind_of(d) != "drumSampler")
}
/// lite.js chainInstrument.
pub fn chain_instrument<'v>(reg: &Reg, c: &'v Value) -> Option<&'v Value> {
    arr(c.get("devices"))
        .first()
        .filter(|d| reg.s().is_plain(kind_of(d)))
}

/// lite.js drumsFromRack.
fn drums_from_rack(reg: &Reg, rack: &Value) -> Result<Value, Error> {
    let mut pads: Vec<Value> = vec![default_pad(reg)?; PADS];
    let mut loaded = [false; PADS];
    for c in arr(rack.get("chains")) {
        let i = num(c.get("note"), f64::NAN) - FIRST_PAD;
        let inst = chain_instrument(reg, c);
        if i >= 0.0
            && i < PADS as f64
            && i.fract() == 0.0
            && inst.is_some_and(|x| kind_of(x) == "drumSampler")
            && !loaded[i as usize]
        {
            let mut x = obj(inst.unwrap_or(&Value::Null));
            x.insert("choke", c.get("choke").cloned().unwrap_or_default());
            let p = reg.pad(Some(&Value::Obj(x)))?;
            loaded[i as usize] = truthy(p.get("media"));
            pads[i as usize] = Value::Obj(p);
        }
    }
    let mut o = Obj::new();
    o.insert("pads", Value::Arr(pads));
    Ok(Value::Obj(o))
}

/// lite.js instrumentFields.
pub(super) fn instrument_fields(
    reg: &Reg,
    d: Option<&Value>,
) -> Result<Vec<(String, Value)>, Error> {
    let Some(d) = d else { return Ok(Vec::new()) };
    match kind_of(d) {
        "drumRack" => Ok(vec![
            ("instrumentKind".into(), s("drums")),
            ("drums".into(), drums_from_rack(reg, d)?),
        ]),
        "instrumentRack" => {
            let inner = arr(d.get("chains"))
                .iter()
                .filter_map(|c| chain_instrument(reg, c))
                .find(|x| kind_of(x) != "drumSampler");
            instrument_fields(reg, inner)
        }
        k => match reg.s().inst_field(k) {
            Some(f) => Ok(vec![
                ("instrumentKind".into(), s(k)),
                (f.to_string(), strip(d, &["id", "kind", "uid", "on"])),
            ]),
            None => Ok(Vec::new()),
        },
    }
}

/// lite.js drumRackFromPads (a new rack).
fn drum_rack_from_pads(
    reg: &Reg,
    pads: &[Value],
    used: &mut HashSet<String>,
) -> Result<Value, Error> {
    super::inst::drum_rack(reg, pads, None, used)
}

/// lite.js instrumentFix's first half: an instrument track's devices with its instrument in
/// them (from its per-kind fields if they have none).
fn with_instrument(reg: &Reg, mut devices: Vec<Value>, saved: &Obj) -> Result<Vec<Value>, Error> {
    if top_instrument(reg, &devices).is_some() {
        return Ok(devices);
    }
    let kind = saved
        .get("instrumentKind")
        .and_then(Value::as_str)
        .unwrap_or("synth")
        .to_string();
    let mut used = all_ids(&devices);
    let inst = if kind == "drums" {
        let pads: Vec<Value> = match at(saved.get("drums"), "pads") {
            Some(Value::Arr(p)) => (0..PADS)
                .map(|i| p.get(i).cloned().unwrap_or_default())
                .collect(),
            _ => vec![Value::Null; PADS],
        };
        let mut norm = Vec::new();
        for p in &pads {
            norm.push(Value::Obj(reg.pad(Some(p))?));
        }
        drum_rack_from_pads(reg, &norm, &mut used)?
    } else {
        let k = if reg.s().inst_field(&kind).is_some() {
            kind
        } else {
            "synth".into()
        };
        let field = reg.s().inst_field(&k).unwrap_or("instrument").to_string();
        let st = reg.instrument(&k, saved.get(&field))?;
        let mut o = Obj::new();
        o.insert("id", fresh_id(&used, &k));
        o.insert("kind", k.as_str());
        o.insert("on", true);
        for (a, b) in st.as_obj().cloned().unwrap_or_default().iter() {
            o.insert(a.clone(), b.clone());
        }
        Value::Obj(o)
    };
    let end = devices
        .iter()
        .filter(|d| reg.s().is_midi_side(kind_of(d)))
        .count();
    devices.insert(end, inst);
    Ok(devices)
}

// ---- Sidechains ----

fn also_of(v: Option<&Value>) -> Value {
    Value::Arr(
        arr(v)
            .iter()
            .filter_map(|l| lane_or_null(Some(l)).map(Value::Num))
            .take(2)
            .collect(),
    )
}
/// The track-level sidechain, normalised (lite.js normTrackFields).
fn track_sidechain(v: Option<&Value>) -> Obj {
    let mut o = Obj::new();
    let lane = |k: &str| {
        lane_or_null(at(v, k))
            .map(Value::Num)
            .unwrap_or(Value::Null)
    };
    o.insert("comp", lane("comp"));
    o.insert("gate", lane("gate"));
    o.insert("compPre", truthy(at(v, "compPre")));
    o.insert("gatePre", truthy(at(v, "gatePre")));
    o.insert("compAlso", also_of(at(v, "compAlso")));
    o.insert("gateAlso", also_of(at(v, "gateAlso")));
    o
}
/// lite.js syncSidechains (changes both).
fn sync_sidechains(devices: &mut [Value], sc: &mut Obj) {
    for k in ["comp", "gate"] {
        let Some(d) = devices.iter_mut().find(|x| kind_of(x) == k) else {
            continue;
        };
        let Value::Obj(d) = d else { continue };
        if !truthy(d.get("sidechain")) {
            let mut from: Vec<Value> = Vec::new();
            if let Some(Value::Num(l)) = sc.get(k) {
                from.push(Value::Num(*l));
            }
            from.extend(arr(sc.get(&format!("{k}Also"))).iter().cloned());
            let mut x = Obj::new();
            x.insert("from", Value::Arr(from));
            x.insert(
                "pre",
                sc.get(&format!("{k}Pre")).cloned().unwrap_or_default(),
            );
            d.insert("sidechain", sidechain_of(Some(&Value::Obj(x))));
        }
        let from = arr(at(d.get("sidechain"), "from")).to_vec();
        sc.insert(k, from.first().cloned().unwrap_or(Value::Null));
        sc.insert(
            format!("{k}Also"),
            Value::Arr(from.iter().skip(1).cloned().collect()),
        );
        sc.insert(
            format!("{k}Pre"),
            at(d.get("sidechain"), "pre").cloned().unwrap_or_default(),
        );
    }
}

/// fixRoutes' rule for devices' sidechains: a track can't hear itself, nor a track that isn't
/// there.
fn fix_keys(reg: &Reg, devices: &[Value], lane: f64, count: usize) -> Vec<Value> {
    map_devices(devices, &mut |d| {
        if !reg.s().keyed(kind_of(d)) || !truthy(d.get("sidechain")) {
            return Some(d.clone());
        }
        let from = arr(at(d.get("sidechain"), "from"));
        let ok: Vec<Value> = from
            .iter()
            .filter(|l| matches!(l, Value::Num(x) if *x != lane && *x >= 0.0 && *x < count as f64))
            .cloned()
            .collect();
        if ok.len() == from.len() {
            return Some(d.clone());
        }
        let mut o = obj(d);
        let mut sc = obj(o.get("sidechain").unwrap_or(&Value::Null));
        sc.insert("from", Value::Arr(ok));
        o.insert("sidechain", Value::Obj(sc));
        Some(Value::Obj(o))
    })
}

// ---- Automation ----

fn is_dev_key(reg: &Reg, k: &str) -> bool {
    let Some(rest) = k.strip_prefix("dev:") else {
        return false;
    };
    let Some((id, field)) = rest.rsplit_once(':') else {
        return false;
    };
    if !is_id(Some(&s(id)))
        || field.is_empty()
        || field.len() > 32
        || !field.as_bytes()[0].is_ascii_alphabetic()
        || !field
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.')
    {
        return false;
    }
    let kind = id.split('-').next().unwrap_or("");
    reg.s().param(kind, field).is_some()
}
fn is_plug_key(k: &str) -> bool {
    let Some(rest) = k.strip_prefix("plug:") else {
        return false;
    };
    let Some((slot, id)) = rest.split_once(':') else {
        return false;
    };
    (slot == "-1" || (slot.len() == 1 && slot.as_bytes()[0].is_ascii_digit()))
        && !id.is_empty()
        && id.bytes().all(|c| c.is_ascii_digit())
}
/// lite.js automationOf (the points trusted) then migrateAutomation.
pub fn automation_of(reg: &Reg, saved: &Obj, devices: &[Value]) -> Obj {
    let mut keyed: Vec<(String, Value)> = Vec::new();
    for k in &reg.s().auto_keys {
        if let Some(v) = saved.get(k) {
            keyed.push((k.clone(), v.clone()));
        }
    }
    for (k, v) in saved.iter() {
        if !reg.s().auto_keys.contains(k) && (is_plug_key(k) || is_dev_key(reg, k)) {
            keyed.push((k.clone(), v.clone()));
        }
    }
    let mut out = Obj::new();
    for (k, v) in keyed {
        if arr(Some(&v)).is_empty() {
            continue;
        }
        let a = reg.s().automatable.iter().find(|a| a.0 == k);
        let d = a.and_then(|a| devices.iter().find(|d| kind_of(d) == a.1));
        let key = match (a, d) {
            (Some(a), Some(d)) => format!("dev:{}:{}", id_of(d), a.2),
            _ => k,
        };
        if !out.has(&key) {
            out.insert(key, v);
        }
    }
    out
}

// ---- Reading ----

/// The song's tracks' stored entries by lane (the first of each).
fn stored_tracks<'t>(tx: &'t Tx) -> Vec<(usize, f64, &'t Obj)> {
    let mut out: Vec<(usize, f64, &Obj)> = Vec::new();
    // The first entry for each lane (a set of lanes seen, -0 read as 0, so a long song is not
    // a compare of every pair).
    let mut seen = std::collections::HashSet::new();
    for (i, t) in arr(tx.room().get("tracks")).iter().enumerate() {
        if let (Some(l), Value::Obj(o)) = (is_int(t.get("lane")), t) {
            if seen.insert((l + 0.0).to_bits()) {
                out.push((i, l, o));
            }
        }
    }
    out
}
/// One lane's stored entry and its place in room.tracks (the first for that lane).
fn stored_track(tx: &Tx, lane: usize) -> Option<(usize, Obj)> {
    arr(tx.room().get("tracks"))
        .iter()
        .enumerate()
        .find_map(|(i, t)| match (is_int(t.get("lane")), t) {
            (Some(l), Value::Obj(o)) if l == lane as f64 => Some((i, o.clone())),
            _ => None,
        })
}

/// What a lane names.
pub fn who(lane: f64) -> Option<Who> {
    if lane.fract() != 0.0 || !lane.is_finite() {
        return None;
    }
    if lane == MASTER_LANE {
        return Some(Who::Master);
    }
    if lane >= RETURN_LANE && lane < RETURN_LANE + MAX_RETURNS as f64 {
        return Some(Who::Return((lane - RETURN_LANE) as usize));
    }
    (0.0..MAX_TRACKS)
        .contains(&lane)
        .then_some(Who::Track(lane as usize))
}

/// lite.js ownerOf: the owner on `lane`, None when there is none.
pub fn read(tx: &Tx, reg: &Reg, lane: f64) -> Result<Option<Owner>, Error> {
    match who(lane) {
        None => Ok(None),
        Some(Who::Track(l)) => read_track(tx, reg, l),
        Some(Who::Return(i)) => Ok(returns(tx, reg)?.into_iter().nth(i).map(|r| r.owner)),
        Some(Who::Master) => master(tx, reg).map(|m| Some(m.owner)),
    }
}

fn read_track(tx: &Tx, reg: &Reg, lane: usize) -> Result<Option<Owner>, Error> {
    let count = lite::track_count(tx.song());
    if lane >= count {
        return Ok(None);
    }
    let stored = stored_tracks(tx);
    let saved = stored
        .iter()
        .find(|x| x.1 == lane as f64)
        .map(|x| x.2.clone())
        .unwrap_or_default();
    let devices = track_devices(tx, reg, lane, count, &saved, &stored)?;
    let automation = automation_of(
        reg,
        &saved
            .get("automation")
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default(),
        &devices,
    );
    Ok(Some(Owner {
        who: Who::Track(lane),
        lane: lane as f64,
        devices,
        plugins: plugins_of(saved.get("plugins")),
        automation,
        instrument: if truthy(saved.get("instrument")) {
            saved.get("instrument").cloned().unwrap_or_default()
        } else {
            Value::Null
        },
        group: truthy(saved.get("group")),
    }))
}

/// tracksOf's devices for one track.
/// A saved track's devices as normTrack reads them (before tracksOf's routes and uids).
pub(super) fn saved_devices(reg: &Reg, saved: &Obj) -> Result<(Vec<Value>, Obj), Error> {
    let midi = truthy(saved.get("instrument")) && !truthy(saved.get("group"));
    let plugins = plugins_of(saved.get("plugins"));
    let mut devices = match saved.get("devices") {
        // devicesOf: what is saved is read again (racks made whole: an instrument older fields
        // made goes in as it came), its leaf devices trusted as saved.
        Some(Value::Arr(d)) => norm_devices(reg, d, false, midi, &plugins, d)?,
        _ => legacy_devices(reg, saved, false, midi, None, &plugins)?,
    };
    if midi {
        devices = with_instrument(reg, devices, saved)?;
    }
    let mut sc = track_sidechain(saved.get("sidechain"));
    sync_sidechains(&mut devices, &mut sc);
    Ok((devices, sc))
}

/// Every owner of devices as an engine plays them (tracksOf, returnsOf, masterOf), read without
/// a change: what a client syncing an engine reads (ripple-bridge). The tracks' devices come
/// without tracksOf's song-unique uids (nothing an engine plays depends on them).
pub struct SongOwners {
    pub tracks: Vec<Owner>,
    pub returns: Vec<Owner>,
    pub master: Owner,
    /// The master as saved (its fixed chain's `eq`, `comp`, `limiter` for masterOf).
    pub master_saved: Obj,
}

/// The song's owners ([`SongOwners`]), with the registry handed in ([`super::set_registry`]).
pub fn song_owners(song: &crate::Song) -> Result<SongOwners, Error> {
    let reg = Reg::get()?;
    let room = song.room();
    let count = lite::track_count(song);
    let mut saved_of: HashMap<usize, &Obj> = HashMap::new();
    for (i, t) in arr(room.get("tracks")).iter().enumerate() {
        let _ = i;
        if let (Some(l), Value::Obj(o)) = (is_int(t.get("lane")), t) {
            if l >= 0.0 && l.fract() == 0.0 {
                saved_of.entry(l as usize).or_insert(o);
            }
        }
    }
    let empty = Obj::new();
    let mut tracks = Vec::with_capacity(count);
    for lane in 0..count {
        let saved = saved_of.get(&lane).copied().unwrap_or(&empty);
        let (devices, mut sc) = saved_devices(&reg, saved)?;
        let mut devices = fix_keys(&reg, &devices, lane as f64, count);
        sync_sidechains(&mut devices, &mut sc);
        let automation = automation_of(
            &reg,
            &saved
                .get("automation")
                .and_then(Value::as_obj)
                .cloned()
                .unwrap_or_default(),
            &devices,
        );
        tracks.push(Owner {
            who: Who::Track(lane),
            lane: lane as f64,
            devices,
            plugins: plugins_of(saved.get("plugins")),
            automation,
            instrument: if truthy(saved.get("instrument")) {
                saved.get("instrument").cloned().unwrap_or_default()
            } else {
                Value::Null
            },
            group: truthy(saved.get("group")),
        });
    }
    let room_obj = room.as_obj().unwrap_or(&empty);
    let returns = returns_in(room_obj, &reg)?
        .into_iter()
        .map(|r| r.owner)
        .collect();
    let m = master_in(room_obj, &reg)?;
    Ok(SongOwners {
        tracks,
        returns,
        master: m.owner,
        master_saved: m.saved,
    })
}

fn track_devices(
    tx: &Tx,
    reg: &Reg,
    lane: usize,
    count: usize,
    saved: &Obj,
    stored: &[(usize, f64, &Obj)],
) -> Result<Vec<Value>, Error> {
    let (devices, mut sc) = saved_devices(reg, saved)?;
    let mut devices = fix_keys(reg, &devices, lane as f64, count);
    sync_sidechains(&mut devices, &mut sc);
    // Song-unique uids (uidsFix over the tracks, in lane order).
    let mut sorted: Vec<&(usize, f64, &Obj)> =
        stored.iter().filter(|x| x.1 < count as f64).collect();
    sorted.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut seen = HashSet::new();
    let mut mine = Vec::new();
    let mut have = false;
    for (_, l, t) in sorted {
        if *l as usize == lane {
            mine = keeps(&devices, &mut seen);
            have = true;
        } else if let Some(Value::Arr(d)) = t.get("devices") {
            keeps(d, &mut seen);
        }
    }
    if !have {
        // A track with nothing saved: its uids are seen after the earlier lanes' (none of its
        // own are kept).
        mine = vec![false; flat_devices(&devices).len()];
    }
    let _ = tx;
    Ok(fill_uids(&devices, &format!("t{lane}."), &mine, &mut seen))
}

// ---- Writing a track (setTrack) ----

fn base_devices(reg: &Reg) -> Result<Vec<Value>, Error> {
    let v = cached("baseDevices".into(), || {
        let mut d = legacy_devices(reg, &Obj::new(), false, false, None, &[])?;
        let mut sc = track_sidechain(None);
        sync_sidechains(&mut d, &mut sc);
        Ok(Value::Arr(d))
    })?;
    Ok(arr(Some(&v)).to_vec())
}

/// Normalises a new devices list as setTrack does (listOf, chainFix), trusting the devices it
/// was made from.
pub fn norm_devices(
    reg: &Reg,
    list: &[Value],
    wet: bool,
    midi: bool,
    plugins: &[Value],
    trusted: &[Value],
) -> Result<Vec<Value>, Error> {
    let mut n = Norm::new(reg, wet);
    let mut leaves = HashSet::new();
    for d in flat_devices(trusted) {
        if !reg.s().is_rack(kind_of(d)) {
            leaves.insert(d.to_json());
        }
    }
    n.trusted = leaves;
    let out = n.list(Some(&Value::Arr(list.to_vec())), 0)?;
    Ok(chain_fix(reg, out, midi, plugins))
}

fn write_track(
    tx: &mut Tx,
    reg: &Reg,
    o: &Owner,
    lane: usize,
    e: Edit,
    now: f64,
) -> Result<(), Error> {
    write_track_as(tx, reg, lane, None, e, o.devices.clone(), now)
}

/// A track's saved entry (nothing saved: an empty one).
pub(super) fn saved_track(tx: &Tx, lane: usize) -> Obj {
    stored_track(tx, lane).map(|x| x.1).unwrap_or_default()
}

/// setTrack: the track written from `saved` (its saved entry when None; the instrument
/// commands' merged one) and the edit, with `trusted` the devices the edit's were made from.
pub(super) fn write_track_as(
    tx: &mut Tx,
    reg: &Reg,
    lane: usize,
    saved: Option<Obj>,
    e: Edit,
    trusted: Vec<Value>,
    now: f64,
) -> Result<(), Error> {
    let at = stored_track(tx, lane);
    let saved = saved.unwrap_or_else(|| at.as_ref().map(|x| x.1.clone()).unwrap_or_default());
    let at = at.map(|x| x.0);
    let sch = reg.s();
    let plugins = match &e.plugins {
        Some(p) => plugins_of(Some(&Value::Arr(p.clone()))),
        None => plugins_of(saved.get("plugins")),
    };
    let midi = truthy(saved.get("instrument")) && !truthy(saved.get("group"));
    // setTrack without new devices keeps the saved ones (normCached's: no uids filled in).
    let (list, trusted) = match e.devices.clone() {
        Some(d) => (d, trusted),
        None => {
            let d = saved_devices(reg, &saved)?.0;
            (d.clone(), d)
        }
    };
    let mut devices = norm_devices(reg, &list, false, midi, &plugins, &trusted)?;
    let mut derived: Vec<(String, Value)> = legacy_of(reg, &devices, &saved, false)?;
    let mut instrument = if truthy(saved.get("instrument")) {
        saved.get("instrument").cloned().unwrap_or_default()
    } else {
        Value::Null
    };
    if midi {
        devices = with_instrument(reg, devices, &saved)?;
        let f = instrument_fields(reg, top_instrument(reg, &devices))?;
        for (k, v) in f {
            if k == "instrument" {
                instrument = v;
            } else {
                derived.push((k, v));
            }
        }
    }
    derived.push(("instrument".into(), instrument));
    let auto = e.automation.clone().unwrap_or_else(|| {
        saved
            .get("automation")
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default()
    });
    derived.push((
        "automation".into(),
        Value::Obj(automation_of(reg, &auto, &devices)),
    ));
    let mut sc = track_sidechain(saved.get("sidechain"));
    sync_sidechains(&mut devices, &mut sc);
    derived.push(("sidechain".into(), Value::Obj(sc)));
    derived.push(("plugins".into(), Value::Arr(plugins)));
    derived.push(("devices".into(), Value::Arr(devices)));
    // What setTrack keeps: each field that differs from a new track's.
    let base = |k: &str| -> Result<Value, Error> {
        Ok(match k {
            "chain" => strs(&["plugins".into(), "eq".into(), "comp".into()]),
            "midiChain" | "plugins" => Value::Arr(Vec::new()),
            "automation" => Value::Obj(Obj::new()),
            "sidechain" => Value::Obj(track_sidechain(None)),
            "instrument" => Value::Null,
            "instrumentKind" => s("synth"),
            "devices" => Value::Arr(base_devices(reg)?),
            k if sch.legacy.iter().any(|x| x == k) || sch.midi_fx.iter().any(|x| x == k) => {
                default_settings(reg, k, false)?
            }
            k => match sch.instruments.iter().find(|i| i.field == k) {
                Some(i) => default_instrument(reg, &i.key)?,
                None => Value::Null,
            },
        })
    };
    let mut next = Obj::new();
    next.insert("lane", lane as f64);
    for k in &sch.track_keys {
        if let Some((_, v)) = derived.iter().find(|x| &x.0 == k) {
            if *v != base(k)? {
                next.insert(k.clone(), v.clone());
            }
        } else if let Some(v) = crate::tracks::stored_field(k, &saved, lane) {
            next.insert(k.clone(), v);
        }
    }
    // Fields a track doesn't know (a newer app's) are kept.
    for (k, v) in saved.iter() {
        if k != "lane" && !sch.track_keys.contains(k) {
            next.insert(k.clone(), v.clone());
        }
    }
    put_track(tx, lane, at, next)?;
    tx.touch(now)
}

/// Puts a track's saved entry in its place in room.tracks (by lane), or takes it out when it
/// holds nothing but its lane.
fn put_track(tx: &mut Tx, lane: usize, at: Option<usize>, next: Obj) -> Result<(), Error> {
    let empty = next.len() <= 1;
    let path: Vec<Seg> = vec!["tracks".into()];
    if !matches!(tx.room().get("tracks"), Some(Value::Arr(_))) {
        if !empty {
            tx.put(
                Root::Room,
                &[],
                "tracks",
                Value::Arr(vec![Value::Obj(next)]),
            )?;
        } else {
            tx.put(Root::Room, &[], "tracks", Value::Arr(Vec::new()))?;
        }
        return Ok(());
    }
    let tracks = arr(tx.room().get("tracks"));
    let dup = tracks
        .iter()
        .filter(|t| t.get("lane") == Some(&Value::Num(lane as f64)))
        .count();
    let sorted = tracks
        .windows(2)
        .all(|w| num(w[0].get("lane"), f64::NAN) <= num(w[1].get("lane"), f64::NAN));
    if dup <= 1 && sorted {
        // Only the entry that changes is read (the list may be long).
        let was = at.and_then(|i| tracks.get(i).cloned());
        let ins = tracks
            .iter()
            .position(|t| num(t.get("lane"), f64::NAN) > lane as f64)
            .unwrap_or(tracks.len());
        match (at, empty) {
            (Some(i), true) => tx.arr_del(Root::Room, &path, i)?,
            (Some(i), false) => {
                let mut p = path.clone();
                p.push(Seg::Idx(i));
                sync_value(
                    tx,
                    Root::Room,
                    &p,
                    &was.unwrap_or_default(),
                    &Value::Obj(next),
                )?;
            }
            (None, true) => {}
            (None, false) => tx.arr_ins(Root::Room, &path, ins, Value::Obj(next))?,
        }
        return Ok(());
    }
    // As setTrack writes it: the others, this one, sorted by lane.
    let mut list: Vec<Value> = tracks
        .iter()
        .filter(|t| t.get("lane") != Some(&Value::Num(lane as f64)))
        .cloned()
        .collect();
    if !empty {
        list.push(Value::Obj(next));
    }
    list.sort_by(|a, b| {
        let d = num(a.get("lane"), f64::NAN) - num(b.get("lane"), f64::NAN);
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    tx.put(Root::Room, &[], "tracks", Value::Arr(list))
}

/// Makes the value at root/path `new` in as few edits as it takes (each field or entry that
/// changed; a whole value where keys moved).
pub fn sync_value(
    tx: &mut Tx,
    root: Root,
    path: &[Seg],
    old: &Value,
    new: &Value,
) -> Result<(), Error> {
    if old == new {
        return Ok(());
    }
    match (old, new) {
        (Value::Obj(a), Value::Obj(b)) => {
            // The keys as dels and puts would leave them, which must be the new order.
            let mut sim: Vec<&String> = a.keys().filter(|k| b.has(k)).collect();
            sim.extend(b.keys().filter(|k| !a.has(k)));
            if sim.iter().copied().eq(b.keys()) {
                for k in a.keys() {
                    if !b.has(k) {
                        tx.del(root, path, k)?;
                    }
                }
                for (k, v) in b.iter() {
                    match a.get(k) {
                        Some(w) => {
                            let mut p = path.to_vec();
                            p.push(Seg::Key(k.clone()));
                            sync_value(tx, root, &p, w, v)?;
                        }
                        None => tx.put(root, path, k, v.clone())?,
                    }
                }
                return Ok(());
            }
        }
        (Value::Arr(a), Value::Arr(b)) if a.len() == b.len() => {
            for (i, (w, v)) in a.iter().zip(b.iter()).enumerate() {
                let mut p = path.to_vec();
                p.push(Seg::Idx(i));
                sync_value(tx, root, &p, w, v)?;
            }
            return Ok(());
        }
        _ => {}
    }
    let Some((last, head)) = path.split_last() else {
        return tx.set_root(root, new.clone());
    };
    match last {
        Seg::Key(k) => tx.put(root, head, k, new.clone()),
        Seg::Idx(i) => tx.arr_set(root, head, *i, new.clone()),
    }
}

// ---- Returns ----

const RETURN_FIELDS: [&str; 15] = [
    "eq",
    "comp",
    "saturator",
    "gate",
    "utility",
    "reverb",
    "delay",
    "autoFilter",
    "chorus",
    "phaser",
    "multiband",
    "glue",
    "limiter",
    "eq8",
    "redux",
];
const RETURN_COLORS: [&str; 8] = [
    "#7d8cff", "#5ee3a1", "#ffb547", "#ff7ac6", "#46d1e0", "#b77dff", "#ff6b6b", "#f5e663",
];

pub struct Ret {
    pub owner: Owner,
    /// normReturn's fields, without what is worked out from its place.
    pub fields: Obj,
}

fn trimmed(v: Option<&Value>) -> Option<String> {
    let Some(Value::Str(x)) = v else { return None };
    let t = x.trim_matches(crate::js::is_space);
    (!t.is_empty()).then(|| slice16(t, 60))
}

/// lite.js returnsOf (each normReturn, then their uids).
pub fn returns(tx: &Tx, reg: &Reg) -> Result<Vec<Ret>, Error> {
    returns_in(tx.room(), reg)
}

/// [`returns`] of a song, read without a change (a client's return rows: the native UI).
pub fn song_returns(song: &crate::Song) -> Result<Vec<Ret>, Error> {
    let empty = Obj::new();
    returns_in(song.room().as_obj().unwrap_or(&empty), &Reg::get()?)
}

/// [`returns`] of a room.
fn returns_in(room: &Obj, reg: &Reg) -> Result<Vec<Ret>, Error> {
    let saved: Vec<Value> = match room.get("returns") {
        Some(Value::Arr(r)) => r.iter().take(MAX_RETURNS).cloned().collect(),
        _ => vec![Value::Obj(Obj::new()), Value::Obj(Obj::new())],
    };
    let mut out = Vec::new();
    for (i, x) in saved.iter().enumerate() {
        out.push(ret_of(reg, i, x)?);
    }
    let mut seen = HashSet::new();
    let ks: Vec<Vec<bool>> = out
        .iter()
        .map(|r| keeps(&r.owner.devices, &mut seen))
        .collect();
    for (i, r) in out.iter_mut().enumerate() {
        r.owner.devices = fill_uids(&r.owner.devices, &format!("r{i}."), &ks[i], &mut seen);
    }
    Ok(out)
}

/// lite.js normReturn: return `i` as saved in `x` (without returnsOf's uids).
pub(crate) fn ret_of(reg: &Reg, i: usize, x: &Value) -> Result<Ret, Error> {
    let keys = &reg.s().return_keys;
    let xo = x.as_obj().cloned().unwrap_or_default();
    let chain = chain_of(reg, xo.get("chain"), Some(i));
    let mut f = Obj::new();
    let fx = chain.iter().find_map(|k| match k.as_str() {
        "reverb" => Some("Reverb"),
        "delay" => Some("Delay"),
        _ => None,
    });
    f.insert(
        "name",
        trimmed(xo.get("name")).unwrap_or_else(|| fx.unwrap_or("Return").into()),
    );
    f.insert(
        "color",
        match xo.get("color") {
            Some(Value::Str(c)) if !c.is_empty() => s(c),
            _ => s(RETURN_COLORS[i % RETURN_COLORS.len()]),
        },
    );
    f.insert("gain", clamp(num(xo.get("gain"), 1.0), 0.0, 4.0));
    f.insert("pan", clamp(num(xo.get("pan"), 0.0), -1.0, 1.0));
    f.insert("mute", truthy(xo.get("mute")));
    f.insert("solo", truthy(xo.get("solo")));
    let sends = xo.get("sends").and_then(Value::as_arr);
    f.insert(
        "sends",
        Value::Arr(
            (0..keys.len())
                .map(|j| {
                    let v = clamp(
                        num(
                            Some(sends.and_then(|a| a.get(j)).unwrap_or(&Value::Num(0.0))),
                            0.0,
                        ),
                        0.0,
                        1.0,
                    );
                    Value::Num(if j > i { v } else { 0.0 })
                })
                .collect(),
        ),
    );
    let pres = xo.get("sendsPre").and_then(Value::as_arr);
    f.insert(
        "sendsPre",
        Value::Arr(
            (0..keys.len())
                .map(|j| Value::Bool(truthy(pres.and_then(|a| a.get(j)))))
                .collect(),
        ),
    );
    for k in RETURN_FIELDS {
        let v = match xo.get(k) {
            Some(x) if !x.is_null() => Value::Obj(reg.settings(k, Some(x), true)?),
            _ => default_settings(reg, k, true)?,
        };
        f.insert(k, v);
    }
    f.insert("chain", strs(&chain));
    let plugins = plugins_of(xo.get("plugins"));
    f.insert("plugins", Value::Arr(plugins.clone()));
    let xfade = match xo.get("xfade") {
        Some(Value::Str(x)) if x == "A" || x == "B" => s(x),
        _ => Value::Null,
    };
    f.insert("xfade", xfade);
    f.insert(
        "extOut",
        is_int(xo.get("extOut"))
            .filter(|v| *v >= 1.0 && *v <= 8.0)
            .unwrap_or(0.0),
    );
    // Track Delay, as a track's (M30: lite.js normReturnFields).
    f.insert(
        "trackDelay",
        crate::cmd::trackdelay::delay_of(xo.get("trackDelay")),
    );
    let devices = match xo.get("devices") {
        Some(Value::Arr(d)) => d.clone(),
        _ => legacy_devices(reg, &xo, true, false, Some(i), &plugins)?,
    };
    for (k, v) in legacy_of(reg, &devices, &xo, true)? {
        if f.has(&k) {
            f.insert(k, v);
        }
    }
    let automation = automation_of(
        reg,
        &xo.get("automation")
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default(),
        &devices,
    );
    Ok(Ret {
        owner: Owner {
            who: Who::Return(i),
            lane: RETURN_LANE + i as f64,
            devices,
            plugins,
            automation,
            instrument: Value::Null,
            group: false,
        },
        fields: f,
    })
}

/// lite.js storedReturn.
pub(crate) fn stored_return(reg: &Reg, r: &Ret) -> Result<Value, Error> {
    let mut o = Obj::new();
    for (k, v) in r.fields.iter() {
        match k.as_str() {
            "xfade" if v.is_null() => {}
            "extOut" if !truthy(Some(v)) => {}
            "trackDelay" if !truthy(Some(v)) => {}
            "autoFilter" | "chorus" | "phaser" | "multiband" | "glue" | "limiter" | "eq8"
            | "redux"
                if *v == default_settings(reg, k, false)? => {}
            _ => {
                o.insert(k.clone(), v.clone());
            }
        }
    }
    o.insert("devices", Value::Arr(r.owner.devices.clone()));
    if !r.owner.automation.is_empty() {
        o.insert("automation", Value::Obj(r.owner.automation.clone()));
    }
    Ok(Value::Obj(o))
}

fn write_return(
    tx: &mut Tx,
    reg: &Reg,
    o: &Owner,
    index: usize,
    e: Edit,
    now: f64,
) -> Result<(), Error> {
    let mut list = returns(tx, reg)?;
    let Some(r) = list.get_mut(index) else {
        return Ok(());
    };
    let devices = e.devices.clone().unwrap_or_else(|| o.devices.clone());
    let plugins = match &e.plugins {
        Some(p) => plugins_of(Some(&Value::Arr(p.clone()))),
        None => r.owner.plugins.clone(),
    };
    let devices = norm_devices(reg, &devices, true, false, &plugins, &o.devices)?;
    let saved = r.fields.clone();
    for (k, v) in legacy_of(reg, &devices, &saved, true)? {
        if r.fields.has(&k) {
            r.fields.insert(k, v);
        }
    }
    r.fields.insert("plugins", Value::Arr(plugins.clone()));
    r.owner.plugins = plugins;
    let auto = e
        .automation
        .clone()
        .unwrap_or_else(|| r.owner.automation.clone());
    r.owner.automation = automation_of(reg, &auto, &devices);
    r.owner.devices = devices;
    let from: Vec<Option<usize>> = (0..list.len()).map(Some).collect();
    write_returns(tx, reg, &list, &from, now)
}

/// Fields of a saved return that lite.js works out from its place or drops (normReturn): not
/// kept as fields no app here knows.
const RETURN_WORKED_OUT: [&str; 14] = [
    "devices",
    "automation",
    "index",
    "key",
    "lane",
    "ret",
    "output",
    "sidechain",
    "instrument",
    "group",
    "input",
    "midiFrom",
    "midiTo",
    "midiChain",
];

/// lite.js writeReturns: the returns `list` saved (storedReturn each). `from[j]`: which saved
/// return the j-th was (None: a new one), whose fields no app here knows are kept after the
/// rest (lite.js drops them).
pub(crate) fn write_returns(
    tx: &mut Tx,
    reg: &Reg,
    list: &[Ret],
    from: &[Option<usize>],
    now: f64,
) -> Result<(), Error> {
    let saved = arr(tx.room().get("returns")).to_vec();
    let mut out = Vec::new();
    for (j, r) in list.iter().enumerate() {
        let Value::Obj(mut o) = stored_return(reg, r)? else {
            unreachable!("storedReturn is an object")
        };
        if let Some(Value::Obj(x)) = from.get(j).copied().flatten().and_then(|i| saved.get(i)) {
            for (k, v) in x.iter() {
                let known = r.fields.has(k)
                    || RETURN_WORKED_OUT.contains(&k.as_str())
                    || reg.s().midi_fx.contains(k);
                if !known && !o.has(k) {
                    o.insert(k.clone(), v.clone());
                }
            }
        }
        out.push(Value::Obj(o));
    }
    let new = Value::Arr(out);
    match tx.room().get("returns").cloned() {
        Some(old) => sync_value(tx, Root::Room, &["returns".into()], &old, &new)?,
        None => tx.put(Root::Room, &[], "returns", new)?,
    }
    tx.touch(now)
}

// ---- The master ----

pub struct Master {
    pub owner: Owner,
    pub saved: Obj,
}

/// lite.js limiterOf (the master's).
fn limiter_of(l: Option<&Value>) -> Value {
    let mut o = Obj::new();
    o.insert("on", truthy(at(l, "on")));
    o.insert("gain", clamp(num(at(l, "gain"), 0.0), 0.0, 24.0));
    o.insert("ceiling", clamp(num(at(l, "ceiling"), -1.0), -12.0, 0.0));
    o.insert("release", clamp(num(at(l, "release"), 100.0), 1.0, 1000.0));
    Value::Obj(o)
}

pub fn master(tx: &Tx, reg: &Reg) -> Result<Master, Error> {
    master_in(tx.room(), reg)
}

/// [`master`] of a song, read without a change (a client's master row: the native UI).
pub fn song_master(song: &crate::Song) -> Result<Master, Error> {
    let empty = Obj::new();
    master_in(song.room().as_obj().unwrap_or(&empty), &Reg::get()?)
}

/// [`master`] of a room.
fn master_in(room: &Obj, reg: &Reg) -> Result<Master, Error> {
    let saved = room
        .get("master")
        .and_then(Value::as_obj)
        .cloned()
        .unwrap_or_default();
    let devices = match saved.get("devices") {
        Some(Value::Arr(d)) => d.clone(),
        _ => {
            let mut glue = Obj::new();
            for (k, v) in [
                ("threshold", -12.0),
                ("ratio", 2.0),
                ("attack", 10.0),
                ("release", 200.0),
                ("knee", 6.0),
                ("makeup", 0.0),
            ] {
                glue.insert(k, v);
            }
            if let Some(Value::Obj(c)) = saved.get("comp") {
                for (k, v) in c.iter() {
                    glue.insert(k.clone(), v.clone());
                }
            }
            let mk = |k: &str, st: Obj| {
                let mut o = Obj::new();
                o.insert("id", k);
                o.insert("kind", k);
                for (a, b) in st.iter() {
                    o.insert(a.clone(), b.clone());
                }
                Value::Obj(o)
            };
            vec![
                mk("eq", reg.settings("eq", saved.get("eq"), false)?),
                mk(
                    "comp",
                    reg.settings("comp", Some(&Value::Obj(glue)), false)?,
                ),
                mk("limiter", obj(&limiter_of(saved.get("limiter")))),
            ]
        }
    };
    let mut seen = HashSet::new();
    let k = keeps(&devices, &mut seen);
    let devices = fill_uids(&devices, "m.", &k, &mut seen);
    Ok(Master {
        owner: Owner {
            who: Who::Master,
            lane: MASTER_LANE,
            devices,
            plugins: Vec::new(),
            automation: Obj::new(),
            instrument: Value::Null,
            group: false,
        },
        saved,
    })
}

fn write_master(tx: &mut Tx, reg: &Reg, o: &Owner, e: Edit, now: f64) -> Result<(), Error> {
    let m = master(tx, reg)?;
    let mut next = m.saved.clone();
    let list = e.devices.clone().unwrap_or_else(|| o.devices.clone());
    let devices = norm_devices(reg, &list, false, false, &[], &o.devices)?;
    master_devices(&mut next, devices);
    put_master(tx, next, now)
}

/// setMaster's devices written into the saved master `next`, with the fixed chain's fields
/// (`eq`, `comp`, `limiter`) from the first device of each kind.
pub(crate) fn master_devices(next: &mut Obj, devices: Vec<Value>) {
    next.insert("devices", Value::Arr(devices.clone()));
    for k in ["eq", "comp", "limiter"] {
        if let Some(d) = devices.iter().find(|d| kind_of(d) == k) {
            let v = if k == "limiter" {
                limiter_of(Some(d))
            } else {
                strip(d, &["id", "kind", "uid", "sidechain"])
            };
            next.insert(k, v);
        }
    }
}

/// The saved master made `next` (updateRoom's `{ master }`), field by field.
pub(crate) fn put_master(tx: &mut Tx, next: Obj, now: f64) -> Result<(), Error> {
    let new = Value::Obj(next);
    match tx.room().get("master").cloned() {
        Some(old) => sync_value(tx, Root::Room, &["master".into()], &old, &new)?,
        None => tx.put(Root::Room, &[], "master", new)?,
    }
    tx.touch(now)
}

/// Writes an owner's devices (and automation, plug-ins) back as setTrack, setReturn or
/// setMaster does.
pub fn write(tx: &mut Tx, reg: &Reg, o: &Owner, e: Edit, now: f64) -> Result<(), Error> {
    match o.who {
        Who::Track(l) => write_track(tx, reg, o, l, e, now),
        Who::Return(i) => write_return(tx, reg, o, i, e, now),
        Who::Master => write_master(tx, reg, o, e, now),
    }
}

#[allow(dead_code)]
fn _uses(_: &HashMap<String, Value>) {}
