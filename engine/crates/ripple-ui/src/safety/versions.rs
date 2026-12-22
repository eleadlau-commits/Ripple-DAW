//! Project versions (N7a: Save Version, Ctrl+Alt+S; Versions, Ctrl+Alt+V), in the song's own
//! folder as the desktop app's page keeps them (autosave.js, "In the desktop app versions are
//! files in the song's own folder"), so either app lists, restores and deletes the other's:
//!
//! ```text
//! <song folder>/Versions/2026-12-22 14-32-05 Before the chorus k3f9.version.json
//!                       /<media id>.media      each recording a version plays, written once
//! ```
//!
//! A version file is `{ title, room, items, links, comments, media: [ids], id, roomId, name,
//! savedAt, mimes: { id → mime } }`. Restoring one is ripple-song's `restoreVersion` (with the
//! files the song lacks put back first, `setFile`): one undo step.

use ripple_song::json::{parse, Obj, Value};
use std::path::{Path, PathBuf};

pub const FOLDER: &str = "Versions";
pub const VERSION_EXT: &str = ".version.json";
pub const MEDIA_EXT: &str = ".media";
/// Versions kept per song at most (the oldest go first), as the page's MAX_VERSIONS.
pub const MAX_VERSIONS: usize = 100;

/// A recording's file in the folder (autosave.js mediaFile).
pub fn media_file(id: &str) -> String {
    let mut out = String::new();
    let mut run = false;
    for c in id.chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
            out.push(c);
            run = false;
        } else if !run {
            out.push('_');
            run = true;
        }
    }
    format!("{out}{MEDIA_EXT}")
}

/// A version's file name (autosave.js versionFile): when (sorts), its name made safe, a tag.
pub fn version_file(name: &str, saved_at_ms: f64, tag: &str) -> String {
    let w = crate::help::report::when_of(saved_at_ms / 1000.0);
    let when = format!(
        "{:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        w.0, w.1, w.2, w.3, w.4, w.5
    );
    let clean: String = name
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || (c as u32) < 0x20 {
                ' '
            } else {
                c
            }
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_end_matches('.');
    let clean: String = clean.chars().take(60).collect();
    let clean = if clean.is_empty() {
        "Version".into()
    } else {
        clean
    };
    format!("{when} {clean} {tag}{VERSION_EXT}")
}

/// What the list shows of a version.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// Its file's name in the folder.
    pub file: String,
    pub name: String,
    pub saved_at: f64,
    pub title: String,
}

/// A version written to the folder: made on the UI thread ([`prepare`]), written by another.
pub struct Prepared {
    pub folder: PathBuf,
    pub file: String,
    pub text: String,
    /// Recordings the folder lacks: (file name, base64 data).
    pub media: Vec<(String, String)>,
    pub info: Info,
}

