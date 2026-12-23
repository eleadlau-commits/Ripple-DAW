//! What plays an instrument track's notes: core/lite.js instrumentTargets, and song.js
//! syncInstruments / syncTarget with engine.js's memory of what it sent (instrument, sampler,
//! zone, pad, wavetable, synth2, synth3, instsample), ported. Every built-in instrument (the
//! synth, Sampler with its zones and Simpler mode, the Drum Rack's pads and Drum Samplers,
//! Wavetable, Drift, FM) and every registered one (rl_synth3: Analog, Electric, ...), on the
//! track's lane or, under an Instrument or Drum Rack, on each chain's lane.

use crate::devices::{chain_instrument, chain_lane, top_instrument, CHAINS_PER_TRACK, CHAIN_LANE};
use crate::msg::Synth;
use crate::registry::{data, merged};
use crate::sync::synth_of;
use ripple_song::js::truthy;
use ripple_song::json::Value;
use serde_json::{json, Value as J};
use std::collections::HashMap;

/// Sampler zones (core/lite.js ZONES) and Simpler's numbers (sound4.js SIMPLER_FLOATS).
pub const ZONES: usize = 32;
pub const SIMPLER_FLOATS: usize = 136;

/// One lane's instrument (instrumentTargets' entry).
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub lane: usize,
    /// Nothing plays on it (a chain without an instrument, one switched off, a plug-in's).
    pub off: bool,
    /// The engine's kind: 'synth', 'sampler', 'drums', 'wavetable', 'drift', 'fm' or a
    /// registered instrument's key.
    pub kind: String,
    pub synth: Synth,
    /// Its settings as its settings maker gives them.
    pub settings: Value,
    /// A Drum Sampler's pad (the Drum Rack's pads otherwise come from its chains).
    pub pads: Vec<Value>,
}

fn kind_of(d: &Value) -> &str {
    d.get("kind").and_then(Value::as_str).unwrap_or("")
}

/// An instrument's settings (INST_SETTINGS[kind], INSTRUMENTS[kind].of).
pub fn settings_of(kind: &str, d: &Value) -> Value {
    match data().instrument(kind) {
        Some(i) => crate::registry::settings_with(&i.defaults, Some(d)),
        None => d.clone(),
    }
}

/// padOf, without the choke group or with it at 0 (a Drum Sampler's pad).
fn drum_sampler_pad(d: &Value) -> Value {
    let mut p = merged(&data().pad, Some(d));
    if let Value::Obj(o) = &mut p {
        o.remove("choke");
        o.insert("choke", 0.0);
    }
    p
}

/// instrumentTargets: what plays a track's notes, lane by lane (none for an audio track or a
/// group). `devices` and `instrument` as ripple-song reads the track.
pub fn targets(lane: usize, devices: &[Value], instrument: &Value, group: bool) -> Vec<Target> {
    if !truthy(Some(instrument)) || group {
        return Vec::new();
    }
    let one = |lane: usize, d: Option<&Value>, chain: bool, plug: bool| -> Target {
        let off = Target {
            lane,
            off: true,
            kind: String::new(),
            synth: synth_of(None),
            settings: Value::Null,
            pads: Vec::new(),
        };
        let Some(d) = d else { return off };
        let on = d.get("on");
        if plug {
            // (A plug-in plays it: named, so the sync can say it doesn't load it there yet.)
            return Target {
                kind: "plugin".into(),
                ..off
            };
        }
        if (chain && !truthy(on)) || on == Some(&Value::Bool(false)) {
            return off;
        }
        if kind_of(d) == "drumSampler" {
            return Target {
                lane,
                off: false,
                kind: "drums".into(),
                synth: synth_of(None),
                settings: Value::Null,
                pads: vec![drum_sampler_pad(d)],
            };
        }
        let kind = kind_of(d).to_string();
        Target {
            lane,
            off: false,
            synth: if kind == "synth" {
                synth_of(Some(d))
            } else {
                synth_of(Some(instrument))
            },
            settings: settings_of(&kind, d),
            kind,
            pads: Vec::new(),
        }
    };
    match top_instrument(devices) {
        Some(top) if matches!(kind_of(top), "instrumentRack" | "drumRack") => {
            let mut out = vec![Target {
                lane,
                off: false,
                kind: "synth".into(),
                synth: synth_of(Some(instrument)),
                settings: Value::Null,
                pads: Vec::new(),
            }];
            let chains = top
                .get("chains")
                .and_then(Value::as_arr)
                .cloned()
                .unwrap_or_default();
            for (i, c) in chains.iter().enumerate() {
                out.push(one(
                    chain_lane(lane, i),
                    chain_instrument(c),
                    true,
                    truthy(c.get("plugin")),
                ));
            }
            out
        }
        Some(top) => vec![one(lane, Some(top), false, false)],
        // (ripple-song puts a track's instrument among its devices: a song it couldn't read.)
        None => vec![Target {
            lane,
            off: false,
            kind: "synth".into(),
            synth: synth_of(Some(instrument)),
            settings: Value::Null,
            pads: Vec::new(),
        }],
    }
}

