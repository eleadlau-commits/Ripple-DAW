//! An export through the desktop engine, kept as small as it can be: the song is rendered
//! once straight into the bytes the page will fetch (`[frames: u32][left: f32 × frames][right:
//! f32 × frames]`, little-endian), and nothing else of that size is ever held. A loudness
//! target's passes stream the render through a fresh master chain a block at a time and
//! measure it as it goes (BS.1770 loudness, 4x true peak); only the chosen pass is written
//! back, in place. For a 10-minute song that is one 230 MB buffer, where rendering into two
//! vectors and copying them into a third took three.

use crate::{lined_up, Backend, Msg, RENDER_BLOCK};
use ripple_engine::master::{Loudness, TruePeak};
use ripple_engine::{Command, Config, Engine, Taps};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Frames a master pass reads at a time.
const PASS_BLOCK: usize = 4096;

/// What a pass measured: integrated loudness (LUFS, -inf when too short or quiet), true
/// peak and sample peak (gains).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measure {
    pub lufs: f32,
    pub true_peak: f32,
    pub peak: f32,
}

/// A rendered export waiting for the page.
#[derive(Debug, Default)]
pub struct Rendered {
    bytes: Vec<u8>,
}

impl Rendered {
    fn with_frames(frames: usize) -> Self {
        let mut bytes = vec![0u8; 4 + 8 * frames];
        bytes[..4].copy_from_slice(&(frames as u32).to_le_bytes());
        Self { bytes }
    }