fn short_tag(now: f64) -> String {
    let n = (now as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40;
    let abc = b"abcdefghijklmnopqrstuvwxyz0123456789";
    (0..4)
        .map(|i| abc[((n >> (i * 6)) % 36) as usize] as char)
        .collect()
}

/// The song as a version named `name` (a default name when empty), for `folder`.
pub fn prepare(folder: &Path, song: &ripple_song::Song, name: &str, now: f64) -> Prepared {
    let room_id = song.room_id();
    let n = list(folder, &room_id).len() + 1;
    let name: String = name.trim().chars().take(80).collect();
    let name = if name.is_empty() {
        format!("Version {n}")
    } else {
        name
    };
    let title = song
        .room()
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Untitled")
        .to_string();
    let file = version_file(&name, now, &short_tag(now));
    let mut media = Vec::new();
    let mut ids = Vec::new();
    let mut mimes = Obj::new();
    if let Some(files) = song.files().as_obj() {
        for (id, f) in files.iter() {
            let Some(data) = f.get("data").and_then(Value::as_str) else {
                continue;
            };
            ids.push(Value::from(id.as_str()));
            mimes.insert(
                id.as_str(),
                f.get("mime").cloned().unwrap_or(Value::from("audio/wav")),
            );
            let mf = media_file(id);
            if !folder.join(&mf).is_file() {
                media.push((mf, data.to_string()));
            }
        }
    }
    let mut v = Obj::new();
    v.insert("title", Value::from(title.as_str()));
    v.insert("room", song.room().clone());
    v.insert("items", Value::Arr(song.items().to_vec()));
    v.insert("links", Value::Arr(song.links().to_vec()));
    v.insert("comments", Value::Arr(song.comments().to_vec()));
    v.insert("media", Value::Arr(ids));
    v.insert("id", Value::from(format!("file:{file}")));
    v.insert("roomId", room_id);
    v.insert("name", Value::from(name.as_str()));
    v.insert("savedAt", Value::Num(now));
    v.insert("mimes", Value::Obj(mimes));
    Prepared {
        folder: folder.to_path_buf(),
        text: Value::Obj(v).to_json(),
        info: Info {
            file: file.clone(),
            name,
            saved_at: now,
            title,
        },
        file,
        media,
    }
}

impl Prepared {
    /// Writes the recordings it needs, then its file; then the oldest go past
    /// [`MAX_VERSIONS`] for this song.
    pub fn write(self, room_id: &Value) -> Result<Info, String> {
        std::fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        for (name, data) in &self.media {
            let bytes = ripple_bridge::media::base64(data).ok_or("a file that isn't base64")?;
            std::fs::write(self.folder.join(name), bytes).map_err(|e| e.to_string())?;
        }
        let tmp = self.folder.join(format!("{}.tmp", self.file));
        std::fs::write(&tmp, &self.text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, self.folder.join(&self.file)).map_err(|e| e.to_string())?;
        let all = list(&self.folder, room_id);
        for old in all.iter().skip(MAX_VERSIONS) {
            delete(&self.folder, &old.file);
        }
        Ok(self.info)
    }
}

fn read(folder: &Path, file: &str) -> Option<Value> {
    let text = std::fs::read_to_string(folder.join(file)).ok()?;
    let v = parse(&text).ok()?;
    v.as_obj()?;
    Some(v)
}

/// The versions of the song `room_id` in `folder`, newest first.
pub fn list(folder: &Path, room_id: &Value) -> Vec<Info> {
    let Ok(rd) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        if !file.ends_with(VERSION_EXT) {
            continue;
        }
        let Some(v) = read(folder, &file) else {
            continue;
        };
        if v.get("roomId") != Some(room_id) {
            continue;
        }
        out.push(Info {
            name: v
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Version")
                .to_string(),
            saved_at: v.get("savedAt").and_then(Value::as_f64).unwrap_or(0.0),
            title: v
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            file,
        });
    }
    out.sort_by(|a, b| b.saved_at.total_cmp(&a.saved_at));
    out
}

/// What restores version `file`: the files the song lacks (`setFile` each), then
/// `restoreVersion`, as one `batch` (one undo step). None if it is gone or is another song's.
pub fn restore_command(
    folder: &Path,
    file: &str,
    song: &ripple_song::Song,
) -> Option<(Value, String)> {
    let v = read(folder, file)?;
    let room = v.get("room")?.clone();
    if room.get("id") != song.room().get("id") {
        return None;
    }
    let name = v
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Version")
        .to_string();
    let label = format!("Restore version \"{name}\"");
    let mut cmds = Vec::new();
    let have = song.files();
    for id in v.get("media").and_then(Value::as_arr).into_iter().flatten() {
        let Some(id) = id.as_str() else { continue };
        if have.get(id).is_some() {
            continue;
        }
        let Ok(bytes) = std::fs::read(folder.join(media_file(id))) else {
            continue;
        };
        let mime = v
            .get("mimes")
            .and_then(|m| m.get(id))
            .and_then(Value::as_str)
            .unwrap_or("audio/wav");
        let mut f = Obj::new();
        f.insert("mime", Value::from(mime));
        f.insert("data", Value::from(crate::devices::plugin::base64(&bytes)));
        let mut c = Obj::new();
        c.insert("cmd", Value::from("setFile"));
        c.insert("media", Value::from(id));
        c.insert("file", Value::Obj(f));
        cmds.push(Value::Obj(c));
    }
    let mut r = Obj::new();
    r.insert("cmd", Value::from("restoreVersion"));
    r.insert("room", room);
    for k in ["items", "links", "comments"] {
        r.insert(k, v.get(k).cloned().unwrap_or(Value::Arr(Vec::new())));
    }
    cmds.push(Value::Obj(r));
    let mut b = Obj::new();
    b.insert("cmd", Value::from("batch"));
    b.insert("cmds", Value::Arr(cmds));
    b.insert("label", Value::from(label.as_str()));
    Some((Value::Obj(b), name))
}

