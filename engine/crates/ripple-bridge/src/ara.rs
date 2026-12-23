//! ARA on the desktop (app/web/lite/ara.js, song.js syncAra and loadAra, ripple-native's
//! `ara.rs`): an ARA plug-in such as Melodyne in a track's effect slot plays that track's
//! arrangement clips itself. The first effect slot of a track whose plug-in joined an ARA
//! document (the engine says so when it loads it: its answer's `ara`) takes the track's clips:
//! the sync leaves them out of the engine and lists them in the `ara` message instead. The
//! song's archives (room.ara, the plug-ins' edits in the project's ARA folder) go to the engine
//! once per song, before its plug-ins load.

use std::collections::{BTreeMap, HashMap};

/// The tracks whose clips an ARA plug-in plays: lane → (slot, its factory's ID) (ara.js
/// araLanes). `tracks`: each track's lane, whether it is frozen (its plug-ins aren't loaded)
/// and its plug-ins' slots; `ara`: each loaded plug-in's factory, by (lane, slot).
pub fn ara_lanes(
    tracks: &[(usize, bool, Vec<i32>)],
    ara: &HashMap<(usize, i32), String>,
) -> BTreeMap<usize, (i32, String)> {
    let mut out = BTreeMap::new();
    if ara.is_empty() {
        return out;
    }
    for (lane, frozen, slots) in tracks {
        if *frozen {
            continue;
        }
        let mut s: Vec<i32> = slots.iter().copied().filter(|s| *s >= 0).collect();
        s.sort_unstable();
        if let Some(slot) = s.into_iter().find(|s| ara.contains_key(&(*lane, *s))) {
            out.insert(*lane, (slot, ara[&(*lane, slot)].clone()));
        }
    }
    out
}

/// ara.js rgb: `#rrggbb` as 0..1 each (to three places), or None.
pub fn rgb(color: &str) -> Option<[f64; 3]> {
    let h = color.strip_prefix('#').unwrap_or(color);
    if h.len() != 6 || !h.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(f64::from);
    let k = |v: f64| (v / 255.0 * 1000.0).round() / 1000.0;
    Some([k(c(0)?), k(c(2)?), k(c(4)?)])
}

/// lite.js meterUnit: a time signature's bottom, the nearest of 1, 2, 4, 8 and 16 (4 for none).
pub fn meter_unit(u: f64) -> f64 {
    if u.is_nan() || u <= 0.0 {
        return 4.0;
    }
    let d = |x: f64| (x / u).log2().abs();
    [1.0, 2.0, 4.0, 8.0, 16.0]
        .into_iter()
        .fold(4.0, |best, x| if d(x) < d(best) { x } else { best })
}

/// One clip an ARA plug-in plays (ara.js araTracks' entries).
#[derive(Clone, Debug, PartialEq)]
pub struct AraClip {
    pub id: String,
    pub name: String,
    pub media: String,
    pub lane: usize,
    pub at: f64,
    pub len: f64,
    /// What of its recording it plays, in the recording's seconds.
    pub src: [f64; 2],
}

/// An archive of the song's (room.ara): the plug-in's factory, its name, the archive's ID and
/// the file of the project's ARA folder that holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AraArchive {
    pub factory: String,
    pub name: String,
    pub archive: String,
    pub bytes: Vec<u8>,
}

/// lite.js araFileName: where an archive is kept in the song's ARA folder (FNV-1a of its
/// bytes, after the factory's ID made safe for a file name).
pub fn ara_file_name(factory: &str, bytes: &[u8]) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in bytes {
        h = (h ^ *b as u32).wrapping_mul(0x0100_0193);
    }
    let mut safe = String::new();
    let mut gap = false;
    for c in factory.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            safe.push(c);
            gap = false;
        } else if !gap {
            safe.push('_');
            gap = true;
        }
    }
    let safe: String = safe.chars().take(60).collect();
    let safe = if safe.is_empty() {
        "ara".to_string()
    } else {
        safe
    };
    format!("{safe}-{h:08x}.araarchive")
}

