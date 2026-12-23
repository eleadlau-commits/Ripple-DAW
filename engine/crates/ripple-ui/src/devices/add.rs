//! The "+" popover's rules (the page's addmenu.js, tested there and here): every device that
//! fits a track's chain, in categories as Live's browser groups them, the devices added lately
//! first; typing filters (a name that starts with it first, then a word that does, then one
//! that holds it, then the category's name); the arrows move, Enter adds, Escape closes.

use super::spec::{kind_name, kinds};

/// Audio effects by what they do (addmenu.js AUDIO_CATEGORIES). A kind not listed shows under
/// Other.
pub const AUDIO_CATEGORIES: &[(&str, &[&str])] = &[
    (
        "Dynamics",
        &[
            "comp",
            "glue",
            "limiter",
            "gate",
            "multiband",
            "colorLimiter",
            "transientShaper",
            "clipper",
            "fetComp",
            "optoComp",
            "busComp",
            "drumBuss",
            "reEnveloper",
        ],
    ),
    (
        "EQ & Filters",
        &[
            "eq",
            "eq8",
            "channelEq",
            "eqThree",
            "consoleEq",
            "programEq",
            "autoFilter",
        ],
    ),
    (
        "Distortion",
        &[
            "saturator",
            "overdrive",
            "pedal",
            "amp",
            "cabinet",
            "roar",
            "redux",
            "erosion",
            "vinyl",
            "dynamicTube",
            "tape",
        ],
    ),
    (
        "Delay & Loop",
        &[
            "delay",
            "echo",
            "filterDelay",
            "grainDelay",
            "gatedDelay",
            "pitchLoop89",
            "beatRepeat",
            "looper",
        ],
    ),
    (
        "Reverb & Resonance",
        &["reverb", "hybrid", "corpus", "resonators", "modalFx"],
    ),
    (
        "Pitch & Modulation",
        &[
            "chorus",
            "phaser",
            "autoPan",
            "shifter",
            "autoShift",
            "pitchHack",
        ],
    ),
    (
        "Spectral",
        &[
            "spectralTime",
            "spectralBlur",
            "spectralResonator",
            "vocoder",
        ],
    ),
    ("Modulators", &["lfo", "envFollower", "shaper"]),
    (
        "Utilities",
        &["utility", "spectrum", "tuner", "alignDelay", "externalFx"],
    ),
    (
        "CV",
        &[
            "cvUtility",
            "cvLfo",
            "cvShaper",
            "cvEnvFollower",
            "cvIn",
            "cvClockIn",
            "cvClockOut",
        ],
    ),
    ("Patches", &["pdEffect"]),
    ("Racks", &["rack"]),
];

pub const MIDI: &str = "MIDI effects";
/// An Instrument or Drum Rack's chain without an instrument offers them first (addmenu.js
/// via devices.js addDeviceButton: `L.INSTRUMENT_DEVICES`).
pub const INSTRUMENTS: &str = "Instruments";
pub const RECENT_MAX: usize = 6;

/// An audio kind's category.
pub fn audio_category(kind: &str) -> &'static str {
    AUDIO_CATEGORIES
        .iter()
        .find(|(_, ks)| ks.contains(&kind))
        .map_or("Other", |c| c.0)
}

/// The order categories are listed in.
pub fn category_order() -> Vec<&'static str> {
    let mut out: Vec<&str> = vec![INSTRUMENTS];
    out.extend(AUDIO_CATEGORIES.iter().map(|c| c.0));
    out.push("Other");
    out.push(MIDI);
    out
}

/// One device that can be added.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub kind: String,
    pub name: String,
    pub category: &'static str,
}

/// What fits a track's chain (devices.js addDeviceButton at the top): every audio effect and
/// the Audio Effect Rack; on an instrument track (not a group) the MIDI effects and the MIDI
/// Effect Rack too.
pub fn entries(instrument_track: bool) -> Vec<Entry> {
    let mut out = Vec::new();
    let all = kinds();
    for (k, role, _) in &all {
        if role == "audio" {
            out.push(Entry {
                name: kind_name(k),
                category: audio_category(k),
                kind: k.clone(),
            });
        }
    }
    out.push(Entry {
        kind: "rack".into(),
        name: "Audio Effect Rack".into(),
        category: audio_category("rack"),
    });
    if instrument_track {
        for (k, role, _) in &all {
            if role == "midi" {
                out.push(Entry {
                    name: kind_name(k),
                    category: MIDI,
                    kind: k.clone(),
                });
            }
        }
        out.push(Entry {
            kind: "midiRack".into(),
            name: "MIDI Effect Rack".into(),
            category: MIDI,
        });
    }
    out
}

/// The categories `entries` have, in order.
/// The instruments a rack's chain takes (lite.js INSTRUMENT_DEVICES: every plain instrument;
/// the Drum Sampler in a Drum Rack's), in the registry's order.
pub fn instrument_entries(drum: bool) -> Vec<Entry> {
    let data = ripple_bridge::registry::data();
    let mut insts: Vec<(&String, u16)> = data
        .instruments
        .iter()
        .filter(|(k, _)| super::model::is_instrument(k))
        .map(|(k, d)| (k, d.code))
        .collect();
    insts.sort_by_key(|(k, c)| (*c, (*k).clone()));
    let mut out: Vec<Entry> = insts
        .into_iter()
        .map(|(k, _)| Entry {
            kind: k.clone(),
            name: kind_name(k),
            category: INSTRUMENTS,
        })
        .collect();
    if drum {
        out.push(Entry {
            kind: "drumSampler".into(),
            name: kind_name("drumSampler"),
            category: INSTRUMENTS,
        });
    }
    out
}

