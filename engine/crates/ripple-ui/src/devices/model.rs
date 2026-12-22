//! Reading devices from the mirror: each owner's devices as ripple-song reads them
//! (`devices::song_owners`: tracksOf, returnsOf, masterOf), kept until the mirror changes, and
//! the small questions the cards ask of a device's JSON.

use ripple_song::devices::{song_owners, Owner, SongOwners};
use ripple_song::{Obj, Song, Value};

/// A return's lane (lite.js RETURN_LANE + r).
pub const RETURN_LANE: usize = 4096;
/// The master's lane (lite.js MASTER_LANE).
pub const MASTER_LANE: usize = 65535;
/// The first pad of a Drum Rack's first bank (C1).
pub const FIRST_PAD: u8 = 36;
/// Pads in a bank.
pub const PADS: usize = 16;
/// Macros at most (lite.js MACROS).
pub const MACROS: usize = 32;
/// Chains at most: an Audio Effect Rack's, an Instrument Rack's, a MIDI Effect Rack's.
pub const RACK_CHAINS: usize = 8;
pub const INST_CHAINS: usize = 16;
/// Plug-in effect slots on a track (lite.js INSERTS).
pub const INSERTS: i32 = 4;

/// The owners read for one mirror version.
#[derive(Default)]
pub struct OwnersCache {
    version: Option<u64>,
    owners: Option<SongOwners>,
}

impl OwnersCache {
    /// The owner on `lane`, read again only when the mirror's version moved.
    pub fn owner(&mut self, song: &Song, version: u64, lane: usize) -> Option<&Owner> {
        if self.version != Some(version) {
            self.owners = song_owners(song).ok();
            self.version = Some(version);
        }
        let o = self.owners.as_ref()?;
        match lane {
            MASTER_LANE => Some(&o.master),
            l if l >= RETURN_LANE => o.returns.get(l - RETURN_LANE),
            l => o.tracks.get(l),
        }
    }
}

pub fn kind(d: &Value) -> &str {
    d.get("kind").and_then(Value::as_str).unwrap_or("")
}
pub fn id(d: &Value) -> &str {
    d.get("id").and_then(Value::as_str).unwrap_or("")
}
pub fn text<'v>(d: &'v Value, k: &str) -> &'v str {
    d.get(k).and_then(Value::as_str).unwrap_or("")
}
pub fn num(d: &Value, k: &str, or: f64) -> f64 {
    d.get(k).and_then(Value::as_f64).unwrap_or(or)
}
pub fn flag(d: &Value, k: &str) -> bool {
    matches!(d.get(k), Some(Value::Bool(true)))
}
pub fn list<'v>(d: &'v Value, k: &str) -> &'v [Value] {
    d.get(k)
        .and_then(Value::as_arr)
        .map_or(&[], |a| a.as_slice())
}

/// A rack's chains, and a Drum Rack's returns after its pads (lite.js subChains).
pub fn sub_chains(r: &Value) -> Vec<&Value> {
    let mut out: Vec<&Value> = list(r, "chains").iter().collect();
    if kind(r) == "drumRack" {
        out.extend(list(r, "returns"));
    }
    out
}

/// The device `id` among `devices` and inside their racks' chains.
pub fn find<'v>(devices: &'v [Value], want: &str) -> Option<&'v Value> {
    for d in devices {
        if id(d) == want {
            return Some(d);
        }
        for c in sub_chains(d) {
            if let Some(x) = find(list(c, "devices"), want) {
                return Some(x);
            }
        }
    }
    None
}

/// The innermost rack among `devices` whose chains hold device `want` (the rack a macro of
/// which can map it).
pub fn rack_holding<'v>(devices: &'v [Value], want: &str) -> Option<&'v Value> {
    for d in devices {
        for c in sub_chains(d) {
            let inner = list(c, "devices");
            if let Some(r) = rack_holding(inner, want) {
                return Some(r);
            }
            if inner.iter().any(|x| id(x) == want) {
                return Some(d);
            }
        }
    }
    None
}

/// How many macros a rack shows (lite.js macroCountOf: 1..32, 8 by default).
pub fn macro_count(r: &Value) -> usize {
    (num(r, "macroCount", 8.0).round() as usize).clamp(1, MACROS)
}

/// The macro (index) that maps `device`'s `field`, if one does.
pub fn mapped_by(r: &Value, device: &str, field: &str) -> Option<usize> {
    list(r, "macros").iter().position(|m| {
        list(m, "maps")
            .iter()
            .any(|p| text(p, "device") == device && text(p, "field") == field)
    })
}

/// A chain's instrument: its first device that isn't an effect (lite.js chainInstrument, as
/// the cards need it: the first device of an Instrument or Drum Rack's chain, which
/// ripple-song keeps first).
pub fn chain_instrument(c: &Value) -> Option<&Value> {
    list(c, "devices")
        .first()
        .filter(|d| is_instrument(kind(d)))
}

/// Whether `kind` is an instrument that plays a chain (lite.js isPlainInstrument).
pub fn is_instrument(kind: &str) -> bool {
    ripple_song::devices::registry().is_ok_and(|r| r.schema().is_plain(kind))
}

/// A note's name as the racks name pads (C1 = 36, lite.js noteName).
pub fn note_name(n: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[(n % 12) as usize], n as i32 / 12 - 2)
}

/// A command `{cmd, ...}` with a label.
pub fn command(cmd: &str, label: &str, fields: Vec<(&str, Value)>) -> Value {
    let mut o = Obj::new();
    o.insert("cmd", Value::from(cmd));
    for (k, v) in fields {
        o.insert(k, v);
    }
    o.insert("label", Value::from(label));
    Value::Obj(o)
}

/// An object of fields.
pub fn obj(fields: Vec<(&str, Value)>) -> Value {
    let mut o = Obj::new();
    for (k, v) in fields {
        o.insert(k, v);
    }
    Value::Obj(o)
}

pub fn n(v: impl Into<f64>) -> Value {
    Value::Num(v.into())
}
pub fn s(v: &str) -> Value {
    Value::from(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_named_as_the_racks_name_pads() {
        assert_eq!(note_name(36), "C1");
        assert_eq!(note_name(37), "C#1");
        assert_eq!(note_name(0), "C-2");
        assert_eq!(note_name(127), "G8");
    }

    #[test]
    fn devices_are_found_inside_racks() {
        let devs = ripple_song::json::parse(
            r#"[{"id":"r","kind":"rack","chains":[{"devices":[{"id":"e","kind":"eq"}]}],
                "macros":[{"maps":[]},{"maps":[{"device":"e","field":"gain"}]}]}]"#,
        )
        .unwrap();
        let devs = devs.as_arr().unwrap();
        assert_eq!(id(find(devs, "e").unwrap()), "e");
        assert_eq!(id(rack_holding(devs, "e").unwrap()), "r");
        assert!(rack_holding(devs, "r").is_none());
        assert_eq!(mapped_by(&devs[0], "e", "gain"), Some(1));
        assert_eq!(macro_count(&devs[0]), 8);
    }
}
