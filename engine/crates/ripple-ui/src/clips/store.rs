//! Where the clip painters get recordings' overviews: [`PeaksStore`] asks a [`MediaSource`]
//! for each recording's audio and makes its [`Peaks`] off the UI thread.
//!
//! - Desktop: worker threads (two at most) read the WAV and build the overview; each is kept
//!   in the song's own folder (`Peaks/<media>.peaks`, one folder per project: copying the
//!   folder takes them along, deleting them only costs a rebuild) and read from there next time
//!   when the recording is unchanged ([`SourceKey`]).
//! - Browser (wasm32, no threads): the same [`PeaksJob`] runs a budget of frames per UI frame
//!   ([`PeaksStore::poll`]); the page may also hand in overviews it already has
//!   ([`PeaksStore::insert`], [`Peaks::from_bytes`]).
//!
//! [`PeaksStore::get`] never blocks: a recording not ready yet draws as a plain clip body.

use std::collections::HashMap;
use std::sync::Arc;

use super::peaks::{Peaks, PeaksJob, SourceKey};

/// A recording's audio, as the source has it.
pub enum MediaData {
    /// A WAV file (desktop).
    #[cfg(not(target_arch = "wasm32"))]
    File(std::path::PathBuf),
    /// A WAV file's bytes (browser, tests).
    Bytes(Arc<[u8]>),
    /// An overview made elsewhere.
    Peaks(Arc<Peaks>),
}

/// Finds a recording's audio by its media id (the song's `media`).
pub trait MediaSource: Send + Sync {
    fn open(&self, media: &str) -> Option<MediaData>;
    /// Where overviews are kept between sessions (desktop: the song folder's `Peaks`).
    #[cfg(not(target_arch = "wasm32"))]
    fn cache_dir(&self) -> Option<std::path::PathBuf> {
        None
    }
}

/// A song's own folder (desktop): its recordings are `<id>.media` files (today's app's
/// autosave.js `mediaFile`) in the folder or its `Versions`, or `<id>.wav`; overviews go in
/// `Peaks`.
#[cfg(not(target_arch = "wasm32"))]
pub struct SongFolder(pub std::path::PathBuf);

/// autosave.js mediaFile's name for a media id (without its extension).
pub fn media_file_stem(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    let mut run = false;
    for ch in id.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
            run = false;
        } else if !run {
            out.push('_');
            run = true;
        }
    }
    out
}

#[cfg(not(target_arch = "wasm32"))]
impl MediaSource for SongFolder {
    fn open(&self, media: &str) -> Option<MediaData> {
        let stem = media_file_stem(media);
        for dir in [self.0.clone(), self.0.join("Versions")] {
            for ext in ["media", "wav"] {
                let p = dir.join(format!("{stem}.{ext}"));
                if p.is_file() {
                    return Some(MediaData::File(p));
                }
            }
        }
        None
    }
    fn cache_dir(&self) -> Option<std::path::PathBuf> {
        Some(self.0.join("Peaks"))
    }
}

/// Recordings held in memory (the browser's files, tests): media id → WAV bytes.
#[derive(Default)]
pub struct MemorySource(pub std::sync::Mutex<HashMap<String, Arc<[u8]>>>);

impl MemorySource {
    pub fn add(&self, media: &str, wav: Vec<u8>) {
        if let Ok(mut m) = self.0.lock() {
            m.insert(media.to_string(), wav.into());
        }
    }
}

impl MediaSource for MemorySource {
    fn open(&self, media: &str) -> Option<MediaData> {
        self.0
            .lock()
            .ok()?
            .get(media)
            .cloned()
            .map(MediaData::Bytes)
    }
}

/// A recording's overview, as far as the store has it.
#[derive(Clone)]
pub enum PeaksState {
    Pending,
    Ready(Arc<Peaks>),
    /// No audio for it, or not a WAV the reader knows: it draws as a plain body.
    Failed(String),
}