// ---- The engine's numbers for the instruments with messages of their own ----

fn n(v: Option<&Value>) -> f64 {
    ripple_song::js::finite(v, 0.0)
}
fn b(v: Option<&Value>) -> f64 {
    if truthy(v) {
        1.0
    } else {
        0.0
    }
}
fn at(list: &[&str], v: Option<&Value>) -> f64 {
    let s = v.and_then(Value::as_str);
    list.iter().position(|x| Some(*x) == s).unwrap_or(0) as f64
}
fn arr(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_arr).map(Vec::as_slice).unwrap_or(&[])
}
fn adsr(a: Option<&Value>) -> [f64; 4] {
    let g = |k: &str| n(a.and_then(|a| a.get(k)));
    [g("attack"), g("decay"), g("sustain"), g("release")]
}

const WT_FILTER: [&str; 6] = ["off", "lowpass", "highpass", "bandpass", "notch", "ladder"];
const WT_LFO: [&str; 5] = ["sine", "triangle", "saw", "square", "random"];
const MOD_SOURCE: [&str; 10] = [
    "none", "env2", "env3", "lfo1", "lfo2", "velocity", "key", "modwheel", "pressure", "random",
];
const MOD_DEST: [&str; 14] = [
    "none", "posA", "posB", "pitchA", "pitchB", "pitch", "cutoff1", "cutoff2", "res1", "res2",
    "levelA", "levelB", "volume", "pan",
];
const BUILTIN: [&str; 6] = ["basic", "pwm", "formant", "harmonics", "sync", "fold"];

/// mixwasm.js wavetableFloats.
pub fn wavetable_floats(x: &Value) -> Vec<f64> {
    let mut out = Vec::new();
    for o in arr(x.get("osc")) {
        out.push(b(o.get("on")));
        for k in [
            "position", "semis", "cents", "level", "pan", "unison", "detune", "spread",
        ] {
            out.push(n(o.get(k)));
        }
    }
    out.push(n(x.get("sub")));
    out.push(n(x.get("noise")));
    for f in arr(x.get("filter")) {
        out.push(at(&WT_FILTER, f.get("type")));
        for k in ["cutoff", "resonance", "env", "key", "drive"] {
            out.push(n(f.get(k)));
        }
    }
    out.push(b(x.get("parallel")));
    for e in arr(x.get("env")) {
        out.extend(adsr(Some(e)));
    }
    for l in arr(x.get("lfo")) {
        out.push(at(&WT_LFO, l.get("shape")));
        out.push(n(l.get("rate")));
    }
    for m in arr(x.get("mods")) {
        out.push(at(&MOD_SOURCE, m.get("source")));
        out.push(at(&MOD_DEST, m.get("dest")));
        out.push(n(m.get("amount")));
    }
    out.push(n(x.get("velocity")));
    out.push(n(x.get("gain")));
    out
}

/// mixwasm.js wavetableTables: each oscillator's table ({ builtin } or { sample }, {} none).
pub fn wavetable_tables(x: &Value, ids: &[Option<u32>]) -> Vec<J> {
    arr(x.get("osc"))
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let t = o.get("table").and_then(Value::as_str).unwrap_or("");
            if t == "user" {
                match ids.get(i).copied().flatten() {
                    Some(s) => json!({ "sample": s }),
                    None => json!({}),
                }
            } else {
                json!({ "builtin": BUILTIN.iter().position(|x| *x == t).unwrap_or(0) })
            }
        })
        .collect()
}