/// Standard base64 (the engine's `araload` takes the archive so).
pub fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for ch in bytes.chunks(3) {
        let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= ch.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The `ara` message's tracks (ara.js araTracks): for each ARA lane, its clips with the id of
/// their recording's audio in the engine (`samples`: a clip whose audio isn't there is left
/// out) and the recording's name (`names`).
pub fn ara_tracks(
    tracks: &[(usize, String, String)],
    clips: &[AraClip],
    lanes: &BTreeMap<usize, (i32, String)>,
    samples: &HashMap<String, u32>,
    names: &HashMap<String, String>,
) -> serde_json::Value {
    let mut out = Vec::new();
    for (lane, name, color) in tracks {
        let Some((slot, _)) = lanes.get(lane) else {
            continue;
        };
        let list: Vec<serde_json::Value> = clips
            .iter()
            .filter(|c| c.lane == *lane)
            .filter_map(|c| {
                let sample = samples.get(&c.media)?;
                let [from, to] = c.src;
                let media_name = names
                    .get(&c.media)
                    .filter(|n| !n.is_empty())
                    .unwrap_or(&c.name);
                Some(serde_json::json!({
                    "id": c.id, "name": c.name, "media": c.media, "mediaName": media_name,
                    "sample": sample, "start": c.at, "len": c.len, "offset": from,
                    "sourceLen": (to - from).max(0.0),
                }))
            })
            .collect();
        let name = if name.is_empty() {
            format!("Track {}", lane + 1)
        } else {
            name.clone()
        };
        out.push(serde_json::json!({
            "track": lane, "slot": slot, "name": name, "color": rgb(color), "clips": list,
        }));
    }
    serde_json::Value::Array(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_ara_slot_takes_its_tracks_clips() {
        let mut ara = HashMap::new();
        ara.insert((1, 2), "com.celemony.ara".to_string());
        ara.insert((1, 4), "other".to_string());
        ara.insert((2, 0), "frozen".to_string());
        let tracks = vec![
            (0, false, vec![0]),
            (1, false, vec![4, 2, -1]),
            (2, true, vec![0]),
        ];
        let l = ara_lanes(&tracks, &ara);
        assert_eq!(l.len(), 1);
        assert_eq!(l[&1], (2, "com.celemony.ara".to_string()));
        assert!(ara_lanes(&tracks, &HashMap::new()).is_empty());
    }

    #[test]
    fn colours_names_and_files_read_as_the_page_reads_them() {
        assert_eq!(rgb("#ff8000"), Some([1.0, 0.502, 0.0]));
        assert_eq!(rgb("nope"), None);
        assert_eq!(meter_unit(8.0), 8.0);
        assert_eq!(meter_unit(0.0), 4.0);
        assert_eq!(meter_unit(5.0), 4.0);
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        // FNV-1a of "" is 0x811c9dc5.
        assert_eq!(ara_file_name("com.x y", b""), "com.x_y-811c9dc5.araarchive");
        assert_eq!(ara_file_name("//", b""), "_-811c9dc5.araarchive");
        assert_eq!(ara_file_name("", b""), "ara-811c9dc5.araarchive");
        let lanes = ara_lanes(
            &[(0, false, vec![1])],
            &HashMap::from([((0, 1), "f".to_string())]),
        );
        let clips = vec![AraClip {
            id: "c".into(),
            name: "Vox".into(),
            media: "m".into(),
            lane: 0,
            at: 1.0,
            len: 2.0,
            src: [0.5, 2.0],
        }];
        let t = ara_tracks(
            &[(0, String::new(), "#000000".into())],
            &clips,
            &lanes,
            &HashMap::from([("m".to_string(), 7)]),
            &HashMap::new(),
        );
        assert_eq!(t[0]["name"], "Track 1");
        assert_eq!(t[0]["slot"], 1);
        assert_eq!(t[0]["clips"][0]["sourceLen"], 1.5);
        assert_eq!(t[0]["clips"][0]["mediaName"], "Vox");
    }
}
