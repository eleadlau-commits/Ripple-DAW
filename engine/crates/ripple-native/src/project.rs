//! A song saved on disk as a project folder (the standard setup: one folder per project, no
//! outside references). Shared by the desktop app (Save, Save As, Open) and the native UI.
//!
//! ```text
//! My Song/                 the project folder
//!   My Song.ripple         the song (ripple/2), its files' audio by path, not inline
//!   Media/<id>.<ext>       each file the song uses (recordings, imports, pictures), written once
//!   Exports/ Frozen/ Versions/ Stems/ ARA/ Patches/   (export::PROJECT_FOLDERS)
//! ```
//!
//! In the project's song file each entry of `files` is `{ mime, path: "Media/<id>.<ext>" }`
//! instead of `{ mime, data }` (base64); [`open`] puts the data back, so the page and
//! `ripple-song` read it as any .ripple file. A .ripple file from anywhere else (a download,
//! Flowstate) still opens as it is: its files are inline. A media id always names the same
//! audio, so a file already in `Media/` is never written again.

use crate::export::{safe_name, PROJECT_FOLDERS};
use base64::Engine as _;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The folder of a project's media.
pub const MEDIA: &str = "Media";
/// A song file's extension.
pub const EXT: &str = "ripple";
/// The song file extensions Open takes (older songs are `.briktion`).
pub const OPENS: [&str; 2] = ["ripple", "briktion"];

/// A song saved in a project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongFile {
    /// The project folder.
    pub dir: PathBuf,
    /// The song file in it.
    pub file: PathBuf,
}

impl SongFile {
    /// The name the title bar shows: the song file's name without `.ripple`.
    pub fn name(&self) -> String {
        self.file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Where a save goes, worked out from the file the Save dialog chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub song: SongFile,
    /// A song file is already there (and is not the one open): ask before replacing it.
    pub replaces: bool,
}

/// Whether `dir` is a project folder (it has a `Media` folder).
pub fn is_project(dir: &Path) -> bool {
    dir.join(MEDIA).is_dir()
}

/// The project a song file belongs to, if it is in one.
pub fn project_of(file: &Path) -> Option<SongFile> {
    let dir = file.parent()?;
    is_project(dir).then(|| SongFile {
        dir: dir.to_path_buf(),
        file: file.to_path_buf(),
    })
}

/// Where a save goes when the Save dialog chose `chosen` (`D\N` or `D\N.ripple`): into `D`
/// when `D` already is a project folder (a second song in it, or the song itself again);
/// otherwise a new project folder `D\N` holding `D\N\N.ripple` (`D\N 2`... when `D\N` is
/// taken by something that isn't a project). None for a name with nothing left in it.
pub fn plan(chosen: &Path) -> Option<Target> {
    let at = chosen.parent()?;
    let stem = chosen.file_stem()?.to_string_lossy().into_owned();
    // "Song.ripple" and "Song" both name the song "Song"; another extension stays in its name.
    let stem = match chosen.extension().and_then(|e| e.to_str()) {
        Some(e) if !e.eq_ignore_ascii_case(EXT) => format!("{stem}.{e}"),
        _ => stem,
    };
    let name = safe_name(&stem)?;
    let file_name = format!("{name}.{EXT}");
    let dir = if is_project(at) {
        at.to_path_buf()
    } else {
        let free = |d: &Path| !d.exists() || is_project(d) || is_empty_dir(d);
        let mut dir = at.join(&name);
        let mut n = 2;
        while !free(&dir) {
            dir = at.join(format!("{name} {n}"));
            n += 1;
        }
        dir
    };
    let file = dir.join(file_name);
    Some(Target {
        replaces: file.exists(),
        song: SongFile { dir, file },
    })
}

fn is_empty_dir(d: &Path) -> bool {
    std::fs::read_dir(d).is_ok_and(|mut it| it.next().is_none())
}

/// The file name of a media file in `Media/`: its id (made safe), then its kind's extension.
pub fn media_name(id: &str, mime: &str) -> String {
    let id: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{id}.{}", ext_of(mime))
}

/// A file kind's extension (what Explorer opens it with); `bin` for one not known.
pub fn ext_of(mime: &str) -> &'static str {
    let mime = mime.split(';').next().unwrap_or("").trim();
    match mime.to_ascii_lowercase().as_str() {
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/vnd.wave" => "wav",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/ogg" | "audio/vorbis" | "audio/opus" => "ogg",
        "audio/aiff" | "audio/x-aiff" => "aif",
        "audio/mp4" | "audio/x-m4a" | "audio/aac" => "m4a",
        "audio/webm" | "video/webm" => "webm",
        "audio/midi" | "audio/x-midi" => "mid",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "application/json" => "json",
        "text/plain" => "txt",
        _ => "bin",
    }
}

