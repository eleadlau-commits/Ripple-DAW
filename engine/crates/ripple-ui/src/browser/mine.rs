//! Renaming and deleting your own (N7f; browser.js startRename, deleteSelected): a user
//! preset (Presets), a MIDI or audio clip of your own (Clips › User Clips). F2 or Ctrl+R (or
//! the row's menu) renames it in its row's place (Enter keeps the name, Esc leaves it); Delete
//! or Backspace (or the menu) asks first in the row ("Delete “Name”?": Enter or Delete deletes,
//! Esc keeps it). The files are this computer's (the settings folder), never the song's.

use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use ripple_song::json::Value;

use super::content::{Item, Src};
use super::index::Node;
use crate::app::Workspace;

/// What a row of your own is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    Preset,
    MidiClip,
    AudioClip,
}

/// A row's file when it is one of your own (a user preset, a user clip).
pub fn own(n: &Node) -> Option<(PathBuf, Own)> {
    match &n.item {
        Item::UserPreset(p) => Some((p.path.clone(), Own::Preset)),
        Item::UserClip(c) => Some((c.path.clone(), Own::MidiClip)),
        Item::Sample(Src::File(p)) if n.id.starts_with("uc-") => Some((p.clone(), Own::AudioClip)),
        _ => None,
    }
}

/// The name a rename keeps (trimmed, at most 80 characters; None when nothing is left).
pub fn clean_name(name: &str) -> Option<String> {
    let n: String = name.trim().chars().take(80).collect();
    (!n.is_empty()).then_some(n)
}

/// Renames the file of your own at `path` to `name`: a preset's or MIDI clip's own name (its
/// JSON's `name`, the file stays where it is); an audio clip's file (its name is the file's).
/// Where it is now.
#[cfg(not(target_arch = "wasm32"))]
pub fn rename(path: &Path, what: Own, name: &str) -> Result<PathBuf, String> {
    match what {
        Own::Preset | Own::MidiClip => {
            let text =
                std::fs::read_to_string(path).map_err(|e| format!("Couldn't read it: {e}"))?;
            let mut v =
                ripple_song::json::parse(&text).map_err(|_| "This file is damaged.".to_string())?;
            let Value::Obj(o) = &mut v else {
                return Err("This file is damaged.".into());
            };
            o.insert("name", name);
            std::fs::write(path, v.to_json()).map_err(|e| format!("Couldn't rename it: {e}"))?;
            Ok(path.to_path_buf())
        }
        Own::AudioClip => {
            let dir = path.parent().ok_or("It isn't in a folder")?;
            let to = super::userclips::file_for(dir, name, "wav");
            std::fs::rename(path, &to).map_err(|e| format!("Couldn't rename it: {e}"))?;
            Ok(to)
        }
    }
}

/// Deletes the file of your own at `path`.
#[cfg(not(target_arch = "wasm32"))]
pub fn delete(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|e| format!("Couldn't delete it: {e}"))
}

#[cfg(target_arch = "wasm32")]
pub fn rename(_: &Path, _: Own, _: &str) -> Result<PathBuf, String> {
    Err("Your library is the desktop app's".into())
}
#[cfg(target_arch = "wasm32")]
pub fn delete(_: &Path) -> Result<(), String> {
    Err("Your library is the desktop app's".into())
}

impl Workspace {
    /// Lists your presets or clips again after a change (and shows `show`, a row id).
    fn reread_own(&mut self, what: Own, show: Option<String>) {
        match what {
            Own::Preset => {
                let list = crate::devices::presets::list(self.devices.presets_dir.as_deref());
                self.browser.set_user_presets(&list);
                self.devices.user_presets = list;
            }
            Own::MidiClip | Own::AudioClip => self.browser.read_user_clips(None),
        }
        if let Some(id) = show {
            self.browser.show(&id);
        }
    }

    /// Renames row `id` (one of your own) to `name`.
    pub(crate) fn rename_own(&mut self, id: &str, name: &str) {
        let Some((path, what)) = self.browser.node(id).and_then(own) else {
            return;
        };
        let Some(name) = clean_name(name) else { return };
        match rename(&path, what, &name) {
            Ok(to) => {
                let row = match what {
                    Own::Preset => super::content::user_preset_id(&to),
                    _ => super::userclips::row_id(&to),
                };
                self.reread_own(what, Some(row));
                self.status = format!("Renamed to {name}");
            }
            Err(e) => self.status = e,
        }
    }

    /// Deletes row `id` (one of your own) from your library.
    pub(crate) fn delete_own(&mut self, id: &str) {
        let Some(n) = self.browser.node(id).cloned() else {
            return;
        };
        let Some((path, what)) = own(&n) else { return };
        match delete(&path) {
            Ok(()) => {
                self.reread_own(what, None);
                self.status = format!("Deleted {} from your library", n.name);
            }
            Err(e) => self.status = e,
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn a_preset_keeps_its_file_and_takes_the_new_name_an_audio_clip_moves() {
        let d = std::env::temp_dir().join(format!("ripple-mine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("Reverb 1.json");
        std::fs::write(
            &p,
            r#"{"format":"ripple-preset","v":1,"kind":"reverb","name":"Reverb 1","settings":{}}"#,
        )
        .unwrap();
        assert_eq!(rename(&p, Own::Preset, "Big Hall").unwrap(), p);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("\"Big Hall\""), "{text}");
        let w = d.join("Take.wav");
        std::fs::write(&w, b"RIFF").unwrap();
        let to = rename(&w, Own::AudioClip, "Good take").unwrap();
        assert_eq!(to, d.join("Good take.wav"));
        assert!(to.exists() && !w.exists());
        delete(&to).unwrap();
        assert!(!to.exists());
        assert!(delete(&to).is_err());
        assert_eq!(clean_name("  x  ").as_deref(), Some("x"));
        assert_eq!(clean_name("   "), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