type Done = (String, Result<Peaks, String>);
/// A recording's bytes being read in the browser.
#[cfg(target_arch = "wasm32")]
type WebJob = PeaksJob<std::io::Cursor<Arc<[u8]>>>;

/// See the module's words.
pub struct PeaksStore {
    source: Arc<dyn MediaSource>,
    states: HashMap<String, PeaksState>,
    /// Counts overviews arrived (a view drawn without one can tell it should draw again).
    pub generation: u64,
    repaint: Option<egui::Context>,
    #[cfg(not(target_arch = "wasm32"))]
    workers: Option<Workers>,
    /// The browser's jobs, a budget of frames each poll.
    #[cfg(target_arch = "wasm32")]
    jobs: Vec<(String, WebJob)>,
}

/// Frames read per [`PeaksStore::poll`] in the browser (~3 ms of a frame's time).
#[cfg(target_arch = "wasm32")]
pub const WEB_FRAMES_PER_POLL: usize = 1 << 19;

impl PeaksStore {
    pub fn new(source: Arc<dyn MediaSource>) -> PeaksStore {
        PeaksStore {
            source,
            states: HashMap::new(),
            generation: 0,
            repaint: None,
            #[cfg(not(target_arch = "wasm32"))]
            workers: None,
            #[cfg(target_arch = "wasm32")]
            jobs: Vec::new(),
        }
    }

    /// A store with no recordings (every audio clip draws as a plain body until some arrive).
    pub fn empty() -> PeaksStore {
        PeaksStore::new(Arc::new(MemorySource::default()))
    }

    /// Asks for a repaint of `ctx` when an overview arrives.
    pub fn repaint_on_arrival(&mut self, ctx: &egui::Context) {
        self.repaint = Some(ctx.clone());
    }

    /// An overview made elsewhere (the page's, a test's).
    pub fn insert(&mut self, media: &str, peaks: Arc<Peaks>) {
        self.states
            .insert(media.to_string(), PeaksState::Ready(peaks));
        self.generation += 1;
    }

    /// The state of `media`, without asking for it.
    pub fn state(&self, media: &str) -> Option<&PeaksState> {
        self.states.get(media)
    }

    /// The overview of `media` when ready; otherwise starts making it (once) and returns None.
    pub fn get(&mut self, media: &str) -> Option<Arc<Peaks>> {
        match self.states.get(media) {
            Some(PeaksState::Ready(p)) => return Some(p.clone()),
            Some(_) => return None,
            None => {}
        }
        self.start(media);
        match self.states.get(media) {
            Some(PeaksState::Ready(p)) => Some(p.clone()),
            _ => None,
        }
    }

    fn start(&mut self, media: &str) {
        let data = self.source.open(media);
        let state = match data {
            None => PeaksState::Failed("no audio".into()),
            Some(MediaData::Peaks(p)) => {
                self.generation += 1;
                PeaksState::Ready(p)
            }
            #[cfg(not(target_arch = "wasm32"))]
            Some(d) => {
                let cache = self.source.cache_dir();
                let w = self.workers.get_or_insert_with(Workers::new);
                w.send(media.to_string(), d, cache, self.repaint.clone());
                PeaksState::Pending
            }
            #[cfg(target_arch = "wasm32")]
            Some(MediaData::Bytes(b)) => {
                let key = SourceKey::of_bytes(&b);
                match PeaksJob::new(std::io::Cursor::new(b), key) {
                    Ok(j) => {
                        self.jobs.push((media.to_string(), j));
                        PeaksState::Pending
                    }
                    Err(e) => PeaksState::Failed(e.to_string()),
                }
            }
        };
        self.states.insert(media.to_string(), state);
    }

