//! The browser's Places in the desktop app: folders the person added with a folder picker,
//! listed and read for the page. Only folders and audio files show, and only files inside a
//! place can be read; importing one copies its bytes into the song (one folder per project, no
//! outside references), so nothing here is ever referred to by a song.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The audio files a place shows (lower case).
pub const AUDIO_EXTS: [&str; 7] = ["wav", "aif", "aiff", "flac", "mp3", "ogg", "m4a"];

/// The largest file the page may read (a sample or a long recording).
pub const MAX_READ: u64 = 1 << 30;

/// Whether `path` names an audio file the browser shows.
pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// One row of a folder: a folder (`dir`) or an audio file with its size in bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

/// A folder's sub-folders and audio files: folders first, then files, each by name without
/// regard to case. Hidden entries (a leading dot) are left out.
pub fn list(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            out.push(Entry {
                name,
                dir: true,
                size: 0,
            });
        } else if meta.is_file() && is_audio(&e.path()) {
            out.push(Entry {
                name,
                dir: false,
                size: meta.len(),
            });
        }
    }
    out.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

/// Whether `path` is one of `places` or inside one (after resolving `..` and links).
pub fn inside(path: &Path, places: &[PathBuf]) -> bool {
    let Ok(p) = path.canonicalize() else {
        return false;
    };
    places
        .iter()
        .filter_map(|r| r.canonicalize().ok())
        .any(|r| p.starts_with(r))
}

/// The answer to the page's `listdir`: `{ type, path, entries: [{ name, dir, size }] }`, or
/// with `error` when the folder is outside the places or can't be read.
pub fn list_answer(path: &str, places: &[PathBuf]) -> Value {
    let dir = Path::new(path);
    if !inside(dir, places) {
        return json!({ "type": "listdir", "path": path, "entries": [], "error": "not in a place" });
    }
    match list(dir) {
        Ok(entries) => json!({
            "type": "listdir",
            "path": path,
            "entries": entries
                .iter()
                .map(|e| json!({ "name": e.name, "dir": e.dir, "size": e.size }))
                .collect::<Vec<_>>(),
        }),
        Err(e) => json!({ "type": "listdir", "path": path, "entries": [], "error": e.to_string() }),
    }
}

/// An audio file's bytes, if it is inside a place and not too big.
pub fn read_audio(path: &Path, places: &[PathBuf]) -> Result<Vec<u8>, String> {
    if !is_audio(path) {
        return Err("not an audio file".into());
    }
    if !inside(path, places) {
        return Err("not in a place".into());
    }
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_READ {
        return Err("too big".into());
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

/// Adds a folder to the places (once; a folder already inside another place is still added,
/// so it shows on its own). Returns whether the list changed.
pub fn add_place(places: &mut Vec<PathBuf>, dir: PathBuf) -> bool {
    if !dir.is_dir() || places.contains(&dir) {
        return false;
    }
    places.push(dir);
    true
}

/// Decodes `%XX` escapes and `+` (a URL query's space). None if an escape is broken or the
/// result isn't UTF-8.
pub fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// The value of `key` in a URL query (`a=1&path=C%3A%5Cx`), decoded.
pub fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == key).then(|| percent_decode(v)).flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ripple-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn lists_folders_then_audio_by_name() {
        let d = temp("list");
        std::fs::create_dir(d.join("drums")).unwrap();
        std::fs::create_dir(d.join("Bass")).unwrap();
        std::fs::create_dir(d.join(".hidden")).unwrap();
        std::fs::write(d.join("b.WAV"), [0u8; 10]).unwrap();
        std::fs::write(d.join("a.flac"), [0u8; 3]).unwrap();
        std::fs::write(d.join("notes.txt"), b"x").unwrap();
        let names: Vec<_> = list(&d)
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.dir, e.size))
            .collect();
        assert_eq!(
            names,
            vec![
                ("Bass".into(), true, 0),
                ("drums".into(), true, 0),
                ("a.flac".into(), false, 3),
                ("b.WAV".into(), false, 10),
            ]
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn reads_only_audio_inside_a_place() {
        let d = temp("read");
        let place = d.join("place");
        std::fs::create_dir(&place).unwrap();
        std::fs::write(place.join("kick.wav"), [1u8, 2, 3]).unwrap();
        std::fs::write(place.join("secret.txt"), b"no").unwrap();
        std::fs::write(d.join("outside.wav"), [9u8]).unwrap();
        let places = vec![place.clone()];
        assert_eq!(
            read_audio(&place.join("kick.wav"), &places).unwrap(),
            vec![1, 2, 3]
        );
        assert!(read_audio(&place.join("secret.txt"), &places).is_err());
        assert!(read_audio(&d.join("outside.wav"), &places).is_err());
        assert!(read_audio(&place.join("../outside.wav"), &places).is_err());
        let a = list_answer(place.to_str().unwrap(), &places);
        assert_eq!(a["entries"][0]["name"], "kick.wav");
        assert!(list_answer(d.to_str().unwrap(), &places)["error"].is_string());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn places_are_added_once() {
        let d = temp("places");
        let mut places = Vec::new();
        assert!(add_place(&mut places, d.clone()));
        assert!(!add_place(&mut places, d.clone()));
        assert!(!add_place(&mut places, d.join("missing")));
        assert_eq!(places.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn decodes_queries() {
        assert_eq!(
            query_param("x=1&path=C%3A%5CSamples%5Ck%20ick+1.wav", "path").as_deref(),
            Some("C:\\Samples\\k ick 1.wav")
        );
        assert_eq!(percent_decode("%E2%99%AA").as_deref(), Some("♪"));
        assert_eq!(percent_decode("%4"), None);
        assert_eq!(query_param("a=1", "path"), None);
    }
}
