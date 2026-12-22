//! Autosave on disk (N7a), the native app's side of the page's autosave.js: while the song has
//! unsaved changes it is kept in the settings folder (never the song's own file), about 30 s
//! after a change (Settings: Autosave every…), written by a thread of its own so the UI never
//! waits on the disk. A save to the song's file (or leaving it deliberately: Don't save, New,
//! Open) clears it.
//!
//! The page keeps its copy in the browser's storage (IndexedDB, inside WebView2 for the desktop
//! app), which nothing outside the page reads; so the native app keeps its own, in a form any
//! Ripple app can open: each session (one running app) is a folder holding a project
//! (`ripple_native::project`: `Song.ripple` and `Media/`, each recording written once) and a
//! `record.json` (title, when, the project the song belongs to). The session holds an
//! exclusive lock on its `lock` file while it runs; a folder whose lock can be taken was left
//! behind by an app that crashed, was killed, or closed with unsaved changes, and is offered
//! (or restored) at the next start ([`recovery_plan`], as the page's).
//!
//! ```text
//! <settings>/Autosave/<session>/lock
//!                              /record.json   { session, title, savedAt, source, crashed }
//!                              /Song.ripple   the song, its files by path
//!                              /Media/<id>.wav
//! <settings>/Autosave/crash-<when>.txt         what a panic said (the panic hook)
//! ```

use ripple_native::project::{self, SongFile};
use ripple_song::json::{parse, Obj, Value};
use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

/// How long after a change the song is kept (the page's EVERY).
pub const EVERY_S: f64 = 30.0;
/// The choices Settings offers (seconds).
pub const EVERY_CHOICES: [f64; 5] = [10.0, 30.0, 60.0, 120.0, 300.0];
/// Records kept at most (the newest), as the page's KEEP.
pub const KEEP: usize = 8;
const SONG: &str = "Song.ripple";
const RECORD: &str = "record.json";
const LOCK: &str = "lock";

/// The settings folder (`%APPDATA%\Ripple Workspace`, `~/.config/ripple-workspace`), as the
/// prefs file's.
pub fn settings_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Ripple Workspace"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|c| c.join("ripple-workspace"))
    }
}

/// Where autosaves go on this computer.
pub fn default_root() -> PathBuf {
    settings_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Autosave")
}

/// A song another session left behind.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub session: String,
    pub dir: PathBuf,
    pub title: String,
    /// When it was kept (ms since 1970).
    pub saved_at: f64,
    /// The song file it belongs to (Save writes there again), if it was saved before.
    pub source: Option<PathBuf>,
    /// Written by the panic hook's catch, as the app went down.
    pub crashed: bool,
}

impl Record {
    pub fn song_file(&self) -> PathBuf {
        self.dir.join(SONG)
    }
}

/// What to do at the start with what was left (autosave.js recoveryPlan): `opening`, the app
/// was given a song to open; `untouched`, the song open is a new, unchanged one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Nothing to recover.
    None,
    /// Restore it at once ("Recovered"): nothing is replaced.
    Restore,
    /// Ask ("Recover unsaved changes?"): another song is open or opening.
    Offer,
}

pub fn recovery_plan(pending: usize, opening: bool, untouched: bool) -> Plan {
    if pending == 0 {
        Plan::None
    } else if !opening && untouched {
        Plan::Restore
    } else {
        Plan::Offer
    }
}

/// What the writer thread does.
enum Job {
    /// The song (`text`, its files lean where `Media/` has them) into the session's folder.
    Write { text: String, record: String },
    /// The session's copy goes (saved, or left deliberately).
    Clear,
    /// Waits for the jobs before it (tests).
    Sync(mpsc::Sender<()>),
}

/// The writer's news.
#[derive(Debug, Default)]
pub struct Shared {
    /// Writes done and failed.
    pub writes: usize,
    pub error: Option<String>,
    /// A write failed: send every file whole next time.
    pub lost_media: bool,
}

/// This session's autosave.
pub struct Store {
    pub root: PathBuf,
    pub session: String,
    pub dir: PathBuf,
    /// Held while the app runs: others see the session is alive.
    _lock: Option<File>,
    tx: mpsc::Sender<Job>,
    pub shared: Arc<Mutex<Shared>>,
    /// Media ids sent to the writer whole (its `Media/` has them, or will).
    sent: HashSet<String>,
    /// A copy is on disk (cleared when the song is saved).
    pub has_record: bool,
}

