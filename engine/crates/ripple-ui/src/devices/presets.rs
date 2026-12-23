//! User presets (N7b): a device's settings saved by name from its card's Save, as the page's
//! preset files (`app/web/lite/presets.js`, the format it exports and imports):
//! `{ format: "ripple-preset", v: 1, kind, name, settings, samples?: { [media]: { mime, data } } }`,
//! one JSON file each in the desktop app's Presets folder (`%APPDATA%\Ripple Workspace\Presets`).
//! A preset of something that plays a sample carries its audio, so it loads into any song.
//!
//! The browser lists them under their device (or instrument), as the page does; loading one is
//! the page's `presetCommand` (`applyPreset`: an instrument becomes what the track plays, a
//! device comes in at the chain's end) with its samples kept by the song (`setFile`), one
//! undo step; into a rack's chain, `insertDevice` with its settings.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use ripple_song::json::{parse, Obj, Value};
use ripple_song::Song;

pub const FORMAT: &str = "ripple-preset";
pub const VERSION: f64 = 1.0;

/// A preset read from its file.
#[derive(Clone, Debug, PartialEq)]
pub struct UserPreset {
    pub path: PathBuf,
    pub kind: String,
    pub name: String,
    pub settings: Value,
    /// Its samples: (media id, mime, base64 data).
    pub samples: Vec<(String, String, String)>,
}

/// The Presets folder on this computer (the desktop's settings folder; none in the browser
/// build, which keeps its presets in the page).
pub fn default_dir() -> Option<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::safety::store::settings_dir().map(|d| d.join("Presets"))
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

/// A device's settings as a preset holds them: without its id, uid and kind (each load gets
/// fresh ids), on.
pub fn settings_of(device: &Value) -> Value {
    let mut o = device.as_obj().cloned().unwrap_or_default();
    for k in ["id", "uid", "kind"] {
        o.remove(k);
    }
    if o.get("on").is_some() {
        o.insert("on", Value::Bool(true));
    }
    Value::Obj(o)
}

/// The media ids a preset's settings play (presets.js mediaOf): a sample instrument's, a Drum
/// Rack's pads', a wavetable's own tables', and everything inside a rack.
pub fn media_of(settings: &Value) -> Vec<String> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Obj(o) => {
                for (k, x) in o.iter() {
                    match (k.as_str(), x) {
                        ("media", Value::Str(m)) if !m.is_empty() && !out.contains(m) => {
                            out.push(m.clone())
                        }
                        _ => walk(x, out),
                    }
                }
            }
            Value::Arr(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(settings, &mut out);
    out
}