    /// Takes in the overviews made since last asked (call once a frame). True if any arrived.
    pub fn poll(&mut self) -> bool {
        let mut done: Vec<Done> = Vec::new();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(w) = &self.workers {
            while let Ok(d) = w.rx.try_recv() {
                done.push(d);
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut budget = WEB_FRAMES_PER_POLL;
            while budget > 0 && !self.jobs.is_empty() {
                let step = budget.min(1 << 16);
                budget -= step;
                let finished = match self.jobs[0].1.step(step) {
                    Ok(f) => f,
                    Err(e) => {
                        let (m, _) = self.jobs.remove(0);
                        done.push((m, Err(e.to_string())));
                        continue;
                    }
                };
                if finished {
                    let (m, j) = self.jobs.remove(0);
                    done.push((m, Ok(j.finish())));
                }
            }
            if !self.jobs.is_empty() {
                if let Some(c) = &self.repaint {
                    c.request_repaint();
                }
            }
        }
        let any = !done.is_empty();
        for (m, r) in done {
            let s = match r {
                Ok(p) => PeaksState::Ready(Arc::new(p)),
                Err(e) => PeaksState::Failed(e),
            };
            self.states.insert(m, s);
            self.generation += 1;
        }
        any
    }

    /// Whether any overview is still being made.
    pub fn busy(&self) -> bool {
        self.states
            .values()
            .any(|s| matches!(s, PeaksState::Pending))
    }

    /// Waits (desktop) until nothing is being made, or `timeout` passes. For tests and the
    /// snapshot harness.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait(&mut self, timeout: std::time::Duration) -> bool {
        let end = std::time::Instant::now() + timeout;
        loop {
            self.poll();
            if !self.busy() {
                return true;
            }
            if std::time::Instant::now() > end {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

// ---- The desktop's workers ----

#[cfg(not(target_arch = "wasm32"))]
struct Job {
    media: String,
    data: MediaData,
    cache: Option<std::path::PathBuf>,
    repaint: Option<egui::Context>,
}

#[cfg(not(target_arch = "wasm32"))]
struct Workers {
    tx: std::sync::mpsc::Sender<Job>,
    rx: std::sync::mpsc::Receiver<Done>,
}

/// How many threads make overviews (they read files and count: two keep the UI's core free).
#[cfg(not(target_arch = "wasm32"))]
pub const WORKERS: usize = 2;

#[cfg(not(target_arch = "wasm32"))]
impl Workers {
    fn new() -> Workers {
        use std::sync::{mpsc, Mutex};
        let (tx, jobs) = mpsc::channel::<Job>();
        let (done_tx, rx) = mpsc::channel::<Done>();
        let jobs = Arc::new(Mutex::new(jobs));
        for i in 0..WORKERS {
            let jobs = jobs.clone();
            let done = done_tx.clone();
            let _ = std::thread::Builder::new()
                .name(format!("ripple-peaks-{i}"))
                .spawn(move || loop {
                    let job = match jobs.lock().map(|r| r.recv()) {
                        Ok(Ok(j)) => j,
                        _ => return,
                    };
                    let r = make(&job.data, job.cache.as_deref(), &job.media);
                    if done.send((job.media, r)).is_err() {
                        return;
                    }
                    if let Some(c) = job.repaint {
                        c.request_repaint();
                    }
                });
        }
        Workers { tx, rx }
    }

    fn send(
        &self,
        media: String,
        data: MediaData,
        cache: Option<std::path::PathBuf>,
        repaint: Option<egui::Context>,
    ) {
        let _ = self.tx.send(Job {
            media,
            data,
            cache,
            repaint,
        });
    }
}

/// The cache file of `media` in `dir`.
#[cfg(not(target_arch = "wasm32"))]
pub fn cache_path(dir: &std::path::Path, media: &str) -> std::path::PathBuf {
    dir.join(format!("{}.peaks", media_file_stem(media)))
}

/// Makes (or reads back from the cache) one overview.
#[cfg(not(target_arch = "wasm32"))]
fn make(data: &MediaData, cache: Option<&std::path::Path>, media: &str) -> Result<Peaks, String> {
    use std::io::BufReader;
    let err = |e: std::io::Error| e.to_string();
    fn run<R: std::io::Read>(mut job: PeaksJob<R>) -> Result<Peaks, String> {
        while !job.step(1 << 16).map_err(|e| e.to_string())? {}
        Ok(job.finish())
    }
    match data {
        MediaData::Peaks(p) => Ok((**p).clone()),
        MediaData::Bytes(b) => run(PeaksJob::new(
            std::io::Cursor::new(b.clone()),
            SourceKey::of_bytes(b),
        )
        .map_err(err)?),
        MediaData::File(path) => {
            let mut f = std::fs::File::open(path).map_err(err)?;
            let key = SourceKey::of_reader(&mut f).map_err(err)?;
            let cached = cache.map(|d| cache_path(d, media));
            if let Some(p) = cached.as_ref().and_then(|c| std::fs::read(c).ok()) {
                if let Some(p) = Peaks::from_bytes(&p).filter(|p| p.key == key) {
                    return Ok(p);
                }
            }
            let peaks =
                run(PeaksJob::new(BufReader::with_capacity(1 << 20, f), key).map_err(err)?)?;
            if let Some(c) = cached {
                // Through a temporary file, so a reader never sees half of one. A cache that
                // can't be written only costs a rebuild next time.
                let _ = c.parent().map(std::fs::create_dir_all);
                let tmp = c.with_extension("peaks.writing");
                if std::fs::write(&tmp, peaks.to_bytes()).is_ok() {
                    let _ = std::fs::rename(&tmp, &c);
                }
            }
            Ok(peaks)
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::clips::peaks::wav_f32;
    use std::time::Duration;

    fn tone(n: usize) -> Vec<f32> {
        (0..n).map(|i| ((i as f32) * 0.01).sin() * 0.5).collect()
    }

    #[test]
    fn names_media_files_as_todays_app() {
        assert_eq!(media_file_stem("m-1a2b"), "m-1a2b");
        assert_eq!(media_file_stem("a b/c::d"), "a_b_c_d");
    }

    #[test]
    fn makes_overviews_off_the_ui_thread() {
        let src = Arc::new(MemorySource::default());
        src.add("a", wav_f32(48000, &[&tone(48000)]));
        src.add("bad", b"not a wav".to_vec());
        let mut s = PeaksStore::new(src);
        assert!(s.get("a").is_none(), "never blocks");
        assert!(s.get("missing").is_none());
        assert!(matches!(s.state("missing"), Some(PeaksState::Failed(_))));
        s.get("bad");
        assert!(s.wait(Duration::from_secs(20)));
        let p = s.get("a").expect("made");
        assert_eq!(p.frames, 48000);
        assert!(matches!(s.state("bad"), Some(PeaksState::Failed(_))));
        assert!(s.generation >= 2);
    }

    #[test]
    fn keeps_overviews_in_the_song_folder_and_rebuilds_when_the_file_changes() {
        let dir = std::env::temp_dir().join(format!("ripple-peaks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Versions")).unwrap();
        let wav = dir.join("Versions").join("m_1.media");
        std::fs::write(&wav, wav_f32(48000, &[&tone(9600)])).unwrap();
        let folder = Arc::new(SongFolder(dir.clone()));
        let mut s = PeaksStore::new(folder.clone());
        s.get("m 1");
        assert!(s.wait(Duration::from_secs(20)));
        assert_eq!(s.get("m 1").unwrap().frames, 9600);
        let cached = cache_path(&dir.join("Peaks"), "m 1");
        let bytes = std::fs::read(&cached).expect("kept in the song folder");
        assert_eq!(Peaks::from_bytes(&bytes).unwrap().frames, 9600);
        // A store started afresh reads it back; a changed recording is made again.
        let mut s2 = PeaksStore::new(folder.clone());
        s2.get("m 1");
        assert!(s2.wait(Duration::from_secs(20)));
        assert_eq!(s2.get("m 1").unwrap().frames, 9600);
        std::fs::write(&wav, wav_f32(48000, &[&tone(4800)])).unwrap();
        let mut s3 = PeaksStore::new(folder);
        s3.get("m 1");
        assert!(s3.wait(Duration::from_secs(20)));
        assert_eq!(s3.get("m 1").unwrap().frames, 4800);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