impl Store {
    /// Starts this session's autosave under `root` (made if needed).
    pub fn open(root: &Path) -> Store {
        let session = format!("{}-{:x}", std::process::id(), crate::open::now_ms() as u64);
        let dir = root.join(&session);
        let _ = std::fs::create_dir_all(&dir);
        let lock = File::create(dir.join(LOCK))
            .ok()
            .filter(|f| f.lock().is_ok());
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (tx, rx) = mpsc::channel::<Job>();
        let (d, sh) = (dir.clone(), shared.clone());
        let _ = std::thread::Builder::new()
            .name("ripple-autosave".into())
            .spawn(move || writer(d, rx, sh));
        Store {
            root: root.to_path_buf(),
            session,
            dir,
            _lock: lock,
            tx,
            shared,
            sent: HashSet::new(),
            has_record: false,
        }
    }

    /// Keeps the song: `files` is its `files` object (media id → `{ mime, data }`); the files
    /// already sent go lean (`{ mime }`), so a recording is copied and written once.
    pub fn write(&mut self, song: &ripple_song::Song, record: &Obj, now_ms: f64) {
        let lost = self
            .shared
            .lock()
            .map(|mut s| std::mem::take(&mut s.lost_media))
            .unwrap_or(false);
        if lost {
            self.sent.clear();
        }
        let files = lean_files(song.files(), &mut self.sent);
        let text = song.save_with_files(now_ms, &files.to_json());
        let mut rec = record.clone();
        rec.insert("session", Value::from(self.session.as_str()));
        rec.insert("savedAt", Value::Num(now_ms));
        let _ = self.tx.send(Job::Write {
            text,
            record: Value::Obj(rec).to_json(),
        });
        self.has_record = true;
    }

    /// Writes the whole song now, on this thread (the panic catch: the writer may never run
    /// again). Every file whole, as the writer may not have finished the last one.
    pub fn write_now(
        &mut self,
        song: &ripple_song::Song,
        record: &Obj,
        now_ms: f64,
    ) -> Result<(), String> {
        let text = song.save(now_ms);
        let mut rec = record.clone();
        rec.insert("session", Value::from(self.session.as_str()));
        rec.insert("savedAt", Value::Num(now_ms));
        write_record(&self.dir, &text, &Value::Obj(rec).to_json())?;
        self.has_record = true;
        Ok(())
    }

    /// The copy goes (the song was saved, or deliberately left).
    pub fn clear(&mut self) {
        if self.has_record {
            let _ = self.tx.send(Job::Clear);
            self.sent.clear();
            self.has_record = false;
        }
    }

    /// Waits until the writer has done what it was given (tests; the app's close).
    pub fn settle(&self) {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(Job::Sync(tx)).is_ok() {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(20));
        }
    }

    /// What other sessions left behind, newest first.
    pub fn pending(&self) -> Vec<Record> {
        pending(&self.root, &self.session)
    }
}

/// `files` with the ones in `sent` as `{ mime }` only; the rest whole (and added to `sent`).
fn lean_files(files: &Value, sent: &mut HashSet<String>) -> Value {
    let mut out = Obj::new();
    if let Some(o) = files.as_obj() {
        for (id, f) in o.iter() {
            if sent.contains(id.as_str()) {
                let mut lean = Obj::new();
                if let Some(m) = f.get("mime") {
                    lean.insert("mime", m.clone());
                }
                out.insert(id.as_str(), Value::Obj(lean));
            } else {
                if f.get("data").is_some() {
                    sent.insert(id.to_string());
                }
                out.insert(id.as_str(), f.clone());
            }
        }
    }
    Value::Obj(out)
}

fn writer(dir: PathBuf, rx: mpsc::Receiver<Job>, shared: Arc<Mutex<Shared>>) {
    while let Ok(job) = rx.recv() {
        match job {
            Job::Write { text, record } => {
                let r = write_record(&dir, &text, &record);
                if let Ok(mut s) = shared.lock() {
                    s.writes += 1;
                    match r {
                        Ok(()) => s.error = None,
                        Err(e) => {
                            s.error = Some(e);
                            s.lost_media = true;
                        }
                    }
                }
            }
            Job::Clear => clear_dir(&dir),
            Job::Sync(done) => {
                let _ = done.send(());
            }
        }
    }
}