    /// Wraps bytes in the page's layout (as [`Rendered::into_bytes`] gives them).
    pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        let n = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        (bytes.len() == 4 + 8 * n).then_some(Self { bytes })
    }

    pub fn frames(&self) -> usize {
        self.bytes.len().saturating_sub(4) / 8
    }

    fn at(&self, ch: usize, frame: usize) -> usize {
        4 + 4 * (ch * self.frames() + frame)
    }

    /// Reads `out.len()` frames of channel `ch` from `frame`.
    pub fn read(&self, ch: usize, frame: usize, out: &mut [f32]) {
        let at = self.at(ch, frame);
        let src = &self.bytes[at..at + 4 * out.len()];
        for (x, b) in out.iter_mut().zip(src.as_chunks::<4>().0) {
            *x = f32::from_le_bytes(*b);
        }
    }

    /// Writes `data` into channel `ch` from `frame`.
    pub fn write(&mut self, ch: usize, frame: usize, data: &[f32]) {
        let at = self.at(ch, frame);
        let dst = &mut self.bytes[at..at + 4 * data.len()];
        for (b, x) in dst.as_chunks_mut::<4>().0.iter_mut().zip(data) {
            *b = x.to_le_bytes();
        }
    }

    /// The bytes for the page (GET /render).
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// Reads like [`Rendered::read`], with silence past the end.
    fn read_padded(&self, ch: usize, frame: usize, out: &mut [f32]) {
        let have = self.frames().saturating_sub(frame).min(out.len());
        if have > 0 {
            self.read(ch, frame, &mut out[..have]);
        }
        out[have..].fill(0.0);
    }

    /// Runs every block through `f` (which may change it), measuring what `f` leaves; with
    /// `keep` the result is written back. The measuring (loudness and true peak, about as
    /// much work as a master chain) runs on a second thread alongside, a few blocks behind.
    /// `ahead`: frames `f` makes the sound late (a look-ahead limiter's): `f` hears that much
    /// first, unmeasured, and then reads that far ahead (silence past the end), so what comes
    /// out lines up with the render (export delay compensation).
    fn stream(
        &mut self,
        keep: bool,
        ahead: usize,
        mut f: impl FnMut(&mut [f32], &mut [f32]),
    ) -> Measure {
        let n = self.frames();
        let mut primed = 0;
        while primed < ahead {
            let k = PASS_BLOCK.min(ahead - primed);
            let (mut l, mut r) = (vec![0.0f32; k], vec![0.0f32; k]);
            self.read_padded(0, primed, &mut l);
            self.read_padded(1, primed, &mut r);
            f(&mut l, &mut r);
            primed += k;
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<(Vec<f32>, Vec<f32>)>(8);
        let (back_tx, back_rx) = std::sync::mpsc::channel::<(Vec<f32>, Vec<f32>)>();
        std::thread::scope(|s| {
            let meter = s.spawn(move || {
                let mut loud = Loudness::default();
                let mut tp = TruePeak::default();
                let mut peak = 0.0f32;
                for (l, r) in rx {
                    loud.process(&l, &r);
                    tp.process(&l, &r);
                    for (a, b) in l.iter().zip(&r) {
                        peak = peak.max(a.abs()).max(b.abs());
                    }
                    let _ = back_tx.send((l, r)); // the buffers, to use again
                }
                Measure {
                    lufs: loud.integrated(),
                    true_peak: tp.finish(),
                    peak,
                }
            });
            let mut done = 0;
            while done < n {
                let k = PASS_BLOCK.min(n - done);
                let (mut l, mut r) = back_rx
                    .try_recv()
                    .unwrap_or_else(|_| (vec![0.0f32; PASS_BLOCK], vec![0.0f32; PASS_BLOCK]));
                l.resize(k, 0.0);
                r.resize(k, 0.0);
                self.read_padded(0, done + ahead, &mut l);
                self.read_padded(1, done + ahead, &mut r);
                f(&mut l, &mut r);
                if keep {
                    self.write(0, done, &l);
                    self.write(1, done, &r);
                }
                if tx.send((l, r)).is_err() {
                    break;
                }
                done += k;
            }
            drop(tx);
            meter.join().expect("the meter thread")
        })
    }

    /// Measures the render as it is.
    pub fn measure(&mut self) -> Measure {
        self.stream(false, 0, |_, _| {})
    }

    /// One master pass: the render (a pre-master render: the song with the master chain off and
    /// its fader at 1) through a fresh master chain set by `chain` (the page's `masterfx` and
    /// `master` messages), measured. With `keep` the result replaces the render. The chain
    /// looks ahead as it does live; its delay is taken off, so the result lines up.
    pub fn master_pass(&mut self, chain: Vec<Msg>, keep: bool) -> Measure {
        let (mut b, mut engine) = Backend::new(pass_config());
        for m in chain {
            b.handle(m);
        }
        engine.master_offline(&mut [], &mut []); // takes the chain in
        let ahead = engine.master_latency() as usize;
        let m = self.stream(keep, ahead, |l, r| engine.master_offline(l, r));
        drop(engine);
        b.collect();
        m
    }

    /// Scales the render to a peak of -0.3 dBFS (the "peak" target), from what `m` measured
    /// of it; returns the measure of the result.
    pub fn normalize(&mut self, m: Measure) -> Measure {
        if m.peak <= 0.0 {
            return m;
        }
        let g = 10f32.powf(-0.3 / 20.0) / m.peak;
        self.stream(true, 0, |l, r| {
            for x in l.iter_mut().chain(r.iter_mut()) {
                *x *= g;
            }
        })
    }
}

/// An engine with nothing but a master: what a pass needs. Room for delay compensation as
/// the live engine has ([`crate::config`]), so the master's devices look ahead as they do live.
fn pass_config() -> Config {
    Config {
        max_block: PASS_BLOCK,
        tracks: 1,
        clips_per_track: 1,
        queue: 64,
        record_buffer: 0,
        max_latency: crate::config(PASS_BLOCK).max_latency,
        returns: 0,
        voices: 16,
        workers: 0,
    }
}

/// Renders `frames` frames of an offline engine (from [`Backend::offline`] or
/// [`OfflineBuild`]) straight into an export. See [`crate::render`].
pub fn render_export(engine: &mut Engine, frames: u64, progress: impl FnMut(f32)) -> Rendered {
    render_export_stems(engine, frames, progress).0
}

/// The same, with the stems its engine taps ([`OfflineBuild::with_stems`]) in one pass: the
/// master's render, then each stem's, in the order the stems were asked for.
pub fn render_export_stems(
    engine: &mut Engine,
    frames: u64,
    progress: impl FnMut(f32),
) -> (Rendered, Vec<Rendered>) {
    let total = frames as usize;
    let mut out = Rendered::with_frames(total);
    let mut stems: Vec<Rendered> = (0..engine.taps().map_or(0, Taps::len))
        .map(|_| Rendered::with_frames(total))
        .collect();
    crate::render_blocks(engine, frames, progress, |part, at, l, r| {
        let to = match part {
            None => &mut out,
            Some(i) => &mut stems[i],
        };
        to.write(0, at, l);
        to.write(1, at, r);
    });
    (out, stems)
}