/// The media file kept for `id` in a project folder, whatever its extension.
pub fn media_file(dir: &Path, id: &str) -> Option<PathBuf> {
    let stem = media_name(id, "");
    let stem = stem.strip_suffix(".bin").unwrap_or(&stem);
    std::fs::read_dir(dir.join(MEDIA))
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.is_file() && p.file_stem().is_some_and(|s| s == stem))
}

/// The media ids a project folder holds already (its `Media` files' names without extension):
/// a save into it (or copied from it) needn't send their audio again.
pub fn media_ids(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir.join(MEDIA))
        .map(|it| {
            it.filter_map(Result::ok)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|e| {
                    Path::new(&e.file_name())
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .map(str::to_string)
                })
                .filter(|s| !s.ends_with(".tmp"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out.dedup();
    out
}

/// Copies a project's media and its own folders ([`MEDIA`], [`PROJECT_FOLDERS`]) from `from`
/// into `to`, keeping any file already there. Song files are not copied (the save writes its
/// own). Returns how many files were copied.
pub fn copy_project(from: &Path, to: &Path) -> std::io::Result<usize> {
    if same_dir(from, to) {
        return Ok(0);
    }
    let mut n = 0;
    for sub in std::iter::once(MEDIA).chain(PROJECT_FOLDERS) {
        let src = from.join(sub);
        if src.is_dir() {
            n += copy_tree(&src, &to.join(sub))?;
        }
    }
    Ok(n)
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<usize> {
    std::fs::create_dir_all(to)?;
    let mut n = 0;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let kind = e.file_type()?;
        if kind.is_dir() {
            n += copy_tree(&src, &dst)?;
        } else if kind.is_file() && !dst.exists() {
            std::fs::copy(&src, &dst)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Why a save didn't happen.
#[derive(Debug, Clone, PartialEq)]
pub enum SaveError {
    /// The song left out the audio of these media ids (thinking the folder had them), and it
    /// doesn't: save again with their audio.
    Missing(Vec<String>),
    /// The song's text isn't a song file.
    Bad(String),
    /// The disk refused.
    Io(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Missing(ids) => {
                write!(f, "the project is missing {} media files", ids.len())
            }
            SaveError::Bad(e) => write!(f, "not a song: {e}"),
            SaveError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl From<std::io::Error> for SaveError {
    fn from(e: std::io::Error) -> Self {
        SaveError::Io(e.to_string())
    }
}

/// What a save did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// Media files written now.
    pub written: usize,
    /// Media files that were there already.
    pub kept: usize,
    /// Files copied from the project (or the song's folder) it was saved from.
    pub copied: usize,
}

/// Saves the song `text` (a .ripple file, as the page's Save makes it) to `song`: makes the
/// folder, copies `copy_from`'s media and folders first (Save As, or the song's folder before
/// its first save), writes each inline file to `Media/` (once) and the song file with paths in
/// their place. A file entry with neither `data` nor `path` must be in `Media/` already, or
/// nothing is written and [`SaveError::Missing`] lists them. The song file is replaced in one
/// step (a crash mid-save leaves the old one).
pub fn save(song: &SongFile, text: &str, copy_from: Option<&Path>) -> Result<Saved, SaveError> {
    let mut v: Value = serde_json::from_str(text).map_err(|e| SaveError::Bad(e.to_string()))?;
    if !v.is_object() || !v["format"].is_string() {
        return Err(SaveError::Bad("no format".into()));
    }
    std::fs::create_dir_all(song.dir.join(MEDIA))?;
    let copied = match copy_from {
        Some(from) if from.is_dir() => copy_project(from, &song.dir)?,
        _ => 0,
    };
    let (mut written, mut kept, mut missing) = (0, 0, Vec::new());
    if let Some(files) = v.get_mut("files").and_then(Value::as_object_mut) {
        for (id, entry) in files.iter_mut() {
            let Some(e) = entry.as_object_mut() else {
                continue;
            };
            let mime = e
                .get("mime")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if let Some(data) = e.get("data").and_then(Value::as_str) {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .map_err(|err| SaveError::Bad(format!("{id}: {err}")))?;
                let name = media_name(id, &mime);
                let path = song.dir.join(MEDIA).join(&name);
                if path.metadata().is_ok_and(|m| m.len() == bytes.len() as u64) {
                    kept += 1;
                } else {
                    write_replacing(&path, &bytes)?;
                    written += 1;
                }
                e.remove("data");
                e.insert("path".into(), Value::from(format!("{MEDIA}/{name}")));
            } else if let Some(p) = media_file(&song.dir, id) {
                kept += 1;
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                e.insert("path".into(), Value::from(format!("{MEDIA}/{name}")));
            } else {
                missing.push(id.clone());
            }
        }
    }
    if !missing.is_empty() {
        return Err(SaveError::Missing(missing));
    }
    let out = serde_json::to_vec(&v).map_err(|e| SaveError::Bad(e.to_string()))?;
    write_replacing(&song.file, &out)?;
    Ok(Saved {
        written,
        kept,
        copied,
    })
}

/// Writes `bytes` beside `path` and moves them over it, so `path` is never half written.
fn write_replacing(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// A song file read for the page (or ripple-song).
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    /// The song as a .ripple file with every file inline.
    pub text: String,
    /// The project it belongs to (saving writes there), if it is in one.
    pub project: Option<SongFile>,
    /// Media the song names that its folder doesn't have (left out, so the song still opens).
    pub missing: Vec<String>,
}

/// Opens a song file: a project's (its media read from its folder) or a .ripple from anywhere
/// (its files inline, as it is).
pub fn open(file: &Path) -> Result<Opened, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let dir = file.parent().unwrap_or(Path::new("."));
    let (text, missing) = inline(text, dir)?;
    Ok(Opened {
        text,
        project: project_of(file),
        missing,
    })
}

/// Puts the data of each file entry with a `path` (inside `dir`) back in: the text the page
/// reads. A text with none comes back untouched.
pub fn inline(text: String, dir: &Path) -> Result<(String, Vec<String>), String> {
    // Most files from elsewhere have every file inline: not parsed twice.
    if !text.contains("\"path\"") {
        return Ok((text, Vec::new()));
    }
    let mut v: Value = serde_json::from_str(&text).map_err(|_| "This isn't a Ripple room file.")?;
    let mut missing = Vec::new();
    let Some(files) = v.get_mut("files").and_then(Value::as_object_mut) else {
        return Ok((text, missing));
    };
    let mut changed = false;
    let mut keep = Map::new();
    for (id, entry) in std::mem::take(files) {
        let rel = entry
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string);
        let has_data = entry.get("data").is_some_and(Value::is_string);
        let Some(rel) = rel.filter(|_| !has_data) else {
            keep.insert(id, entry);
            continue;
        };
        changed = true;
        match inside(dir, &rel).and_then(|p| std::fs::read(p).ok()) {
            Some(bytes) => {
                let mut e = entry.as_object().cloned().unwrap_or_default();
                e.remove("path");
                e.insert(
                    "data".into(),
                    Value::from(base64::engine::general_purpose::STANDARD.encode(bytes)),
                );
                keep.insert(id, Value::Object(e));
            }
            None => missing.push(id),
        }
    }
    *files = keep;
    if !changed {
        return Ok((text, missing));
    }
    let text = serde_json::to_string(&v).map_err(|e| e.to_string())?;
    Ok((text, missing))
}

/// `rel` (a song file's `Media/x.wav`) inside `dir`: no way up, across or out.
fn inside(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel = Path::new(rel);
    rel.components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
        .then(|| dir.join(rel))
}

/// The song's own folder for its Exports, Versions and the rest: its project folder once it is
/// saved, else `base` (Documents\Ripple Workspace) and its title.
pub fn song_dir(current: Option<&SongFile>, base: &Path, title: &str) -> PathBuf {
    match current {
        Some(s) => s.dir.clone(),
        None => base.join(safe_name(title).unwrap_or_else(|| "Untitled".into())),
    }
}

/// The window's title: the song's name, marked while it has unsaved changes.
pub fn window_title(name: &str, dirty: bool) -> String {
    let name = if name.trim().is_empty() {
        "Untitled song"
    } else {
        name
    };
    format!("{}{name} · Ripple Workspace", if dirty { "• " } else { "" })
}

/// The name the Save dialog suggests for a song: its title made safe for a file name.
pub fn suggested_name(title: &str) -> String {
    safe_name(title).unwrap_or_else(|| "Untitled song".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ripple-project-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    fn song_text(files: Value) -> String {
        json!({ "format": "ripple/2", "saved": 1, "room": { "id": "r1", "title": "Song" }, "items": [], "links": [], "comments": [], "files": files }).to_string()
    }

    #[test]
    fn a_first_save_makes_a_project_folder() {
        let d = temp("plan");
        let t = plan(&d.join("My Song.ripple")).unwrap();
        assert_eq!(t.song.dir, d.join("My Song"));
        assert_eq!(t.song.file, d.join("My Song").join("My Song.ripple"));
        assert!(!t.replaces);
        assert_eq!(t.song.name(), "My Song");
        // Without the extension too; another extension stays in the name.
        assert_eq!(plan(&d.join("My Song")).unwrap().song, t.song);
        assert_eq!(
            plan(&d.join("v1.2")).unwrap().song.file,
            d.join("v1.2").join("v1.2.ripple")
        );
        // A folder of that name with other things in it isn't taken over.
        std::fs::create_dir_all(d.join("Taken")).unwrap();
        std::fs::write(d.join("Taken").join("x.txt"), b"x").unwrap();
        assert_eq!(plan(&d.join("Taken")).unwrap().song.dir, d.join("Taken 2"));
        // An empty one is used.
        std::fs::create_dir_all(d.join("Empty")).unwrap();
        assert_eq!(plan(&d.join("Empty")).unwrap().song.dir, d.join("Empty"));
        // Names Windows refuses are cleaned; nothing left is no name.
        assert_eq!(plan(&d.join("a?b")).unwrap().song.dir, d.join("a b"));
        assert!(plan(&d.join("?")).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn saving_inside_a_project_folder_stays_in_it() {
        let d = temp("inside");
        let p = d.join("Band");
        std::fs::create_dir_all(p.join(MEDIA)).unwrap();
        std::fs::write(p.join("Band.ripple"), b"{}").unwrap();
        // Chosen inside the project: the song goes there (a second song, or the same again).
        let t = plan(&p.join("Band.ripple")).unwrap();
        assert_eq!(t.song.dir, p);
        assert!(t.replaces);
        let t = plan(&p.join("Band alt")).unwrap();
        assert_eq!(t.song.file, p.join("Band alt.ripple"));
        assert!(!t.replaces);
        // Chosen beside it with its name: the existing project, its song replaced.
        let t = plan(&d.join("Band")).unwrap();
        assert_eq!(t.song.dir, p);
        assert!(t.replaces);
        assert_eq!(project_of(&p.join("Band.ripple")).unwrap().dir, p);
        assert!(project_of(&d.join("loose.ripple")).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn media_names_are_safe_and_typed() {
        assert_eq!(media_name("m1abc", "audio/wav"), "m1abc.wav");
        assert_eq!(media_name("a/b:c", "audio/flac"), "a_b_c.flac");
        assert_eq!(media_name("x", "image/jpeg"), "x.jpg");
        assert_eq!(media_name("x", "audio/wav;codecs=3"), "x.wav");
        assert_eq!(media_name("x", "what/ever"), "x.bin");
    }

    #[test]
    fn save_writes_media_once_and_paths_in_the_song() {
        let d = temp("save");
        let song = plan(&d.join("Song")).unwrap().song;
        let wav = [1u8, 2, 3, 4, 5];
        let text = song_text(json!({
            "m1": { "mime": "audio/wav", "data": b64(&wav) },
            "p1": { "mime": "image/png", "data": b64(b"png"), "name": "cover" },
        }));
        let s = save(&song, &text, None).unwrap();
        assert_eq!((s.written, s.kept, s.copied), (2, 0, 0));
        assert_eq!(std::fs::read(song.dir.join("Media/m1.wav")).unwrap(), wav);
        let v: Value = serde_json::from_slice(&std::fs::read(&song.file).unwrap()).unwrap();
        assert_eq!(
            v["files"]["m1"],
            json!({ "mime": "audio/wav", "path": "Media/m1.wav" })
        );
        assert_eq!(v["files"]["p1"]["name"], "cover", "other fields stay");
        assert_eq!(v["room"]["title"], "Song");
        // Saved again: written once.
        let s = save(&song, &text, None).unwrap();
        assert_eq!((s.written, s.kept), (0, 2));
        assert_eq!(media_ids(&song.dir), vec!["m1", "p1"]);
        // The page leaves out what the folder has (no data): kept by path.
        let lean = song_text(
            json!({ "m1": { "mime": "audio/wav" }, "p1": { "mime": "image/png", "name": "cover" } }),
        );
        let s = save(&song, &lean, None).unwrap();
        assert_eq!((s.written, s.kept), (0, 2));
        let v: Value = serde_json::from_slice(&std::fs::read(&song.file).unwrap()).unwrap();
        assert_eq!(v["files"]["m1"]["path"], "Media/m1.wav");
        // ...but one it doesn't have is refused, and the song file is left as it was.
        let before = std::fs::read(&song.file).unwrap();
        let wrong = song_text(json!({ "m9": { "mime": "audio/wav" } }));
        assert_eq!(
            save(&song, &wrong, None),
            Err(SaveError::Missing(vec!["m9".into()]))
        );
        assert_eq!(std::fs::read(&song.file).unwrap(), before);
        assert!(matches!(save(&song, "nope", None), Err(SaveError::Bad(_))));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn open_puts_the_media_back_and_old_files_open_as_they_are() {
        let d = temp("open");
        let song = plan(&d.join("Song")).unwrap().song;
        let inline_text =
            song_text(json!({ "m1": { "mime": "audio/wav", "data": b64(&[9, 8, 7]) } }));
        save(&song, &inline_text, None).unwrap();
        let o = open(&song.file).unwrap();
        assert_eq!(o.project.as_ref(), Some(&song));
        assert!(o.missing.is_empty());
        let v: Value = serde_json::from_str(&o.text).unwrap();
        assert_eq!(
            v["files"]["m1"],
            json!({ "mime": "audio/wav", "data": b64(&[9, 8, 7]) })
        );
        // A media file gone: left out and said.
        std::fs::remove_file(song.dir.join("Media/m1.wav")).unwrap();
        let o = open(&song.file).unwrap();
        assert_eq!(o.missing, vec!["m1"]);
        assert_eq!(
            serde_json::from_str::<Value>(&o.text).unwrap()["files"],
            json!({})
        );
        // A .ripple from anywhere (a download): read as it is, not a project.
        let loose = d.join("download.ripple");
        std::fs::write(&loose, &inline_text).unwrap();
        let o = open(&loose).unwrap();
        assert_eq!(o.text, inline_text);
        assert!(o.project.is_none());
        // Paths can't leave the folder.
        let sneaky =
            song_text(json!({ "m1": { "mime": "audio/wav", "path": "../download.ripple" } }));
        let (_, missing) = inline(sneaky, &song.dir).unwrap();
        assert_eq!(missing, vec!["m1"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn save_as_copies_the_whole_project() {
        let d = temp("saveas");
        let a = plan(&d.join("A")).unwrap().song;
        let text = song_text(json!({ "m1": { "mime": "audio/wav", "data": b64(&[1, 2]) } }));
        save(&a, &text, None).unwrap();
        std::fs::create_dir_all(a.dir.join("Versions")).unwrap();
        std::fs::write(a.dir.join("Versions/v1.version.json"), b"{}").unwrap();
        std::fs::create_dir_all(a.dir.join("Exports/Mixes")).unwrap();
        std::fs::write(a.dir.join("Exports/Mixes/mix.wav"), b"w").unwrap();
        std::fs::write(a.dir.join("notes.txt"), b"not ours").unwrap();
        // The page sends no audio for what A has: it's copied over first.
        let b = plan(&d.join("B")).unwrap().song;
        let lean = song_text(json!({ "m1": { "mime": "audio/wav" } }));
        let s = save(&b, &lean, Some(&a.dir)).unwrap();
        assert_eq!(s.copied, 3);
        assert_eq!(
            std::fs::read(b.dir.join("Media/m1.wav")).unwrap(),
            vec![1, 2]
        );
        assert!(b.dir.join("Versions/v1.version.json").is_file());
        assert!(b.dir.join("Exports/Mixes/mix.wav").is_file());
        assert!(!b.dir.join("notes.txt").exists());
        assert!(
            !b.dir.join("A.ripple").exists(),
            "the old song file isn't copied"
        );
        assert!(b.file.is_file());
        // Copying into itself does nothing.
        assert_eq!(copy_project(&a.dir, &a.dir).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_songs_folder_and_title() {
        let base = Path::new("/docs/Ripple Workspace");
        assert_eq!(song_dir(None, base, "My: Song"), base.join("My  Song"));
        assert_eq!(song_dir(None, base, ""), base.join("Untitled"));
        let s = SongFile {
            dir: PathBuf::from("/x/P"),
            file: PathBuf::from("/x/P/P.ripple"),
        };
        assert_eq!(song_dir(Some(&s), base, "Other"), PathBuf::from("/x/P"));
        assert_eq!(window_title("P", true), "• P · Ripple Workspace");
        assert_eq!(window_title("", false), "Untitled song · Ripple Workspace");
        assert_eq!(suggested_name("A/B"), "A B");
        assert_eq!(suggested_name(" "), "Untitled song");
    }
}