/// The song into `dir` (a project: media first, then the song file in one step), then the
/// record that names it.
fn write_record(dir: &Path, text: &str, record: &str) -> Result<(), String> {
    let song = SongFile {
        dir: dir.to_path_buf(),
        file: dir.join(SONG),
    };
    project::save(&song, text, None).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{RECORD}.tmp"));
    std::fs::write(&tmp, record).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(RECORD)).map_err(|e| e.to_string())
}

/// Takes a session's copy away (its lock file stays while the session runs).
fn clear_dir(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(RECORD));
    let _ = std::fs::remove_file(dir.join(SONG));
    let _ = std::fs::remove_dir_all(dir.join(project::MEDIA));
}

/// Reads a session's record, if it has one.
fn read_record(dir: &Path) -> Option<Record> {
    let text = std::fs::read_to_string(dir.join(RECORD)).ok()?;
    let v = parse(&text).ok()?;
    if !dir.join(SONG).is_file() {
        return None;
    }
    Some(Record {
        session: dir.file_name()?.to_string_lossy().into_owned(),
        dir: dir.to_path_buf(),
        title: v
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Untitled")
            .to_string(),
        saved_at: v.get("savedAt").and_then(Value::as_f64).unwrap_or(0.0),
        source: v
            .get("source")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from),
        crashed: v.get("crashed") == Some(&Value::Bool(true)),
    })
}

/// Whether the session in `dir` is running (its lock is held).
fn alive(dir: &Path) -> bool {
    let Ok(f) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join(LOCK))
    else {
        return false;
    };
    match f.try_lock() {
        Ok(()) => {
            let _ = f.unlock();
            false
        }
        Err(_) => true,
    }
}

/// The records under `root` that sessions other than `mine` left (not running), newest first;
/// empty folders of finished sessions are tidied away, and only the newest [`KEEP`] stay.
pub fn pending(root: &Path, mine: &str) -> Vec<Record> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let dir = e.path();
        if !dir.is_dir() || e.file_name().to_string_lossy() == mine || alive(&dir) {
            continue;
        }
        match read_record(&dir) {
            Some(r) => out.push(r),
            None => {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    out.sort_by(|a, b| b.saved_at.total_cmp(&a.saved_at));
    for old in out.split_off(out.len().min(KEEP)) {
        let _ = std::fs::remove_dir_all(&old.dir);
    }
    out
}

/// Opens a record's song: its text with every file inline (ripple-song reads it).
pub fn load(r: &Record) -> Result<String, String> {
    project::open(&r.song_file()).map(|o| o.text)
}

/// Takes a record away (recovered into this session, or discarded).
pub fn discard(r: &Record) {
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_follows_the_page() {
        assert_eq!(recovery_plan(0, false, true), Plan::None);
        assert_eq!(recovery_plan(1, false, true), Plan::Restore);
        assert_eq!(recovery_plan(1, true, true), Plan::Offer);
        assert_eq!(recovery_plan(2, false, false), Plan::Offer);
    }

    #[test]
    fn files_sent_once_go_lean() {
        let files = parse(
            r#"{"a":{"mime":"audio/wav","data":"AAAA"},"b":{"mime":"audio/wav","data":"BBBB"}}"#,
        )
        .unwrap();
        let mut sent = HashSet::new();
        let first = lean_files(&files, &mut sent);
        assert_eq!(
            first
                .get("a")
                .and_then(|f| f.get("data"))
                .and_then(Value::as_str),
            Some("AAAA")
        );
        let second = lean_files(&files, &mut sent);
        assert!(second.get("a").and_then(|f| f.get("data")).is_none());
        assert_eq!(
            second
                .get("b")
                .and_then(|f| f.get("mime"))
                .and_then(Value::as_str),
            Some("audio/wav")
        );
    }

    #[test]
    fn a_running_session_is_not_offered_and_a_dead_one_is() {
        let root =
            std::env::temp_dir().join(format!("ripple-autosave-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let song = crate::open::open_text(crate::open::DEMO).unwrap();
        let mut rec = Obj::new();
        rec.insert("title", Value::from("Demo"));
        let mut a = Store::open(&root);
        a.write(&song, &rec, 1000.0);
        a.settle();
        let b = Store::open(&root);
        // `a` still runs: its lock is held.
        assert!(b.pending().is_empty());
        drop(a); // as a crash: the lock goes with the process
        let p = b.pending();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].title, "Demo");
        let text = load(&p[0]).unwrap();
        assert!(crate::open::open_text(&text).is_ok());
        discard(&p[0]);
        assert!(b.pending().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