pub fn categories(entries: &[Entry]) -> Vec<&'static str> {
    category_order()
        .into_iter()
        .filter(|c| entries.iter().any(|e| e.category == *c))
        .collect()
}

/// A category's entries by name.
pub fn in_category<'e>(entries: &'e [Entry], c: &str) -> Vec<&'e Entry> {
    let mut v: Vec<&Entry> = entries.iter().filter(|e| e.category == c).collect();
    v.sort_by_key(|e| e.name.to_lowercase());
    v
}

/// The entries matching `query`, best first (addmenu.js filterEntries); none typed: all.
pub fn filter<'e>(entries: &'e [Entry], query: &str) -> Vec<&'e Entry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return entries.iter().collect();
    }
    let score = |e: &Entry| {
        let n = e.name.to_lowercase();
        if n.starts_with(&q) {
            Some(0)
        } else if n
            .split(|c: char| c.is_whitespace() || c == '-' || c == '&')
            .any(|w| w.starts_with(&q))
        {
            Some(1)
        } else if n.contains(&q) {
            Some(2)
        } else if e.category.to_lowercase().contains(&q) {
            Some(3)
        } else {
            None
        }
    };
    let mut hits: Vec<(u8, usize, &Entry)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| score(e).map(|s| (s, i, e)))
        .collect();
    hits.sort_by_key(|h| (h.0, h.1));
    hits.into_iter().map(|h| h.2).collect()
}

/// The list as shown: with a query, the matches; without, the recent ones first, then each
/// category (only `category` when one is picked).
pub fn shown<'e>(
    entries: &'e [Entry],
    query: &str,
    category: Option<&str>,
    recents: &[String],
) -> Vec<(Option<&'static str>, &'e Entry)> {
    if !query.trim().is_empty() {
        return filter(entries, query)
            .into_iter()
            .map(|e| (None, e))
            .collect();
    }
    let mut out = Vec::new();
    if category.is_none() || category == Some("Recent") {
        for k in recents {
            if let Some(e) = entries.iter().find(|e| &e.kind == k) {
                out.push((Some("Recent"), e));
            }
        }
    }
    for c in categories(entries) {
        if category.is_some_and(|x| x != c) {
            continue;
        }
        for e in in_category(entries, c) {
            out.push((Some(c), e));
        }
    }
    out
}

/// The recent list after `kind` was added: it first, no repeats, at most [`RECENT_MAX`].
pub fn push_recent(list: &[String], kind: &str) -> Vec<String> {
    let mut out = vec![kind.to_string()];
    out.extend(list.iter().filter(|k| *k != kind).cloned());
    out.truncate(RECENT_MAX);
    out
}

/// The highlighted row after an arrow key (addmenu.js moveIndex): down wraps to the top, up
/// to the bottom.
pub fn move_index(i: Option<usize>, down: bool, n: usize) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match (i, down) {
        (None, true) => 0,
        (Some(i), true) => (i + 1) % n,
        (None, false) | (Some(0), false) => n - 1,
        (Some(i), false) => i - 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_audio_kind_has_a_category_and_midi_effects_need_an_instrument() {
        ripple_bridge::registry::install();
        let audio = entries(false);
        for e in &audio {
            assert_ne!(e.category, "Other", "{} has no category", e.kind);
        }
        assert!(audio.iter().all(|e| e.category != MIDI));
        let with = entries(true);
        assert!(with
            .iter()
            .any(|e| e.kind == "midiArp" && e.category == MIDI));
        assert!(with.iter().any(|e| e.kind == "midiRack"));
        assert!(with.len() > audio.len());
    }

    #[test]
    fn typing_finds_by_name_first() {
        let e = |k: &str, n: &str, c| Entry {
            kind: k.into(),
            name: n.into(),
            category: c,
        };
        let list = vec![
            e("grainDelay", "Grain Delay", "Delay & Loop"),
            e("delay", "Delay", "Delay & Loop"),
            e("reverb", "Reverb", "Reverb & Resonance"),
            e("echo", "Echo", "Delay & Loop"),
        ];
        let names: Vec<&str> = filter(&list, "del")
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(names, ["Delay", "Grain Delay", "Echo"]);
        assert_eq!(filter(&list, "verb")[0].kind, "reverb");
        assert_eq!(filter(&list, "").len(), 4);
        let s = shown(&list, "", None, &["echo".into()]);
        assert_eq!(s[0], (Some("Recent"), &list[3]));
        let only = shown(&list, "", Some("Reverb & Resonance"), &["echo".into()]);
        assert_eq!(only.len(), 1);
    }

    #[test]
    fn recents_and_arrows() {
        let r = push_recent(&["a".into(), "b".into()], "b");
        assert_eq!(r, ["b", "a"]);
        let long: Vec<String> = (0..9).map(|i| i.to_string()).collect();
        assert_eq!(push_recent(&long, "x").len(), RECENT_MAX);
        assert_eq!(move_index(None, true, 3), Some(0));
        assert_eq!(move_index(Some(2), true, 3), Some(0));
        assert_eq!(move_index(Some(0), false, 3), Some(2));
        assert_eq!(move_index(None, false, 0), None);
    }
}