/// Deletes version `file`, and the recordings no version left in the folder plays.
pub fn delete(folder: &Path, file: &str) {
    let _ = std::fs::remove_file(folder.join(file));
    let Ok(rd) = std::fs::read_dir(folder) else {
        return;
    };
    let names: Vec<String> = rd
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let mut used = std::collections::HashSet::new();
    for n in names.iter().filter(|n| n.ends_with(VERSION_EXT)) {
        if let Some(v) = read(folder, n) {
            for id in v.get("media").and_then(Value::as_arr).into_iter().flatten() {
                if let Some(id) = id.as_str() {
                    used.insert(media_file(id));
                }
            }
        }
    }
    for n in names.iter().filter(|n| n.ends_with(MEDIA_EXT)) {
        if !used.contains(n) {
            let _ = std::fs::remove_file(folder.join(n));
        }
    }
}

/// "today at 14:32"-like text for a version's time (UTC on this build: std has no time zone).
pub fn when(saved_at: f64, now: f64) -> String {
    let w = crate::help::report::when_of(saved_at / 1000.0);
    let today = crate::help::report::when_of(now / 1000.0);
    let hm = format!("{:02}:{:02}", w.3, w.4);
    let days = ((now / 86_400_000.0).floor() - (saved_at / 86_400_000.0).floor()) as i64;
    if (w.0, w.1, w.2) == (today.0, today.1, today.2) {
        format!("today at {hm}")
    } else if days == 1 {
        format!("yesterday at {hm}")
    } else {
        const M: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        format!("{} {} at {hm}", M[(w.1 as usize).clamp(1, 12) - 1], w.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_the_pages() {
        assert_eq!(media_file("m-1 a/b"), "m-1_a_b.media");
        let f = version_file("Before: the chorus.", 0.0, "ab12");
        assert_eq!(f, "1970-01-01 00-00-00 Before the chorus ab12.version.json");
        assert!(version_file("", 0.0, "x").contains(" Version x"));
    }

    #[test]
    fn a_version_saves_lists_restores_and_deletes() {
        let folder = std::env::temp_dir().join(format!("ripple-versions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut song = crate::open::open_text(crate::open::DEMO).unwrap();
        let rid = song.room_id();
        let p = prepare(&folder, &song, "", 1000.0);
        let info = p.write(&rid).unwrap();
        assert_eq!(info.name, "Version 1");
        let l = list(&folder, &rid);
        assert_eq!(l.len(), 1);
        // Change the song, then restore.
        let before = song.snapshot();
        song.apply(&parse(r#"{"cmd":"insertTrack","lane":0}"#).unwrap())
            .unwrap();
        assert_ne!(song.snapshot(), before);
        let (cmd, name) = restore_command(&folder, &l[0].file, &song).unwrap();
        assert_eq!(name, "Version 1");
        song.apply(&cmd).unwrap();
        assert_eq!(song.snapshot(), before);
        delete(&folder, &l[0].file);
        assert!(list(&folder, &rid).is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
