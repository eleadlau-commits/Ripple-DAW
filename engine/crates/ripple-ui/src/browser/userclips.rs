//! User Clips (N7d; browser.js saveClip and fillUserClips): clips the person saves from the
//! arrangement (the palette's Save the selected clip to the browser), kept on this computer in
//! the settings folder's Clips folder and listed in the browser under Clips › User Clips. A MIDI
//! clip is a small JSON file (its notes and loop, in beats: `{ format, v, kind, name, notes,
//! loop }`); an audio clip is the part of the recording it plays as the project format (48 kHz
//! 32-bit float WAV), listed as a sample, so it loads, previews and goes onto pads and slots as
//! any sample does.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use ripple_song::json::{parse, Obj, Value};

/// What a MIDI user clip's file says it is.
pub const FORMAT: &str = "ripple-clip";
pub const VERSION: f64 = 1.0;

/// A saved MIDI clip: its notes (beats from its start) and loop (beats).
#[derive(Clone, Debug, PartialEq)]
pub struct UserClip {
    pub path: PathBuf,
    pub name: String,
    pub notes: Vec<Value>,
    pub looped: f64,
}

/// One entry of the User Clips folder.
#[derive(Clone, Debug, PartialEq)]
pub enum Saved {
    Midi(Rc<UserClip>),
    Audio { path: PathBuf, name: String },
}

impl Saved {
    pub fn name(&self) -> &str {
        match self {
            Saved::Midi(c) => &c.name,
            Saved::Audio { name, .. } => name,
        }
    }
    pub fn path(&self) -> &Path {
        match self {
            Saved::Midi(c) => &c.path,
            Saved::Audio { path, .. } => path,
        }
    }
}

/// The Clips folder on this computer (none in the browser build).
pub fn default_dir() -> Option<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::safety::store::settings_dir().map(|d| d.join("Clips"))
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

/// A MIDI user clip from its file's text.
pub fn decode(text: &str, path: &Path) -> Result<UserClip, String> {
    let x = parse(text).map_err(|_| "This clip file is damaged.".to_string())?;
    if x.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("Not a Ripple clip.".into());
    }
    if x.get("kind").and_then(Value::as_str) != Some("midi") {
        return Err("Not a MIDI clip.".into());
    }
    let looped = x.get("loop").and_then(Value::as_f64).unwrap_or(0.0);
    if looped.is_nan() || looped <= 0.0 {
        return Err("This clip has no length.".into());
    }
    let name = match x.get("name").and_then(Value::as_str).map(str::trim) {
        Some(n) if !n.is_empty() => n.to_string(),
        _ => "MIDI clip".to_string(),
    };
    Ok(UserClip {
        path: path.to_path_buf(),
        name,
        notes: x
            .get("notes")
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default(),
        looped,
    })
}

/// A MIDI clip's file (from a slot: lite.js slotFromClip's `{ kind: midi, name, notes, loop }`).
pub fn encode_midi(slot: &Obj) -> Value {
    let mut o = Obj::new();
    o.insert("format", FORMAT);
    o.insert("v", VERSION);
    o.insert("kind", "midi");
    o.insert(
        "name",
        slot.get("name")
            .cloned()
            .unwrap_or(Value::Str("MIDI clip".into())),
    );
    o.insert(
        "notes",
        slot.get("notes").cloned().unwrap_or(Value::Arr(Vec::new())),
    );
    o.insert("loop", slot.get("loop").cloned().unwrap_or(Value::Num(4.0)));
    Value::Obj(o)
}

/// A file name for clip `name` with extension `ext` in `dir` that isn't taken.
pub fn file_for(dir: &Path, name: &str, ext: &str) -> PathBuf {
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
        "Clip".to_string()
    } else {
        stem
    };
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut k = 2;
    while p.exists() {
        p = dir.join(format!("{stem} {k}.{ext}"));
        k += 1;
    }
    p
}

/// Writes `bytes` as clip `name` (`ext`) into `dir`; where it went.
#[cfg(not(target_arch = "wasm32"))]
pub fn save(dir: &Path, name: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't make the Clips folder: {e}"))?;
    let path = file_for(dir, name, ext);
    std::fs::write(&path, bytes).map_err(|e| format!("Couldn't save the clip: {e}"))?;
    Ok(path)
}

/// Every clip in `dir` (a damaged file skipped), by name.
pub fn list(dir: Option<&Path>) -> Vec<Saved> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(rd) = dir.and_then(|d| std::fs::read_dir(d).ok()) else {
            return Vec::new();
        };
        let mut out: Vec<Saved> = rd
            .flatten()
            .map(|e| e.path())
            .filter_map(|p| {
                let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
                match ext.as_str() {
                    "json" => {
                        let text = std::fs::read_to_string(&p).ok()?;
                        decode(&text, &p).ok().map(|c| Saved::Midi(Rc::new(c)))
                    }
                    "wav" => {
                        let name = p.file_stem()?.to_string_lossy().to_string();
                        Some(Saved::Audio { path: p, name })
                    }
                    _ => None,
                }
            })
            .collect();
        out.sort_by_key(|c| c.name().to_lowercase());
        out
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = dir;
        Vec::new()
    }
}

/// A user clip's row id (its file's).
pub fn row_id(path: &Path) -> String {
    format!("uc-{}", path.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_midi_clip_goes_to_its_file_and_back() {
        let slot = parse(
            r#"{"kind":"midi","name":"Riff","notes":[{"p":60,"t":0,"d":1,"v":100}],"loop":4}"#,
        )
        .unwrap();
        let v = encode_midi(slot.as_obj().unwrap());
        let c = decode(&v.to_json(), Path::new("/x/Riff.json")).unwrap();
        assert_eq!(c.name, "Riff");
        assert_eq!(c.looped, 4.0);
        assert_eq!(c.notes.len(), 1);
        assert!(decode(r#"{"format":"ripple-preset"}"#, Path::new("/x")).is_err());
    }

    #[test]
    fn a_taken_name_is_numbered() {
        let d = std::env::temp_dir().join(format!("ripple-uc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("Riff.json"), "{}").unwrap();
        assert_eq!(file_for(&d, "Riff", "json"), d.join("Riff 2.json"));
        assert_eq!(file_for(&d, "a/b", "wav"), d.join("a_b.wav"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