const D_WAVES: [&str; 6] = ["sine", "triangle", "shark", "saw", "pulse", "saturated"];
const D_WAVES2: [&str; 4] = ["sine", "triangle", "saw", "square"];
const D_LFO: [&str; 5] = ["sine", "triangle", "saw", "square", "random"];
const D_LFO_DEST: [&str; 4] = ["pitch", "cutoff", "shape", "amp"];
const D_SRC: [&str; 5] = ["env2", "lfo", "velocity", "modwheel", "pressure"];
const D_DEST: [&str; 5] = ["pitch", "cutoff", "shape", "osc2", "amp"];
const D_MODE: [&str; 3] = ["poly", "mono", "stereo"];

/// mixwasm.js driftFloats.
pub fn drift_floats(x: &Value) -> Vec<f64> {
    let g = |k: &str| n(x.get(k));
    let mut v = vec![
        at(&D_WAVES, x.get("osc1")),
        g("shape"),
        g("oct1"),
        at(&D_WAVES2, x.get("osc2")),
        g("oct2"),
        g("detune"),
        g("level1"),
        g("level2"),
        g("noise"),
        g("cutoff"),
        g("resonance"),
        b(x.get("ladder")),
        g("hp"),
        g("key"),
        g("envAmount"),
        g("drift"),
    ];
    v.extend(adsr(x.get("amp")));
    v.extend(adsr(x.get("env2")));
    v.extend([
        g("lfoRate"),
        at(&D_LFO, x.get("lfoShape")),
        g("lfoAmount"),
        at(&D_LFO_DEST, x.get("lfoDest")),
        at(&D_SRC, x.get("modSource")),
        at(&D_DEST, x.get("modDest")),
        g("modAmount"),
        g("velocity"),
        at(&D_MODE, x.get("mode")),
        g("glide"),
        g("spread"),
        g("gain"),
    ]);
    v
}

const FM_FILTER: [&str; 4] = ["off", "lowpass", "highpass", "bandpass"];

/// mixwasm.js fmFloats.
pub fn fm_floats(x: &Value) -> Vec<f64> {
    let g = |k: &str| n(x.get(k));
    let mut v = vec![g("algorithm")];
    for o in arr(x.get("ops")) {
        let h = |k: &str| n(o.get(k));
        v.extend([
            h("ratio"),
            h("fine"),
            b(o.get("fixed")),
            h("freq"),
            h("level"),
        ]);
        v.extend(adsr(o.get("amp")));
        v.push(h("velocity"));
    }
    v.extend([
        g("feedback"),
        at(&FM_FILTER, x.get("filter")),
        g("cutoff"),
        g("resonance"),
        g("filterEnv"),
    ]);
    v.extend(adsr(x.get("filterAmp")));
    v.extend([g("lfoRate"), g("vibrato"), g("glide"), g("gain")]);
    v
}

const SIMPLER_MODES: [&str; 3] = ["classic", "oneShot", "slice"];

/// sound4.js simplerFloats: the Sampler's Simpler numbers (the slices' warp at the song's bpm).
pub fn simpler_floats(s: &Value, song_bpm: f64) -> Vec<f64> {
    let mut v = vec![0.0; SIMPLER_FLOATS];
    let warp = if truthy(s.get("warp")) && song_bpm > 0.0 {
        n(s.get("sampleBpm")) / song_bpm
    } else {
        0.0
    };
    let slices = arr(s.get("slices"));
    let mode = s.get("mode").and_then(Value::as_str);
    v[0] = SIMPLER_MODES
        .iter()
        .position(|m| Some(*m) == mode)
        .map_or(-1.0, |i| i as f64);
    v[1] = n(s.get("fadeIn"));
    v[2] = n(s.get("fadeOut"));
    v[3] = b(s.get("trigger"));
    v[4] = b(s.get("slicePoly"));
    v[5] = warp;
    v[6] = slices.len() as f64;
    for (i, x) in slices.iter().enumerate() {
        if 8 + i < SIMPLER_FLOATS {
            v[8 + i] = n(Some(x));
        }
    }
    v
}

/// A registered instrument's numbers (instrumentFloats): its holder's layout over its settings.
pub fn synth3_floats(kind: &str, settings: &Value) -> Option<Vec<f64>> {
    let i = data().instrument(kind).filter(|i| i.synth3)?;
    Some(crate::devices::layout_floats(&i.layout, settings))
}

