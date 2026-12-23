//! An owner's device chain as the engine takes it: core/lite.js devicesMessage (with
//! deviceFloats, chainLayoutFloats, instrumentSlots, sidechainsOf and DeviceSlots) ported. The
//! devices are ripple-song's reading of the song (`ripple_song::devices::song_owners`: tracksOf,
//! returnsOf, masterOf), the kinds' codes and layouts the page registry's
//! ([`crate::registry`]).

use crate::registry::{data, Field, KindData};
use ripple_song::js::{clamp, finite, to_number, truthy};
use ripple_song::json::{Obj, Value};
use serde_json::{json, Value as J};
use std::collections::{HashMap, HashSet};

/// Engine device slots per owner (core/lite.js DEVICE_SLOTS).
pub const DEVICE_SLOTS: usize = 64;
/// A VST3 insert's entry in an order (INSERT_BASE + its slot).
pub const INSERT_BASE: i64 = 0x8000;
/// Inserts an owner has (INSERTS).
pub const INSERTS: usize = 4;
/// Macros a rack has, and mappings it sends (MACROS, MACRO_MAPS).
pub const MACROS: usize = 32;
pub const MACRO_MAPS: usize = 64;
/// Chains a plain Audio Effect Rack sends (RACK_CHAINS).
pub const RACK_CHAINS: usize = 8;
/// A Drum Rack chain's sends (DRUM_RETURNS).
pub const DRUM_RETURNS: usize = 6;
/// A rack chain's first lane and the lanes a track's rack has (CHAIN_LANE, CHAINS_PER_TRACK).
pub const CHAIN_LANE: usize = 0x10000;
pub const CHAINS_PER_TRACK: usize = 128;
/// The first pad's note (FIRST_PAD).
pub const FIRST_PAD: f64 = 36.0;
/// An owner's sidechains and the tracks each hears (SIDECHAINS, KEY_SOURCES).
pub const SIDECHAINS: usize = 4;
pub const KEY_SOURCES: usize = 3;
/// The automation code of the first device parameter (UNIT_PARAMS_AT) and numbers a device has
/// (DEVICE_FLOATS).
pub const UNIT_PARAMS_AT: usize = 0x10000;
pub const DEVICE_FLOATS: usize = 96;
/// The engine's probes for meters (sound4.js PROBES) and a Shaper's points (SHAPER_POINTS).
pub const PROBES: u32 = 16;
pub const SHAPER_POINTS: usize = 16;

/// A rack chain's lane (core/lite.js chainLane).
pub fn chain_lane(lane: usize, c: usize) -> usize {
    CHAIN_LANE + lane * CHAINS_PER_TRACK + c
}

fn kind_of(d: &Value) -> &str {
    d.get("kind").and_then(Value::as_str).unwrap_or("")
}
fn id_of(d: &Value) -> &str {
    d.get("id").and_then(Value::as_str).unwrap_or("")
}
fn list(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_arr).map(Vec::as_slice).unwrap_or(&[])
}
fn num(v: Option<&Value>, d: f64) -> f64 {
    finite(v, d)
}

pub fn is_rack(kind: &str) -> bool {
    matches!(kind, "rack" | "instrumentRack" | "drumRack" | "midiRack")
}
pub fn is_chain_rack(kind: &str) -> bool {
    matches!(kind, "instrumentRack" | "drumRack" | "midiRack")
}
pub fn is_plain_instrument(kind: &str) -> bool {
    data().schema.plain.iter().any(|k| k == kind)
}
fn is_instrument_kind(kind: &str) -> bool {
    is_plain_instrument(kind) || kind == "instrumentRack" || kind == "drumRack"
}
fn is_modulator(kind: &str) -> bool {
    data().schema.is_modulator(kind)
}
fn keyed_kind(kind: &str) -> bool {
    data().schema.keyed(kind)
}

/// core/lite.js subChains: a rack's chains (a Drum Rack's returns after them).
pub fn sub_chains(d: &Value) -> Vec<&Value> {
    let mut out: Vec<&Value> = list(d.get("chains")).iter().collect();
    if kind_of(d) == "drumRack" {
        out.extend(list(d.get("returns")));
    }
    out
}