/// Why a real-time render ([`render_realtime`]) gave no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealtimeError {
    /// No audio interface is open to play it through.
    NoInterface,
    /// Another real-time render is playing.
    Busy,
    /// Cancelled.
    Cancelled,
    /// The interface stopped (or was changed) before it finished.
    Stopped,
}

impl RealtimeError {
    /// What the page shows.
    pub fn message(self) -> &'static str {
        match self {
            Self::NoInterface => "no audio interface is open to render the hardware through",
            Self::Busy => "another real-time render is playing",
            Self::Cancelled => "cancelled",
            Self::Stopped => "the audio interface stopped during the render",
        }
    }
}

/// A render played by the audio callback ([`crate::external::Played`]): everything it writes
/// to is made before it starts, so a callback only plays the engine and copies.
struct Realtime {
    engine: Engine,
    out: Rendered,
    stems: Vec<Rendered>,
    lag: usize,
    tap_lags: Vec<usize>,
    total: usize,
    /// Frames to play (the export and the longest delay compensation), and played so far.
    end: usize,
    at: usize,
    sl: Vec<f32>,
    sr: Vec<f32>,
    /// Frames played, for the control side's progress.
    played: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    cancelled: bool,
}

impl crate::external::Played for Realtime {
    fn play(&mut self, frame: u64, frames: usize) -> bool {
        if self.cancel.load(Ordering::Relaxed) {
            self.cancelled = true;
            return true;
        }
        // On the callback's clock: its External devices send out with this callback's
        // outputs and hear its inputs. One callback's frames a callback, so it stays there.
        if self.engine.clock() != frame {
            self.engine.set_clock(frame);
        }
        let mut done = 0;
        while done < frames && self.at < self.end {
            // The first block is one frame, so the faders start at full level (as offline).
            let first = if self.at == 0 { 1 } else { RENDER_BLOCK };
            let n = first.min(self.end - self.at).min(frames - done);
            self.engine.process(&mut self.sl[..n], &mut self.sr[..n]);
            if let Some((from, at, len)) = lined_up(self.at, n, self.lag, self.total) {
                self.out.write(0, at, &self.sl[from..from + len]);
                self.out.write(1, at, &self.sr[from..from + len]);
            }
            if let Some(taps) = self.engine.taps() {
                for (i, &tl) in self.tap_lags.iter().enumerate() {
                    if let Some((from, at, len)) = lined_up(self.at, n, tl, self.total) {
                        let to = &mut self.stems[i];
                        to.write(0, at, &taps.channel(i, 0)[from..from + len]);
                        to.write(1, at, &taps.channel(i, 1)[from..from + len]);
                    }
                }
            }
            self.at += n;
            done += n;
        }
        self.played.store(self.at, Ordering::Relaxed);
        self.at >= self.end
    }
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any + Send> {
        self
    }
}

/// How often [`render_realtime`] looks at the render.
const POLL: Duration = Duration::from_millis(20);
/// How long a render may wait for its first callback before the interface counts as stopped.
const FIRST_CALLBACK: Duration = Duration::from_secs(3);