/// What engine.js remembers sending each lane's instruments (instruments, sampled, wavetables,
/// synth2s, synth3s, instSamples), and each track's chain lanes (song.js chainLanes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstMemory {
    pub instruments: HashMap<usize, String>,
    /// `${type}${lane}[:index]` → (settings key, sample).
    pub sampled: HashMap<String, (String, i64)>,
    pub wavetables: HashMap<usize, (String, String)>,
    pub synth2s: HashMap<usize, String>,
    pub synth3s: HashMap<usize, String>,
    pub inst_samples: HashMap<usize, String>,
    pub chain_lanes: HashMap<usize, Vec<usize>>,
}

/// The lane in a sampled key (`pad65536:3` → 65536).
fn sampled_lane(k: &str) -> Option<usize> {
    let d = k.trim_start_matches(|c: char| c.is_ascii_lowercase());
    d.split(':').next()?.parse().ok()
}

impl InstMemory {
    /// engine.js instrument: sent when it changed; a chain lane let go of forgets the rest.
    pub fn instrument(&mut self, lane: usize, synth: Option<&Synth>, kind: &str) -> Option<J> {
        let key = format!("{synth:?}|{kind}");
        if self.instruments.get(&lane) == Some(&key) {
            return None;
        }
        let was = self.instruments.insert(lane, key);
        let other_kind = was.is_some_and(|w| w.rsplit_once('|').map(|x| x.1) != Some(kind));
        // A chain lane let go of, or another instrument on the lane: what the last one was
        // told is forgotten (sent again if it comes back; a fresh engine's memory).
        if (synth.is_none() && lane >= CHAIN_LANE) || other_kind {
            self.sampled.retain(|k, _| sampled_lane(k) != Some(lane));
            self.wavetables.remove(&lane);
            self.synth2s.remove(&lane);
            self.synth3s.remove(&lane);
            self.inst_samples.remove(&lane);
        }
        Some(json!({ "type": "instrument", "track": lane,
            "synth": synth.map(Synth::to_json_value), "kind": kind }))
    }

    /// engine.js sendSampled: a sampler's, zone's or pad's settings and sample, what changed.
    pub fn sampled(
        &mut self,
        ty: &str,
        lane: usize,
        index: Option<usize>,
        sample: Option<u32>,
        settings: &Value,
    ) -> Option<J> {
        let at = match index {
            Some(i) => format!("{ty}{lane}:{i}"),
            None => format!("{ty}{lane}"),
        };
        let key = settings.to_json();
        let s = sample.map_or(-1, |s| s as i64);
        let was = self.sampled.get(&at);
        let mut m = json!({ "type": ty, "track": lane });
        if let Some(i) = index {
            m[if ty == "zone" { "zone" } else { "pad" }] = json!(i);
        }
        let mut any = false;
        if was.map(|w| &w.0) != Some(&key) {
            m["settings"] = serde_json::from_str(&key).unwrap_or(J::Null);
            any = true;
        }
        if was.map(|w| w.1) != Some(s) {
            m["sample"] = json!(s);
            any = true;
        }
        if !any {
            return None;
        }
        self.sampled.insert(at, (key, s));
        Some(m)
    }

    pub fn wavetable(&mut self, lane: usize, floats: Vec<f64>, tables: Vec<J>) -> Option<J> {
        let (fk, tk) = (format!("{floats:?}"), J::Array(tables.clone()).to_string());
        let was = self.wavetables.get(&lane).cloned().unwrap_or_default();
        let mut m = json!({ "type": "wavetable", "track": lane });
        if was.0 != fk {
            m["floats"] = json!(floats);
        }
        if was.1 != tk {
            m["tables"] = J::Array(tables);
        }
        if was.0 == fk && was.1 == tk {
            return None;
        }
        self.wavetables.insert(lane, (fk, tk));
        Some(m)
    }

    pub fn synth2(&mut self, lane: usize, kind: &str, floats: Vec<f64>) -> Option<J> {
        let key = format!("{kind}:{floats:?}");
        if self.synth2s.get(&lane) == Some(&key) {
            return None;
        }
        self.synth2s.insert(lane, key);
        Some(json!({ "type": "synth2", "track": lane, "kind": kind, "floats": floats }))
    }

    pub fn synth3(&mut self, lane: usize, kind: &str, code: u16, floats: Vec<f64>) -> Option<J> {
        let key = format!("{kind}:{floats:?}");
        if self.synth3s.get(&lane) == Some(&key) {
            return None;
        }
        self.synth3s.insert(lane, key);
        Some(json!({ "type": "synth3", "track": lane, "kind": code, "floats": floats }))
    }