/// core/lite.js flatDevices: every device, racks' too (each rack before what it holds),
/// plug-ins left out.
pub fn flat_devices(l: &[Value]) -> Vec<&Value> {
    fn walk<'v>(l: &'v [Value], plugins: bool, out: &mut Vec<&'v Value>) {
        for d in l {
            if kind_of(d) == "plugin" && !plugins {
                continue;
            }
            out.push(d);
            if is_rack(kind_of(d)) {
                for c in sub_chains(d) {
                    walk(list(c.get("devices")), plugins, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(l, false, &mut out);
    out
}
/// keyableDevices: the same with the plug-ins' entries in their places.
fn keyable_devices(l: &[Value]) -> Vec<&Value> {
    fn walk<'v>(l: &'v [Value], out: &mut Vec<&'v Value>) {
        for d in l {
            out.push(d);
            if is_rack(kind_of(d)) {
                for c in sub_chains(d) {
                    walk(list(c.get("devices")), out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(l, &mut out);
    out
}
/// allPlugins: every plug-in entry, inside racks too.
pub fn all_plugins(l: &[Value]) -> Vec<&Value> {
    fn walk<'v>(l: &'v [Value], out: &mut Vec<&'v Value>) {
        for d in l {
            if kind_of(d) == "plugin" {
                out.push(d);
            } else if is_rack(kind_of(d)) {
                for c in sub_chains(d) {
                    walk(list(c.get("devices")), out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(l, &mut out);
    out
}
/// findDevice.
pub fn find_device<'v>(l: &'v [Value], id: &str) -> Option<&'v Value> {
    flat_devices(l)
        .into_iter()
        .find(|d| id_of(d) == id)
        .or_else(|| l.iter().find(|d| id_of(d) == id))
}
/// topInstrument: the first instrument of a chain (not a Drum Sampler).
pub fn top_instrument(l: &[Value]) -> Option<&Value> {
    l.iter()
        .find(|d| is_instrument_kind(kind_of(d)) && kind_of(d) != "drumSampler")
}
/// chainInstrument: a chain's instrument (its first device, a plain instrument).
pub fn chain_instrument(c: &Value) -> Option<&Value> {
    list(c.get("devices"))
        .first()
        .filter(|d| is_plain_instrument(kind_of(d)))
}

/// listens: a keyed device that hears another track (a Vocoder only with an external carrier).
fn listens(d: &Value) -> bool {
    keyed_kind(kind_of(d))
        && (kind_of(d) != "vocoder" || d.get("carrier").and_then(Value::as_str) == Some("external"))
}
/// sidechainsOf: the devices that listen to other tracks, in chain order (at most SIDECHAINS).
pub fn sidechains_of(l: &[Value]) -> Vec<&Value> {
    keyable_devices(l)
        .into_iter()
        .filter(|d| {
            listens(d)
                && d.get("sidechain")
                    .map(|s| !list(s.get("from")).is_empty())
                    .unwrap_or(false)
        })
        .take(SIDECHAINS)
        .collect()
}
/// routeOf's keys and keyTaps for an owner's devices.
pub fn route_keys(l: &[Value]) -> (Vec<Vec<i64>>, Vec<u32>) {
    let used = sidechains_of(l);
    let keys: Vec<Vec<i64>> = (0..SIDECHAINS)
        .map(|i| {
            (0..KEY_SOURCES)
                .map(|j| {
                    used.get(i)
                        .and_then(|d| list(d.get("sidechain").and_then(|s| s.get("from"))).get(j))
                        .map(|v| to_number(Some(v)) as i64)
                        .unwrap_or(-1)
                })
                .collect()
        })
        .collect();
    let taps = (0..SIDECHAINS)
        .map(|i| {
            if used
                .get(i)
                .is_some_and(|d| truthy(d.get("sidechain").and_then(|s| s.get("pre"))))
            {
                1
            } else {
                2
            }
        })
        .collect();
    (keys, taps)
}

/// The engine slot of each device of one owner, kept while the device lives (DeviceSlots), so
/// a device keeps its state when the chain changes around it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceSlots {
    map: HashMap<String, usize>,
    pinned: HashMap<String, usize>,
    /// The meters' probes (sound4.js keepProbes): id → probe.
    probes: HashMap<String, u32>,
}

impl DeviceSlots {
    fn keep(&mut self, ids: &[&str]) {
        let live: HashSet<&str> = ids.iter().copied().collect();
        self.map.retain(|k, _| live.contains(k.as_str()));
        let mut used: HashSet<usize> = self.map.values().copied().collect();
        for id in ids {
            if self.map.contains_key(*id) {
                continue;
            }
            let mut s = 0;
            while used.contains(&s) {
                s += 1;
            }
            if s >= DEVICE_SLOTS {
                continue;
            }
            self.map.insert(id.to_string(), s);
            used.insert(s);
        }
    }
    pub fn slot(&self, id: &str) -> Option<usize> {
        self.map.get(id).or_else(|| self.pinned.get(id)).copied()
    }
    /// The probe a Spectrum or Tuner device was given.
    pub fn probe(&self, id: &str) -> Option<u32> {
        self.probes.get(id).copied()
    }
    /// The slots by id, in order (tests compare memories).
    pub fn sorted(&self) -> Vec<(String, usize)> {
        let mut v: Vec<(String, usize)> = self
            .map
            .iter()
            .chain(self.pinned.iter())
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        v.sort();
        v
    }
}

/// The probes in use across every owner (sound4.js probeUsed).
#[derive(Default)]
pub struct Probes(HashSet<u32>, pub crate::external::Board);

fn keep_probes(slots: &mut DeviceSlots, used: &mut Probes, ids: &[&str]) {
    let live: HashSet<&str> = ids.iter().copied().collect();
    let gone: Vec<String> = slots
        .probes
        .keys()
        .filter(|k| !live.contains(k.as_str()))
        .cloned()
        .collect();
    for id in gone {
        if let Some(p) = slots.probes.remove(&id) {
            used.0.remove(&p);
        }
    }
    for id in ids {
        if slots.probes.contains_key(*id) {
            continue;
        }
        let mut p = 1;
        while used.0.contains(&p) && p <= PROBES {
            p += 1;
        }
        if p > PROBES {
            continue;
        }
        slots.probes.insert(id.to_string(), p);
        used.0.insert(p);
    }
}

/// instrumentSlots: where each built-in instrument's parameters' holder sits (the owner's own
/// at DEVICE_SLOTS, an Instrument or Drum Rack's chain c's at DEVICE_SLOTS + 1 + c).
fn instrument_slots(l: &[Value]) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    if let Some(top) = top_instrument(l) {
        if is_plain_instrument(kind_of(top)) {
            out.insert(id_of(top).to_string(), DEVICE_SLOTS);
        } else if is_chain_rack(kind_of(top)) {
            for (i, c) in list(top.get("chains")).iter().enumerate() {
                if let Some(d) = chain_instrument(c) {
                    if i < CHAINS_PER_TRACK {
                        out.insert(id_of(d).to_string(), DEVICE_SLOTS + 1 + i);
                    }
                }
            }
        }
    }
    out
}

/// What a device's numbers need beyond the device (song.js devCtxOf): the clip scale a
/// following Scale takes, and which of each device's parameters are automated.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevCtx {
    /// (root, mode) of the track's first MIDI clip with a scale on.
    pub clip_scale: Option<(f64, String)>,
    pub automated: HashMap<String, HashSet<String>>,
}

impl DevCtx {
    /// From an owner's automation keys (`dev:<id>:<field>`).
    pub fn of(automation: &Obj, clip_scale: Option<(f64, String)>) -> DevCtx {
        let mut automated: HashMap<String, HashSet<String>> = HashMap::new();
        for k in automation.keys() {
            if let Some((id, field)) = dev_of_key(k) {
                automated.entry(id).or_default().insert(field);
            }
        }
        DevCtx {
            clip_scale,
            automated,
        }
    }
    /// What changes when it changes (engine.js devices's sig).
    pub fn sig(&self) -> String {
        let mut a: Vec<String> = self
            .automated
            .iter()
            .map(|(id, f)| {
                let mut f: Vec<&String> = f.iter().collect();
                f.sort();
                format!("{id}:{f:?}")
            })
            .collect();
        a.sort();
        format!("{:?}|{a:?}", self.clip_scale)
    }
}

/// devOfKey: a device automation key's device id and field.
pub fn dev_of_key(key: &str) -> Option<(String, String)> {
    let rest = key.strip_prefix("dev:")?;
    let (id, field) = rest.rsplit_once(':')?;
    let ok_id = id.len() <= 48
        && id.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-');
    let ok_field = field.len() <= 32
        && field
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && field
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
    (ok_id && ok_field).then(|| (id.to_string(), field.to_string()))
}
/// kindOfId: the kind a device id names (ids start with their kind).
pub fn kind_of_id(id: &str) -> &str {
    id.split('-').next().unwrap_or(id)
}

/// macroIndexOf.
fn macro_index(field: &str) -> Option<usize> {
    let n: usize = field.strip_prefix("macro")?.parse().ok()?;
    (n < MACROS && field.len() > 5 && field[5..].chars().all(|c| c.is_ascii_digit())).then_some(n)
}

/// layoutIndex: where a setting sits in its kind's numbers (a rack's macro n is n).
pub fn layout_index(kind: &str, field: &str) -> Option<usize> {
    if is_chain_rack(kind) && field == "selector" {
        return Some(MACROS);
    }
    if is_rack(kind) {
        return macro_index(field);
    }
    data()
        .kind(kind)?
        .layout
        .iter()
        .position(|(p, _)| p == field)
}

/// unitParam: the automation code of a device parameter in slot `slot`.
pub fn unit_param(slot: Option<usize>, kind: &str, field: &str) -> Option<usize> {
    let i = layout_index(kind, field)?;
    Some(UNIT_PARAMS_AT + slot? * DEVICE_FLOATS + i)
}

fn get_path<'v>(d: &'v Value, path: &str) -> Option<&'v Value> {
    let mut a = d;
    for k in path.split('.') {
        a = match a {
            Value::Obj(o) => o.get(k)?,
            Value::Arr(l) => l.get(k.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(a)
}

/// The numbers a layout gives (deviceFloats before a kind's own floats).
pub fn layout_floats(layout: &[Field], d: &Value) -> Vec<f64> {
    layout
        .iter()
        .map(|(path, choices)| {
            let x = get_path(d, path);
            if let Some(l) = choices {
                let s = x.and_then(Value::as_str);
                return l.iter().position(|c| Some(c.as_str()) == s).unwrap_or(0) as f64;
            }
            match x {
                Some(Value::Bool(b)) => {
                    if *b {
                        1.0
                    } else {
                        0.0
                    }
                }
                v => num(v, 0.0),
            }
        })
        .collect()
}

const SCALES: [(&str, &[u32]); 14] = [
    ("major", &[0, 2, 4, 5, 7, 9, 11]),
    ("minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("harmonic-minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("melodic-minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("major-pentatonic", &[0, 2, 4, 7, 9]),
    ("minor-pentatonic", &[0, 3, 5, 7, 10]),
    ("blues", &[0, 3, 5, 6, 7, 10]),
    ("whole-tone", &[0, 2, 4, 6, 8, 10]),
    ("diminished", &[0, 1, 3, 4, 6, 7, 9, 10]),
];
/// scaleMask: a scale's notes as a 12-bit mask.
pub fn scale_mask(mode: &str) -> f64 {
    let steps = SCALES
        .iter()
        .find(|(m, _)| *m == mode)
        .unwrap_or(&SCALES[0])
        .1;
    steps.iter().fold(0u32, |m, s| m | (1 << s)) as f64
}
/// scaleOf's mode: a known one or major.
pub fn scale_mode(v: Option<&Value>) -> String {
    match v.and_then(Value::as_str) {
        Some(m) if SCALES.iter().any(|(k, _)| *k == m) => m.to_string(),
        _ => "major".into(),
    }
}

/// tension.js splitFloats.
fn split_floats(s: Option<&Value>) -> Vec<f64> {
    match s {
        Some(s @ Value::Obj(_)) => {
            let kind = match s.get("kind").and_then(Value::as_str) {
                Some("bands") => 1.0,
                Some("midSide") => 2.0,
                _ => 0.0,
            };
            let mut out = vec![kind, num(s.get("bands"), 0.0)];
            out.extend(list(s.get("crossovers")).iter().map(|v| to_number(Some(v))));
            out.push(if truthy(s.get("linear")) { 1.0 } else { 0.0 });
            out
        }
        _ => vec![0.0; 6],
    }
}

fn points_floats(d: &Value) -> (usize, Vec<f64>) {
    let pts = list(d.get("points"));
    let mut out: Vec<f64> = pts
        .iter()
        .flat_map(|p| [num(p.get("x"), 0.0), num(p.get("y"), 0.0)])
        .collect();
    out.extend(std::iter::repeat_n(
        0.0,
        2 * SHAPER_POINTS.saturating_sub(pts.len()),
    ));
    (pts.len(), out)
}

/// Kinds whose numbers the bridge doesn't work out as the page does yet: none now (the CV
/// devices' board slots and the External devices' keys are [`crate::external`]'s, the patch
/// devices' [`crate::pd`]'s).
pub fn kind_skipped(_kind: &str) -> bool {
    false
}

/// deviceFloats: a device's settings as the numbers the engine reads. `key`: 1 + its place in
/// sidechainsOf (0 none); `probe`: a meter's probe; `board`: a CV device's or MIDI Monitor's
/// board slot (cv-card.js boardSlot).
pub fn device_floats(d: &Value, ctx: &DevCtx, key: usize, probe: u32, board: u32) -> Vec<f64> {
    let kind = kind_of(d);
    let Some(k) = data().kind(kind) else {
        return Vec::new();
    };
    let mut v = layout_floats(&k.layout, d);
    if !k.custom {
        return v;
    }
    let on = if truthy(d.get("on")) { 1.0 } else { 0.0 };
    match kind {
        "comp" | "gate" | "vocoder" | "transientShaper" => v.push(key as f64),
        "delay" => {
            if ctx
                .automated
                .get(id_of(d))
                .is_some_and(|f| f.contains("time"))
            {
                v[1] = 0.0;
            }
        }
        "spectrum" | "tuner" => v = vec![on, probe as f64],
        "externalFx" => v = crate::external::external_fx_floats(d, &v),
        // The holder's numbers are the instrument's, with the key of the device's id.
        "externalInstrument" => {
            v = crate::external::external_instrument_floats(d, Some(crate::external::device_key(d)))
        }
        "cvShaper" => {
            let (n, pts) = points_floats(d);
            let rest: Vec<f64> = v.get(8..).map(<[f64]>::to_vec).unwrap_or_default();
            v.truncate(6);
            v.push(n as f64);
            v.push(num(d.get("smooth"), 0.0));
            v.extend(pts);
            v.extend(rest);
            v.push(board as f64);
        }
        k if crate::external::reads_board(k) => v.push(board as f64),
        // The patch's number (pd-patch.js hashFloats) in place of its four fields: after `on`
        // for the effects, first for the Patch Instrument's holder.
        "pdEffect" | "pdMidi" | "pdInstrument" => {
            let at = if kind == "pdInstrument" { 0 } else { 1 };
            let h = crate::pd::hash_floats(d.get("patch"));
            if v.len() >= at + 4 {
                v[at..at + 4].copy_from_slice(&h);
            }
        }
        "shaper" => {
            let (n, pts) = points_floats(d);
            v.truncate(6);
            v.push(n as f64);
            v.push(num(d.get("smooth"), 0.0));
            v.extend(pts);
        }
        "midiShaper" => {
            let (n, pts) = points_floats(d);
            let (a, b) = (
                v.get(8).copied().unwrap_or(0.0),
                v.get(9).copied().unwrap_or(0.0),
            );
            v.truncate(6);
            v.push(n as f64);
            v.push(num(d.get("smooth"), 0.0));
            v.extend(pts);
            v.push(a);
            v.push(b);
        }
        "midiScale" => {
            let (root, mode) = match (&ctx.clip_scale, truthy(d.get("follow"))) {
                (Some((r, m)), true) => (*r, m.clone()),
                _ => (num(d.get("root"), 0.0), scale_mode(d.get("mode"))),
            };
            v = vec![on, root, scale_mask(&mode)];
        }
        "rack" => {
            v = macros_floats(d);
            let chains = list(d.get("chains"));
            for i in 0..RACK_CHAINS {
                match chains.get(i) {
                    Some(c) => v.extend([
                        num(c.get("volume"), 1.0),
                        num(c.get("pan"), 0.0),
                        if truthy(c.get("mute")) { 1.0 } else { 0.0 },
                        if truthy(c.get("solo")) { 1.0 } else { 0.0 },
                    ]),
                    None => v.extend([1.0, 0.0, 0.0, 0.0]),
                }
            }
            v.extend(split_floats(d.get("split")));
        }
        "instrumentRack" | "drumRack" | "midiRack" => {
            v = macros_floats(d);
            v.push(num(d.get("selector"), 0.0));
        }
        _ => {}
    }
    v
}

fn macros_floats(d: &Value) -> Vec<f64> {
    let m = list(d.get("macros"));
    (0..MACROS)
        .map(|i| m.get(i).map(|m| num(m.get("value"), 0.0)).unwrap_or(0.0))
        .collect()
}

fn zone(z: Option<&Value>, all: bool) -> [f64; 4] {
    match z {
        Some(z) if !z.is_null() => [
            num(z.get("lo"), 0.0),
            num(z.get("hi"), 127.0),
            num(z.get("fadeLo"), 0.0),
            num(z.get("fadeHi"), 0.0),
        ],
        _ if all => [0.0, 127.0, 0.0, 0.0],
        _ => [0.0, 127.0, 0.0, 0.0],
    }
}

/// chainLayoutFloats: a rack of chains' layout as the engine's numbers.
fn chain_layout_floats(r: &Value, order: &dyn Fn(&[Value]) -> Vec<f64>) -> Vec<f64> {
    let mut out = Vec::new();
    let drum = kind_of(r) == "drumRack";
    for c in list(r.get("chains")) {
        let key = if drum {
            let n = num(c.get("note"), 0.0);
            [n, n, 0.0, 0.0]
        } else {
            zone(c.get("key"), true)
        };
        let play = if drum {
            if chain_instrument(c).is_some_and(|d| kind_of(d) == "drumSampler") {
                FIRST_PAD
            } else {
                60.0
            }
        } else {
            255.0
        };
        let fx = order(list(c.get("devices")));
        out.extend(key);
        out.extend(zone(c.get("vel"), true));
        out.extend(zone(c.get("sel"), true));
        out.extend([
            num(c.get("volume"), 1.0),
            num(c.get("pan"), 0.0),
            if truthy(c.get("mute")) { 1.0 } else { 0.0 },
            if truthy(c.get("solo")) { 1.0 } else { 0.0 },
            if drum { num(c.get("choke"), 0.0) } else { 0.0 },
            play,
        ]);
        let sends = list(c.get("sends"));
        for i in 0..DRUM_RETURNS {
            out.push(if drum {
                sends.get(i).map(|v| to_number(Some(v))).unwrap_or(0.0)
            } else {
                0.0
            });
        }
        out.push(fx.len() as f64);
        out.extend(fx);
    }
    for ret in list(r.get("returns")) {
        let fx = order(list(ret.get("devices")));
        out.extend([
            num(ret.get("volume"), 1.0),
            num(ret.get("pan"), 0.0),
            if truthy(ret.get("mute")) { 1.0 } else { 0.0 },
            fx.len() as f64,
        ]);
        out.extend(fx);
    }
    out.push(if truthy(r.get("roundRobin")) {
        1.0
    } else {
        0.0
    });
    out
}

fn bool_num(b: bool) -> f64 {
    if b {
        1.0
    } else {
        0.0
    }
}

/// devicesMessage: an owner's devices as the engine's `devices` message's body (units, order,
/// racks, chains, plugKeys). `slots` (the owner's) and `probes` (every owner's) are kept by the
/// caller. `sidechains`: false where the owner's sidechains aren't heard (none here).
pub fn devices_message(
    devices: &[Value],
    slots: &mut DeviceSlots,
    probes: &mut Probes,
    ctx: &DevCtx,
) -> J {
    let reg = data();
    let code = |d: &Value| reg.kind(kind_of(d)).and_then(|k: &KindData| k.code);
    let flat: Vec<&Value> = flat_devices(devices)
        .into_iter()
        .filter(|d| code(d).is_some())
        .collect();
    let ids: Vec<&str> = flat
        .iter()
        .filter(|d| !is_plain_instrument(kind_of(d)))
        .map(|d| id_of(d))
        .collect();
    slots.keep(&ids);
    slots.pinned = instrument_slots(devices);
    let keyed: Vec<&str> = sidechains_of(devices).into_iter().map(id_of).collect();
    let meters: Vec<&str> = flat
        .iter()
        .filter(|d| matches!(kind_of(d), "spectrum" | "tuner"))
        .map(|d| id_of(d))
        .collect();
    keep_probes(slots, probes, &meters);
    let slots = &*slots;
    let entry = |d: &Value| -> Option<f64> {
        if kind_of(d) == "plugin" {
            return truthy(d.get("on")).then(|| (INSERT_BASE as f64) + num(d.get("slot"), 0.0));
        }
        if code(d).is_none() || is_plain_instrument(kind_of(d)) {
            return None;
        }
        slots.slot(id_of(d)).map(|s| s as f64)
    };
    let order = |l: &[Value]| -> Vec<f64> { l.iter().filter_map(entry).collect() };
    let units: Vec<J> = flat
        .iter()
        .filter_map(|d| {
            let slot = slots.slot(id_of(d))?;
            let key = keyed
                .iter()
                .position(|k| *k == id_of(d))
                .map_or(0, |i| i + 1);
            let probe = slots.probes.get(id_of(d)).copied().unwrap_or(0);
            // cv-card.js: a reading's board slot taken as its numbers are made; CV
            // Instrument's saved one held for it.
            let kind = kind_of(d);
            let board = if crate::external::reads_board(kind) {
                probes.1.slot(crate::external::device_key(d))
            } else {
                if kind == "cvInstrument" {
                    probes.1.reserve(num(d.get("slot"), 0.0));
                }
                0
            };
            Some(
                json!({ "slot": slot, "code": code(d), "on": truthy(d.get("on")),
                "floats": device_floats(d, ctx, key, probe, board) }),
            )
        })
        .collect();
    let plugs = all_plugins(devices);
    let mapping = |mi: usize, p: &Value, inside: &[&Value], r: Option<&Value>| -> Option<J> {
        let field = p.get("field").and_then(Value::as_str).unwrap_or("");
        let device = p.get("device").and_then(Value::as_str).unwrap_or("");
        let bend = [
            clamp(num(p.get("curve"), 0.0), -1.0, 1.0),
            bool_num(p.get("shape").and_then(Value::as_str) == Some("s")),
        ];
        let min = to_number(p.get("min"));
        let max = to_number(p.get("max"));
        if let Some(n) = field
            .strip_prefix("param:")
            .and_then(|n| n.parse::<u32>().ok())
        {
            let plug = plugs
                .iter()
                .find(|x| id_of(x) == device)
                .copied()
                .or_else(|| {
                    inside
                        .iter()
                        .find(|x| id_of(x) == device && kind_of(x) == "plugin")
                        .copied()
                })?;
            return Some(json!([
                mi,
                INSERT_BASE as f64 + num(plug.get("slot"), 0.0),
                n,
                clamp(min, 0.0, 1.0),
                clamp(max, 0.0, 1.0),
                0,
                bend[0],
                bend[1]
            ]));
        }
        if let Some(r) = r.filter(|r| id_of(r) == device) {
            let k = macro_index(field)?;
            let s = slots.slot(id_of(r))?;
            return (k != mi).then(|| {
                json!([
                    mi,
                    s,
                    k,
                    clamp(min, -1.0, 1.0),
                    clamp(max, -1.0, 1.0),
                    0,
                    bend[0],
                    bend[1]
                ])
            });
        }
        let target = inside
            .iter()
            .find_map(|d| {
                flat_devices(std::slice::from_ref(*d))
                    .into_iter()
                    .find(|x| id_of(x) == device)
            })
            .or_else(|| inside.iter().copied().find(|d| id_of(d) == device))?;
        let index = layout_index(kind_of(target), field)?;
        let log = reg
            .schema
            .param(kind_of(target), field)
            .is_some_and(|p| p.2);
        let slot = slots.slot(id_of(target))?;
        Some(json!([
            mi,
            slot,
            index,
            min,
            max,
            bool_num(log),
            bend[0],
            bend[1]
        ]))
    };
    let mut racks: Vec<J> = flat
        .iter()
        .filter(|d| is_rack(kind_of(d)))
        .map(|r| {
            let inside: Vec<&Value> = sub_chains(r)
                .into_iter()
                .flat_map(|c| list(c.get("devices")).iter())
                .collect();
            let chains: Vec<Vec<f64>> = if kind_of(r) == "rack" {
                list(r.get("chains"))
                    .iter()
                    .map(|c| order(list(c.get("devices"))))
                    .collect()
            } else {
                Vec::new()
            };
            let maps: Vec<J> = list(r.get("macros"))
                .iter()
                .enumerate()
                .flat_map(|(mi, m)| {
                    list(m.get("maps"))
                        .iter()
                        .filter_map(|p| mapping(mi, p, &inside, Some(r)))
                        .collect::<Vec<_>>()
                })
                .take(MACRO_MAPS)
                .collect();
            json!({ "slot": slots.slot(id_of(r)), "chains": chains, "maps": maps })
        })
        .collect();
    for d in &flat {
        if !is_modulator(kind_of(d)) {
            continue;
        }
        let Some(s) = slots.slot(id_of(d)) else {
            continue;
        };
        let maps: Vec<J> = list(d.get("maps"))
            .iter()
            .filter_map(|p| mapping(0, p, &flat, None))
            .take(MACRO_MAPS)
            .collect();
        racks.push(json!({ "slot": s, "chains": [], "maps": maps }));
    }
    let chains: Vec<J> = flat
        .iter()
        .filter(|d| is_chain_rack(kind_of(d)) && slots.slot(id_of(d)).is_some())
        .map(|r| {
            json!({ "slot": slots.slot(id_of(r)), "chains": list(r.get("chains")).len(),
                "returns": list(r.get("returns")).len(), "floats": chain_layout_floats(r, &order) })
        })
        .collect();
    let mut m =
        json!({ "units": units, "order": order(devices), "racks": racks, "chains": chains });
    if !plugs.is_empty() {
        let keys: Vec<i64> = (0..INSERTS)
            .map(|s| {
                plugs
                    .iter()
                    .find(|p| num(p.get("slot"), -1.0) == s as f64)
                    .and_then(|p| keyed.iter().position(|k| *k == id_of(p)))
                    .map_or(-1, |i| i as i64)
            })
            .collect();
        m["plugKeys"] = json!(keys);
    }
    m
}

/// The devices whose numbers the bridge doesn't work out as the page does (listed as skipped).
pub fn skipped_kinds(devices: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = flat_devices(devices)
        .into_iter()
        .map(kind_of)
        .filter(|k| kind_skipped(k))
        .map(String::from)
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_keys_read_as_the_page_reads_them() {
        assert_eq!(
            dev_of_key("dev:comp-2:threshold"),
            Some(("comp-2".into(), "threshold".into()))
        );
        assert_eq!(dev_of_key("gain"), None);
        assert_eq!(kind_of_id("comp-2"), "comp");
        assert_eq!(macro_index("macro3"), Some(3));
        assert_eq!(macro_index("macro32"), None);
        assert_eq!(
            scale_mask("minor"),
            (1 + 4 + 8 + 32 + 128 + 256 + 1024) as f64
        );
        assert_eq!(layout_index("rack", "macro2"), Some(2));
        assert_eq!(layout_index("drumRack", "selector"), Some(MACROS));
        assert_eq!(layout_index("comp", "threshold"), Some(1));
        assert_eq!(
            unit_param(Some(2), "comp", "threshold"),
            Some(UNIT_PARAMS_AT + 2 * DEVICE_FLOATS + 1)
        );
    }

    #[test]
    fn slots_are_kept_while_a_device_lives() {
        let mut s = DeviceSlots::default();
        s.keep(&["a", "b", "c"]);
        s.keep(&["a", "c", "d"]);
        assert_eq!(s.slot("a"), Some(0));
        assert_eq!(s.slot("c"), Some(2));
        assert_eq!(s.slot("d"), Some(1));
        assert_eq!(s.slot("b"), None);
    }
}
