//! Opening a saved song as today's app reads it: a `.ripple` file or an older `.briktion`
//! (Flowstate's room file; ripple-song brings both across), or a song's own folder (one folder
//! per project: the song file in it, else the newest of its saved versions).

use ripple_song::Song;

/// The demo song today's app opens (core/samples/demo.briktion).
pub const DEMO: &str = include_str!("../../../../core/samples/demo.briktion");

/// The time now in ms since 1970 (what the song stamps on what it makes).
pub fn now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_now()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64() * 1e3)
            .unwrap_or(0.0)
    }
}

#[cfg(target_arch = "wasm32")]
fn js_now() -> f64 {
    #[wasm_bindgen::prelude::wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = Date, js_name = now)]
        fn date_now() -> f64;
    }
    date_now()
}

/// A seed for new ids (they only need to differ between sessions).
fn seed() -> u32 {
    let t = now_ms();
    (t as u64 ^ (t as u64 >> 32)) as u32 | 1
}

/// A song from a file's text, its history empty; the message for people if it isn't one.
pub fn open_text(text: &str) -> Result<Song, String> {
    let mut s = Song::open(text, now_ms(), seed()).map_err(|e| e.to_string())?;
    s.clear_history();
    Ok(s)
}

/// A new, empty song.
pub fn new_song() -> Song {
    Song::new_song("Untitled", now_ms(), seed())
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use std::path::{Path, PathBuf};

    /// Whether a file is a song by its name.
    pub fn is_song_file(p: &Path) -> bool {
        matches!(
            p.extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("ripple" | "briktion")
        )
    }

    /// The song file a path names: the file itself, or in a song's folder the file named as
    /// the folder (`My Song/My Song.ripple`), else its newest song file, else the newest in its
    /// `Versions` folder.
    pub fn song_file(path: &Path) -> Result<PathBuf, String> {
        if !path.is_dir() {
            return if path.is_file() {
                Ok(path.to_path_buf())
            } else {
                Err(format!("{} isn't there.", path.display()))
            };
        }
        if let Some(name) = path.file_name() {
            for ext in ["ripple", "briktion"] {
                let p = path.join(name).with_extension(ext);
                if p.is_file() {
                    return Ok(p);
                }
            }
        }
        newest_song(path)
            .or_else(|| newest_song(&path.join("Versions")))
            .ok_or_else(|| format!("{} holds no song (.ripple or .briktion).", path.display()))
    }

    fn newest_song(dir: &Path) -> Option<PathBuf> {
        let entries = std::fs::read_dir(dir).ok()?;
        entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_song_file(p))
            .max_by_key(|p| {
                (
                    std::fs::metadata(p).and_then(|m| m.modified()).ok(),
                    p.clone(),
                )
            })
    }

    /// Opens a song file or folder: the song, and where Save writes it (the same file as
    /// `.ripple`: an older `.briktion` is saved beside it in today's format, never over it).
    pub fn open_path(path: &Path) -> Result<(Song, PathBuf), String> {
        let file = song_file(path)?;
        let text = std::fs::read_to_string(&file)
            .map_err(|e| format!("Couldn't read {}: {e}", file.display()))?;
        let song = open_text(&text)?;
        Ok((song, file.with_extension("ripple")))
    }

    /// Writes the song to `path` (through a temporary file, so a failed write never leaves half
    /// a song).
    pub fn save_path(song: &Song, path: &Path) -> Result<(), String> {
        let text = song.save(now_ms());
        let tmp = path.with_extension("ripple.saving");
        std::fs::write(&tmp, text).map_err(|e| format!("Couldn't save: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("Couldn't save: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_the_demo_song() {
        let s = open_text(DEMO).unwrap();
        assert!(!s.items().is_empty());
        assert!(!s.can_undo());
        assert!(open_text("{}").is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn opens_a_song_folder_and_saves_beside_an_old_file() {
        let dir = std::env::temp_dir().join(format!("ripple-ui-open-{}", std::process::id()));
        let song_dir = dir.join("Demo song");
        std::fs::create_dir_all(song_dir.join("Versions")).unwrap();
        std::fs::write(song_dir.join("Versions").join("v1.briktion"), DEMO).unwrap();
        // Only a version: that one.
        let (song, save) = open_path(&song_dir).unwrap();
        assert_eq!(save, song_dir.join("Versions").join("v1.ripple"));
        // The folder's own file wins once there is one.
        save_path(&song, &song_dir.join("Demo song.ripple")).unwrap();
        let (again, save) = open_path(&song_dir).unwrap();
        assert_eq!(save, song_dir.join("Demo song.ripple"));
        assert_eq!(again.items().len(), song.items().len());
        assert!(open_path(&dir.join("nothing")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