    pub fn inst_sample(&mut self, lane: usize, code: u16, sample: Option<u32>) -> Option<J> {
        let s = sample.map_or(-1, |s| s as i64);
        let key = format!("{code}:{s}");
        if self.inst_samples.get(&lane) == Some(&key) {
            return None;
        }
        self.inst_samples.insert(lane, key);
        Some(json!({ "type": "instsample", "track": lane, "code": code, "sample": s }))
    }

    /// Everything kept for `lane` moves with a renumbering.
    pub fn relane(&mut self, f: &dyn Fn(usize) -> usize) {
        fn moved<V>(m: &mut HashMap<usize, V>, f: &dyn Fn(usize) -> usize) {
            *m = m.drain().map(|(k, v)| (f(k), v)).collect();
        }
        moved(&mut self.instruments, f);
        moved(&mut self.wavetables, f);
        moved(&mut self.synth2s, f);
        moved(&mut self.synth3s, f);
        moved(&mut self.inst_samples, f);
        self.chain_lanes = self
            .chain_lanes
            .drain()
            .map(|(k, v)| (f(k), v.into_iter().map(f).collect()))
            .collect();
        self.sampled = self
            .sampled
            .drain()
            .map(|(k, v)| {
                let ty: String = k.chars().take_while(|c| c.is_ascii_lowercase()).collect();
                let rest = &k[ty.len()..];
                let (l, tail) = rest.split_once(':').map_or((rest, ""), |(a, b)| (a, b));
                match l.parse::<usize>() {
                    Ok(l) if tail.is_empty() => (format!("{ty}{}", f(l)), v),
                    Ok(l) => (format!("{ty}{}:{tail}", f(l)), v),
                    Err(_) => (k, v),
                }
            })
            .collect();
    }

    /// Everything it remembers, in order (tests compare memories).
    pub fn memory(&self) -> Vec<String> {
        fn sorted<K: std::fmt::Debug, V: std::fmt::Debug>(m: &HashMap<K, V>) -> Vec<String> {
            let mut v: Vec<String> = m.iter().map(|(k, v)| format!("{k:?}:{v:?}")).collect();
            v.sort();
            v
        }
        let mut out = Vec::new();
        out.extend(sorted(&self.instruments));
        out.extend(sorted(&self.sampled));
        out.extend(sorted(&self.wavetables));
        out.extend(sorted(&self.synth2s));
        out.extend(sorted(&self.synth3s));
        out.extend(sorted(&self.inst_samples));
        out.extend(sorted(&self.chain_lanes));
        out
    }

    /// Lanes at or past `count` (below the returns) forgotten, as a fresh engine's.
    pub fn forget_from(&mut self, count: usize) {
        // A track's lane, or one of its chains' (chainLane).
        let gone = |l: usize| {
            (l >= count && l < 0x1000)
                || (l >= CHAIN_LANE && (l - CHAIN_LANE) / CHAINS_PER_TRACK >= count)
        };
        self.chain_lanes.retain(|l, _| !gone(*l));
        self.instruments.retain(|l, _| !gone(*l));
        self.sampled
            .retain(|k, _| !sampled_lane(k).is_some_and(gone));
        self.wavetables.retain(|l, _| !gone(*l));
        self.synth2s.retain(|l, _| !gone(*l));
        self.synth3s.retain(|l, _| !gone(*l));
        self.inst_samples.retain(|l, _| !gone(*l));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampled_keys_read_their_lane() {
        assert_eq!(sampled_lane("pad65536:3"), Some(65536));
        assert_eq!(sampled_lane("sampler4"), Some(4));
        let mut m = InstMemory::default();
        m.sampled.insert("zone2:5".into(), ("{}".into(), -1));
        m.relane(&|l| if l == 2 { 7 } else { l });
        assert!(m.sampled.contains_key("zone7:5"));
    }

    #[test]
    fn drift_and_fm_numbers_have_their_engine_lengths() {
        let d = settings_of("drift", &Value::Null);
        assert_eq!(drift_floats(&d).len(), ripple_engine::drift::DRIFT_FLOATS);
        let f = settings_of("fm", &Value::Null);
        assert_eq!(fm_floats(&f).len(), ripple_engine::fm::FM_FLOATS);
        let w = settings_of("wavetable", &Value::Null);
        assert_eq!(
            wavetable_floats(&w).len(),
            ripple_engine::wavetable::WAVETABLE_FLOATS
        );
    }
}
