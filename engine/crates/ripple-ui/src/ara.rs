//! ARA with the song's project (song.js loadAra and keepAraArchives, desktop): an ARA plug-in's
//! edits (Melodyne's notes) are kept as files of the project's `ARA` folder, named in the song
//! (room.ara: `setAraArchives`). Opening a project hands each archive to the bridge before the
//! song's plug-ins load; saving asks the bridge for every document's archive, writes each into
//! the folder and names them in the song (no undo step: as a plug-in's settings). An archive
//! the engine has none for now (its plug-in isn't installed here) stays named.

use ripple_bridge::ara::AraArchive;
use ripple_song::json::{Obj, Value};
use ripple_song::Song;
use std::path::Path;

/// The project's folder of ARA archives (ripple_native::project: `ARA/`).
pub const FOLDER: &str = "ARA";

fn archives(song: &Song) -> Vec<Value> {
    ripple_song::cmd::room::ara_archives_of(song.room().get("ara"))
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Hands `to` (the bridge's `load_ara`) the archives the song names, read from `dir`'s ARA
/// folder: call before opening the song on the bridge. The names of the archives that weren't
/// there (song.js onAraMissing).
pub fn load(song: &Song, dir: &Path, mut to: impl FnMut(&str, &str, &[u8])) -> Vec<String> {
    let mut missing = Vec::new();
    for a in archives(song) {
        let file = text(&a, "file");
        match std::fs::read(dir.join(FOLDER).join(&file)) {
            Ok(bytes) if !bytes.is_empty() => {
                to(&text(&a, "factory"), &text(&a, "archive"), &bytes)
            }
            _ => missing.push(text(&a, "name")),
        }
    }
    missing
}

/// Writes every ARA document's archive (`list`: the bridge's `ara_archives`) into `dir`'s ARA
/// folder: the `setAraArchives` command that names them in the song (None when there are none
/// and the song names none).
pub fn keep(song: &Song, list: &[AraArchive], dir: &Path) -> Result<Option<Value>, String> {
    let had = archives(song);
    if list.is_empty() && had.is_empty() {
        return Ok(None);
    }
    let folder = dir.join(FOLDER);
    let mut refs = Vec::new();
    for a in list {
        let file = ripple_bridge::ara::ara_file_name(&a.factory, &a.bytes);
        std::fs::create_dir_all(&folder)
            .and_then(|_| std::fs::write(folder.join(&file), &a.bytes))
            .map_err(|e| format!("Couldn't keep {}'s edits: {e}", a.name))?;
        let mut o = Obj::new();
        o.insert("factory", a.factory.as_str());
        o.insert("name", a.name.as_str());
        o.insert("archive", a.archive.as_str());
        o.insert("file", file.as_str());
        refs.push(Value::Obj(o));
    }
    // The archives of plug-ins not loaded here stay as the song names them.
    refs.extend(
        had.into_iter()
            .filter(|o| !list.iter().any(|a| a.factory == text(o, "factory"))),
    );
    let mut c = Obj::new();
    c.insert("cmd", "setAraArchives");
    c.insert("list", Value::Arr(refs));
    Ok(Some(Value::Obj(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_are_written_to_the_project_and_read_back() {
        ripple_bridge::registry::install();
        let dir = std::env::temp_dir().join(format!("ripple-ui-ara-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut song = Song::new_song("ARA", 1.0, 1);
        let has = vec![AraArchive {
            factory: "org.ripple.testara".into(),
            name: "Ripple Test ARA".into(),
            archive: "a1".into(),
            bytes: b"RTARA1\nclip\t0.5\n".to_vec(),
        }];
        let cmd = keep(&song, &has, &dir).unwrap().expect("a command");
        song.apply_quiet(&cmd).unwrap();
        let named = archives(&song);
        assert_eq!(named.len(), 1);
        let file = text(&named[0], "file");
        assert!(dir.join(FOLDER).join(&file).exists());
        // Opened again: handed to the bridge before the song.
        let mut loaded = Vec::new();
        assert!(load(&song, &dir, |f, a, b| loaded.push((
            f.to_string(),
            a.to_string(),
            b.to_vec()
        )))
        .is_empty());
        assert_eq!(
            loaded,
            vec![(
                "org.ripple.testara".to_string(),
                "a1".to_string(),
                has[0].bytes.clone()
            )]
        );
        // The file gone: named as missing. A plug-in not loaded here: its archive stays named.
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            load(&song, &dir, |_, _, _| {}),
            vec!["Ripple Test ARA".to_string()]
        );
        let cmd = keep(&song, &[], &dir).unwrap().expect("a command");
        assert_eq!(
            cmd.get("list").and_then(Value::as_arr).map(Vec::len),
            Some(1)
        );
        assert_eq!(keep(&Song::new_song("x", 1.0, 1), &[], &dir).unwrap(), None);
    }
}