/// Renders like [`render_export_stems`], but in real time through the audio interface: for a
/// song with a device that hears it (an External Audio Effect or Instrument, CV In), whose
/// sound exists only as the interface plays (Live renders such a set in real time too). The
/// engine (from an [`OfflineBuild`], made [`OfflineBuild::realtime`]) is handed to the audio
/// callback ([`crate::external::begin_render`]) and played in step with the live engine, on
/// its clock: its devices send out and hear back with each callback, and the delay
/// compensation their saved latencies ask for lines the hardware up, as live. It takes as long
/// as the song (plus the compensation); `progress` hears 0..1 now and then, and `cancel`
/// stops it within a callback. Blocks this thread until it ends. The engine is freed here.
pub fn render_realtime(
    mut engine: Engine,
    frames: u64,
    mut progress: impl FnMut(f32),
    cancel: &Arc<AtomicBool>,
) -> Result<(Rendered, Vec<Rendered>), RealtimeError> {
    use crate::external::{begin_render, Busy, Ended};
    let total = frames as usize;
    let lag = engine.render_latency() as usize;
    let tap_lags: Vec<usize> = engine.taps().map_or(Vec::new(), |t| {
        (0..t.len())
            .map(|i| engine.tap_latency(t.lane(i)) as usize)
            .collect()
    });
    let end = total + tap_lags.iter().copied().fold(lag, usize::max);
    let stems = (0..tap_lags.len())
        .map(|_| Rendered::with_frames(total))
        .collect();
    engine.set_interface(true);
    let played = Arc::new(AtomicUsize::new(0));
    let job = Box::new(Realtime {
        engine,
        out: Rendered::with_frames(total),
        stems,
        lag,
        tap_lags,
        total,
        end,
        at: 0,
        sl: vec![0.0; RENDER_BLOCK],
        sr: vec![0.0; RENDER_BLOCK],
        played: played.clone(),
        cancel: cancel.clone(),
        cancelled: false,
    });
    let rendering = match begin_render(job) {
        Ok(r) => r,
        Err((_, Busy::NoInterface)) => return Err(RealtimeError::NoInterface),
        Err((_, Busy::Rendering)) => return Err(RealtimeError::Busy),
    };
    let asked = std::time::Instant::now();
    progress(0.0);
    let (job, ended) = loop {
        std::thread::sleep(POLL);
        if let Some(back) = rendering.poll() {
            break back;
        }
        if !rendering.started() && asked.elapsed() > FIRST_CALLBACK {
            if let Some(job) = rendering.withdraw() {
                drop(job);
                return Err(RealtimeError::Stopped);
            }
        }
        progress(played.load(Ordering::Relaxed) as f32 / end.max(1) as f32);
    };
    // The job made above.
    let job: Box<Realtime> = match job.into_any().downcast() {
        Ok(j) => j,
        Err(_) => return Err(RealtimeError::Stopped),
    };
    let Realtime {
        engine,
        out,
        stems,
        cancelled,
        at,
        ..
    } = *job;
    drop(engine); // its plug-ins' audio halves, before their control halves
    match ended {
        Ended::Closed => Err(RealtimeError::Stopped),
        Ended::Finished if cancelled => Err(RealtimeError::Cancelled),
        Ended::Finished if at < end => Err(RealtimeError::Stopped),
        Ended::Finished => {
            progress(1.0);
            Ok((out, stems))
        }
    }
}

/// Where an export's files go on the desktop: the song's own folder (`base`, the app's
/// projects folder, then the song's title), in its Exports folder; the file's name made safe
/// for Windows. None for a name with nothing left in it.
pub fn export_path(base: &Path, song: &str, name: &str) -> Option<PathBuf> {
    project_path(base, song, "Exports", name)
}

/// The folders of a song's own folder the page may write into: its exports, its frozen
/// tracks' recordings (Freeze), its versions (Save Version: each version's text and the
/// audio it plays, so copying the song's folder takes them along), the stems Separate to
/// Stems makes, its ARA plug-ins' edits (each document controller's archive), and its patch
/// devices' Pure Data patches (opened in Pd for editing and read back).
pub const PROJECT_FOLDERS: [&str; 6] = ["Exports", "Frozen", "Versions", "Stems", "ARA", "Patches"];

/// Where a file the page keeps goes in the song's own folder: `folder` one of
/// [`PROJECT_FOLDERS`] (anything else is refused), the name made safe for Windows.
pub fn project_path(base: &Path, song: &str, folder: &str, name: &str) -> Option<PathBuf> {
    if !PROJECT_FOLDERS.contains(&folder) {
        return None;
    }
    let song = safe_name(song).unwrap_or_else(|| "Untitled".into());
    folder_path(&base.join(song), folder, name)
}

/// [`project_path`] in a song folder already known (`dir`: a saved project's folder, see
/// [`crate::project`]): `folder` one of [`PROJECT_FOLDERS`], the name made safe for Windows.
pub fn folder_path(dir: &Path, folder: &str, name: &str) -> Option<PathBuf> {
    if !PROJECT_FOLDERS.contains(&folder) {
        return None;
    }
    Some(dir.join(folder).join(safe_name(name)?))
}