/// The preset of `device` (kind `kind`) named `name`, with the samples it plays: from the
/// song's own files, else its folder's.
pub fn capture(
    kind: &str,
    name: &str,
    device: &Value,
    song: &Song,
    folder: Option<&Path>,
) -> Value {
    let settings = settings_of(device);
    let mut samples = Obj::new();
    for m in media_of(&settings) {
        if let Some(f) = song.files().get(&m) {
            if f.get("data").and_then(Value::as_str).is_some() {
                let mut o = Obj::new();
                o.insert(
                    "mime",
                    f.get("mime")
                        .cloned()
                        .unwrap_or(Value::Str("audio/wav".into())),
                );
                o.insert("data", f.get("data").cloned().unwrap_or(Value::Null));
                samples.insert(m.as_str(), Value::Obj(o));
                continue;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(bytes) = folder.and_then(|d| folder_file(d, &m)) {
            let mut o = Obj::new();
            o.insert("mime", "audio/wav");
            o.insert("data", super::plugin::base64(&bytes));
            samples.insert(m.as_str(), Value::Obj(o));
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = folder;
    let mut o = Obj::new();
    o.insert("format", FORMAT);
    o.insert("v", VERSION);
    o.insert("kind", kind);
    o.insert("name", name.trim().chars().take(80).collect::<String>());
    o.insert("settings", settings);
    if !samples.is_empty() {
        o.insert("samples", Value::Obj(samples));
    }
    Value::Obj(o)
}

#[cfg(not(target_arch = "wasm32"))]
fn folder_file(dir: &Path, media: &str) -> Option<Vec<u8>> {
    let stem = crate::clips::store::media_file_stem(media);
    for d in [dir.to_path_buf(), dir.join("Versions")] {
        for ext in ["media", "wav"] {
            if let Ok(b) = std::fs::read(d.join(format!("{stem}.{ext}"))) {
                return Some(b);
            }
        }
    }
    None
}

/// A preset from its JSON text (presets.js decodePreset): an Error people can read if it isn't
/// one.
pub fn decode(text: &str, path: &Path) -> Result<UserPreset, String> {
    let x = parse(text).map_err(|_| "This preset file is damaged.".to_string())?;
    if x.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("Not a Ripple preset.".into());
    }
    if x.get("v")
        .and_then(Value::as_f64)
        .is_none_or(|v| v > VERSION)
    {
        return Err("This preset is from a newer Ripple Workspace.".into());
    }
    let kind = x
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let data = ripple_bridge::registry::data();
    let known = data.kinds.contains_key(&kind) || data.instruments.contains_key(&kind);
    if !known || kind == "plugin" {
        return Err(format!("Ripple Workspace has no {kind} device."));
    }
    let name = match x.get("name").and_then(Value::as_str).map(str::trim) {
        Some(n) if !n.is_empty() => n.to_string(),
        _ => super::spec::kind_name(&kind),
    };
    let samples = x
        .get("samples")
        .and_then(Value::as_obj)
        .map(|o| {
            o.iter()
                .filter_map(|(m, f)| {
                    let data = f.get("data").and_then(Value::as_str)?;
                    let mime = f.get("mime").and_then(Value::as_str).unwrap_or("audio/wav");
                    Some((m.clone(), mime.to_string(), data.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(UserPreset {
        path: path.to_path_buf(),
        kind,
        name,
        settings: x.get("settings").cloned().unwrap_or(Value::Obj(Obj::new())),
        samples,
    })
}

/// A file name for preset `name` in `dir` that isn't taken.
pub fn file_for(dir: &Path, name: &str) -> PathBuf {
    let stem: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_.()".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim()
        .to_string();
    let stem = if stem.is_empty() {
        "Preset".to_string()
    } else {
        stem
    };
    let mut p = dir.join(format!("{stem}.json"));
    let mut k = 2;
    while p.exists() {
        p = dir.join(format!("{stem} {k}.json"));
        k += 1;
    }
    p
}

/// The next free name for a preset of `kind` ("Reverb 3"), as the page numbers them.
pub fn next_name(kind: &str, have: &[Rc<UserPreset>]) -> String {
    let n = have.iter().filter(|p| p.kind == kind).count() + 1;
    format!("{} {n}", super::spec::kind_name(kind))
}

/// Writes preset `p` (from [`capture`]) into `dir`; where it went.
#[cfg(not(target_arch = "wasm32"))]
pub fn save(dir: &Path, p: &Value) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't make the Presets folder: {e}"))?;
    let name = p.get("name").and_then(Value::as_str).unwrap_or("Preset");
    let path = file_for(dir, name);
    std::fs::write(&path, p.to_json()).map_err(|e| format!("Couldn't save the preset: {e}"))?;
    Ok(path)
}

/// Every preset in `dir` (a damaged file is skipped), by name.
pub fn list(dir: Option<&Path>) -> Vec<Rc<UserPreset>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(rd) = dir.and_then(|d| std::fs::read_dir(d).ok()) else {
            return Vec::new();
        };
        let mut out: Vec<Rc<UserPreset>> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("json"))
            })
            .filter_map(|p| {
                let text = std::fs::read_to_string(&p).ok()?;
                decode(&text, &p).ok().map(Rc::new)
            })
            .collect();
        out.sort_by_key(|p| p.name.to_lowercase());
        out
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = dir;
        Vec::new()
    }
}

/// `setFile` for each of the preset's samples the song doesn't keep yet.
pub fn sample_cmds(p: &UserPreset, song: &Song) -> Vec<Value> {
    p.samples
        .iter()
        .filter(|(m, _, _)| song.files().get(m).is_none())
        .map(|(m, mime, data)| {
            let mut f = Obj::new();
            f.insert("mime", mime.as_str());
            f.insert("data", data.as_str());
            let mut c = Obj::new();
            c.insert("cmd", "setFile");
            c.insert("media", m.as_str());
            c.insert("file", Value::Obj(f));
            Value::Obj(c)
        })
        .collect()
}

/// Loading `p` onto the owner on `lane` (presets.js presetCommand), or into a rack's chain
/// `into`: its samples, then the preset, as one batch.
pub fn load_command(
    p: &UserPreset,
    song: &Song,
    lane: usize,
    into: Option<(&str, usize)>,
) -> Value {
    let mut cmds = sample_cmds(p, song);
    let mut c = Obj::new();
    match into {
        Some((rack, chain)) => {
            c.insert("cmd", "insertDevice");
            c.insert("lane", lane as f64);
            c.insert("kind", p.kind.as_str());
            c.insert("settings", p.settings.clone());
            let mut i = Obj::new();
            i.insert("rack", rack);
            i.insert("chain", chain as f64);
            c.insert("into", Value::Obj(i));
        }
        None => {
            c.insert("cmd", "applyPreset");
            c.insert("lane", lane as f64);
            let mut pr = Obj::new();
            pr.insert("kind", p.kind.as_str());
            pr.insert("settings", p.settings.clone());
            c.insert("preset", Value::Obj(pr));
        }
    }
    cmds.push(Value::Obj(c));
    let mut b = Obj::new();
    b.insert("cmd", "batch");
    b.insert("label", format!("Load {}", p.name));
    b.insert("cmds", Value::Arr(cmds));
    Value::Obj(b)
}

/// The browser folder a preset of `kind` lists under (browser.js presetFolder).
pub fn folder_of(kind: &str) -> String {
    match kind {
        "drumRack" | "drums" => "inst-drums".into(),
        "instrumentRack" => "inst-instrumentRack".into(),
        "midiRack" => "mfx-midiRack".into(),
        k if ripple_bridge::registry::data().instruments.contains_key(k) => format!("inst-{k}"),
        k if ripple_bridge::registry::data()
            .kinds
            .get(k)
            .is_some_and(|d| d.role == "midi") =>
        {
            format!("mfx-{k}")
        }
        k => format!("dev-{k}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_round_trips_through_its_file_format() {
        ripple_bridge::registry::install();
        let song = crate::open::open_text(crate::open::DEMO).unwrap();
        let d =
            parse(r#"{"id":"r1","uid":"t0.r1","kind":"reverb","on":false,"size":0.9,"mix":0.4}"#)
                .unwrap();
        let p = capture("reverb", "  Big room ", &d, &song, None);
        assert_eq!(p.get("format").and_then(Value::as_str), Some(FORMAT));
        assert_eq!(p.get("name").and_then(Value::as_str), Some("Big room"));
        let st = p.get("settings").unwrap();
        assert!(st.get("id").is_none() && st.get("kind").is_none() && st.get("uid").is_none());
        assert_eq!(st.get("on"), Some(&Value::Bool(true)));
        let back = decode(&p.to_json(), Path::new("x.json")).unwrap();
        assert_eq!(back.kind, "reverb");
        assert_eq!(back.settings.get("size").and_then(Value::as_f64), Some(0.9));
        assert!(back.samples.is_empty());
        // Damaged, foreign, newer or unknown files say so.
        assert_eq!(
            decode("{", Path::new("x")).unwrap_err(),
            "This preset file is damaged."
        );
        assert_eq!(
            decode(r#"{"format":"x"}"#, Path::new("x")).unwrap_err(),
            "Not a Ripple preset."
        );
        assert!(decode(
            r#"{"format":"ripple-preset","v":9,"kind":"reverb"}"#,
            Path::new("x")
        )
        .is_err());
        assert!(decode(
            r#"{"format":"ripple-preset","v":1,"kind":"nope"}"#,
            Path::new("x")
        )
        .is_err());
    }

    #[test]
    fn samples_travel_with_the_preset_and_load_once() {
        ripple_bridge::registry::install();
        let mut song = crate::open::open_text(crate::open::DEMO).unwrap();
        song.apply(
            &parse(
                r#"{"cmd":"setFile","media":"m1","file":{"mime":"audio/wav","data":"UklGRg=="}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let d =
            parse(r#"{"id":"s","kind":"sampler","media":"m1","zones":[{"media":"m2"}]}"#).unwrap();
        assert_eq!(media_of(&d), ["m1", "m2"]);
        let p = capture("sampler", "Keys", &d, &song, None);
        let back = decode(&p.to_json(), Path::new("k.json")).unwrap();
        assert_eq!(
            back.samples,
            [(
                "m1".to_string(),
                "audio/wav".to_string(),
                "UklGRg==".to_string()
            )]
        );
        // Into a song that keeps m1 already: only the preset; into another: the file too.
        let c = load_command(&back, &song, 0, None);
        let cmds = c.get("cmds").and_then(Value::as_arr).unwrap();
        assert_eq!(cmds.len(), 1);
        assert_eq!(
            cmds[0].get("cmd").and_then(Value::as_str),
            Some("applyPreset")
        );
        let c = load_command(
            &back,
            &crate::open::open_text(crate::open::DEMO).unwrap(),
            0,
            Some(("rack", 1)),
        );
        let cmds = c.get("cmds").and_then(Value::as_arr).unwrap();
        assert_eq!(cmds[0].get("cmd").and_then(Value::as_str), Some("setFile"));
        assert_eq!(
            cmds[1].get("cmd").and_then(Value::as_str),
            Some("insertDevice")
        );
    }

    #[test]
    fn names_files_and_folders() {
        ripple_bridge::registry::install();
        let dir = std::env::temp_dir().join(format!("ripple-presets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(file_for(&dir, "A/B"), dir.join("A_B.json"));
        std::fs::write(dir.join("A_B.json"), "{}").unwrap();
        assert_eq!(file_for(&dir, "A/B"), dir.join("A_B 2.json"));
        let song = crate::open::open_text(crate::open::DEMO).unwrap();
        let d = parse(r#"{"id":"e","kind":"eq8","on":true}"#).unwrap();
        save(&dir, &capture("eq8", "Bright", &d, &song, None)).unwrap();
        let l = list(Some(&dir));
        assert_eq!(l.len(), 1, "the damaged file is skipped");
        assert_eq!(l[0].name, "Bright");
        assert_eq!(next_name("eq8", &l), "EQ Eight 2");
        assert_eq!(folder_of("eq8"), "dev-eq8");
        assert_eq!(folder_of("wavetable"), "inst-wavetable");
        assert_eq!(folder_of("drumRack"), "inst-drums");
        assert_eq!(folder_of("midiArp"), "mfx-midiArp");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