/// A file or folder name with what Windows refuses taken out (and no way up or across).
pub fn safe_name(s: &str) -> Option<String> {
    let clean: String = s
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let clean = clean.trim().trim_end_matches('.').trim().to_string();
    (!clean.is_empty() && clean != "." && clean != "..").then_some(clean)
}

/// Writes an export's bytes to `path` (making its folders); a name already there gets " 2",
/// " 3"... rather than being replaced. Returns where it went.
pub fn write_export(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("export");
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    let mut at = path.to_path_buf();
    let mut n = 2;
    while at.exists() {
        at = path.with_file_name(if ext.is_empty() {
            format!("{stem} {n}")
        } else {
            format!("{stem} {n}.{ext}")
        });
        n += 1;
    }
    std::fs::write(&at, bytes)?;
    Ok(at)
}

/// The files in one of a song's folders ([`PROJECT_FOLDERS`]), by name, sorted; none when the
/// folder isn't there yet (or isn't one of them).
pub fn list_project(base: &Path, song: &str, folder: &str) -> Vec<String> {
    let song = safe_name(song).unwrap_or_else(|| "Untitled".into());
    list_folder(&base.join(song), folder)
}

/// [`list_project`] in a song folder already known (a saved project's folder).
pub fn list_folder(dir: &Path, folder: &str) -> Vec<String> {
    let Some(dir) = folder_path(dir, folder, "x").and_then(|p| p.parent().map(Path::to_path_buf))
    else {
        return Vec::new();
    };
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .map(|it| {
            it.filter_map(Result::ok)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// Writes a file the page keeps under its own name (making its folders), replacing one already
/// there: a version's files are named once and never change.
pub fn write_project(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, bytes)
}

/// Building an export's song a little at a time, so the window's event loop keeps running
/// (status, meters, other messages) while its plug-ins load. Made from what it shares with the
/// live backend ([`Backend::offline_parts`]), so the live backend's lock is not held either.
pub struct OfflineBuild {
    backend: Backend,
    engine: Engine,
    messages: std::vec::IntoIter<Msg>,
    handled: usize,
    start: u64,
    stems: Vec<usize>,
}

impl OfflineBuild {
    pub fn new(parts: crate::OfflineParts, messages: Vec<Msg>, start: u64) -> Self {
        let (backend, engine) = Backend::from_parts(parts);
        Self {
            backend,
            engine,
            messages: messages.into_iter(),
            handled: 0,
            start,
            stems: Vec::new(),
        }
    }

    /// For [`render_realtime`]: its plug-ins load in VST3's real-time mode (each block has a
    /// callback's time, not as long as it takes). Before any message is handled.
    pub fn realtime(mut self) -> Self {
        self.backend.mode = ripple_vst3::Mode::Realtime;
        self
    }

    /// Taps these tracks (return r as `RETURN_LANE + r`) after their faders while it renders:
    /// stems in one pass ([`render_export_stems`]).
    pub fn with_stems(mut self, stems: Vec<usize>) -> Self {
        self.stems = stems;
        self
    }

    /// Handles messages for about `budget` (at least one; a plug-in loading takes what it
    /// takes). True when every message is in.
    pub fn step(&mut self, budget: std::time::Duration) -> bool {
        let t0 = std::time::Instant::now();
        loop {
            let Some(m) = self.messages.next() else {
                return true;
            };
            self.backend.handle(m);
            self.handled += 1;
            // The queue holds 16k commands: let the engine take them now and then.
            if self.handled.is_multiple_of(4096) {
                self.engine.process(&mut [], &mut []);
                self.backend.collect();
            }
            if t0.elapsed() >= budget {
                return self.messages.len() == 0;
            }
        }
    }

    /// The song, at its start and playing: render it with [`render_export`] (on any thread);
    /// drop the backend on this one afterwards (it holds the plug-ins' control halves).
    pub fn finish(mut self) -> (Backend, Engine) {
        while !self.step(std::time::Duration::from_secs(3600)) {}
        let Self {
            mut backend,
            mut engine,
            start,
            stems,
            ..
        } = self;
        if !stems.is_empty() {
            let taps = Taps::new(&stems, crate::RENDER_BLOCK);
            backend.send_command(Command::SetTaps(Some(Box::new(taps))));
        }
        backend.start_offline(&mut engine, start);
        (backend, engine)
    }
}
