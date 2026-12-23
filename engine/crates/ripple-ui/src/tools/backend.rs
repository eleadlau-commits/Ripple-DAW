//! Where Separate to Stems and Convert to MIDI run: the desktop app's own Demucs (ripple-stems'
//! jobs: ONNX Runtime on every core but one, the model downloaded once and shared with the
//! Ripple Stems plug-in, as the web desktop app's `/stems` routes), and the conversions on a
//! thread of their own (melody and drums: ripple-stems' `tomidi`; harmony: Basic Pitch through
//! the same ONNX Runtime). Tests hand in the page's stand-ins (ml-jobs.js mock: each stem a
//! quarter of the mix, the harmony a C major chord), so no model is needed.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ripple_plugin_stems::basicpitch::{self, PitchNetwork};
use ripple_plugin_stems::demucs::{Error, Quality, Stems, Stereo};
use ripple_plugin_stems::tomidi::{self, Note};

/// A separation's progress.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// "download", "load", "run", "done", "error" or "cancelled".
    pub phase: String,
    pub share: f32,
    pub error: Option<String>,
}

/// The separator: Demucs in the background, a job per part.
pub trait Separator {
    /// Whether the model still has to be downloaded.
    fn model_missing(&self) -> bool;
    /// Starts separating a 48 kHz recording, only the frames `keep` of the stems kept.
    fn start(&self, left: Vec<f32>, right: Vec<f32>, quality: Quality, keep: Range<usize>) -> u64;
    fn status(&self, id: u64) -> Option<Status>;
    /// A finished job's stems (drums, bass, other, vocals: the model's order).
    fn take(&self, id: u64) -> Option<Stems>;
    fn cancel(&self, id: u64);
}

/// The desktop's Demucs.
#[derive(Default)]
pub struct Demucs {
    jobs: ripple_plugin_stems::jobs::Jobs,
}

impl Separator for Demucs {
    fn model_missing(&self) -> bool {
        !ripple_plugin_stems::runtime::have_model()
    }
    fn start(&self, left: Vec<f32>, right: Vec<f32>, quality: Quality, keep: Range<usize>) -> u64 {
        self.jobs.start_part(left, right, quality, Some(keep))
    }
    fn status(&self, id: u64) -> Option<Status> {
        let v = self.jobs.status(id)?;
        Some(Status {
            phase: v["phase"].as_str().unwrap_or("error").to_string(),
            share: v["share"].as_f64().unwrap_or(0.0) as f32,
            error: v["error"].as_str().map(String::from),
        })
    }
    fn take(&self, id: u64) -> Option<Stems> {
        self.jobs.take_stems(id)
    }
    fn cancel(&self, id: u64) {
        self.jobs.cancel(id)
    }
}

/// The page's stand-in (ml-jobs.js mockDemucs): each stem a quarter of the mix. A job is
/// "run" at half way for its first thirty looks and done on the next, so a test sees its
/// progress.
#[derive(Default)]
pub struct Mock {
    jobs: Mutex<Vec<(u64, Stems, u32, bool)>>,
    next: std::sync::atomic::AtomicU64,
    /// Starts that were asked (tests read them): (frames sent, keep).
    pub started: Mutex<Vec<(usize, Range<usize>)>>,
}

impl Separator for Mock {
    fn model_missing(&self) -> bool {
        false
    }
    fn start(&self, left: Vec<f32>, right: Vec<f32>, _: Quality, keep: Range<usize>) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        self.started
            .lock()
            .unwrap()
            .push((left.len(), keep.clone()));
        let q = |x: &[f32]| {
            x[keep.clone()]
                .iter()
                .map(|v| v / 4.0)
                .collect::<Vec<f32>>()
        };
        let one = Stereo {
            left: q(&left),
            right: q(&right),
        };
        let stems = [one.clone(), one.clone(), one.clone(), one];
        self.jobs.lock().unwrap().push((id, stems, 0, false));
        id
    }
    fn status(&self, id: u64) -> Option<Status> {
        let mut jobs = self.jobs.lock().unwrap();
        let j = jobs.iter_mut().find(|j| j.0 == id)?;
        j.2 += 1;
        let (phase, share) = if j.3 {
            ("cancelled", 0.0)
        } else if j.2 <= 30 {
            ("run", 0.5)
        } else {
            ("done", 1.0)
        };
        Some(Status {
            phase: phase.into(),
            share,
            error: None,
        })
    }
    fn take(&self, id: u64) -> Option<Stems> {
        let mut jobs = self.jobs.lock().unwrap();
        let i = jobs.iter().position(|j| j.0 == id && !j.3)?;
        Some(jobs.remove(i).1)
    }
    fn cancel(&self, id: u64) {
        if let Some(j) = self.jobs.lock().unwrap().iter_mut().find(|j| j.0 == id) {
            j.3 = true;
        }
    }
}

/// What a conversion transcribes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Harmony,
    Melody,
    Drums,
}

impl Kind {
    /// The track's and the clip's word (convert.js KINDS name).
    pub fn name(self) -> &'static str {
        match self {
            Kind::Harmony => "Harmony",
            Kind::Melody => "Melody",
            Kind::Drums => "Drums",
        }
    }
}

/// Makes the harmony's network when a conversion starts (on its thread).
pub type PitchMaker = Arc<dyn Fn() -> Result<Box<dyn PitchNetwork>, Error> + Send + Sync>;

/// Basic Pitch in ONNX Runtime.
pub fn basic_pitch() -> PitchMaker {
    Arc::new(|| Ok(Box::new(basicpitch::BasicPitch::load()?) as Box<dyn PitchNetwork>))
}

/// The page's stand-in network.
pub fn mock_pitch() -> PitchMaker {
    Arc::new(|| Ok(Box::new(basicpitch::MockPitch) as Box<dyn PitchNetwork>))
}

/// What a conversion found, or why it didn't.
type Outcome = Result<Vec<Note>, String>;

/// A conversion running on its thread.
pub struct Conversion {
    pub share: Arc<Mutex<f32>>,
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Outcome>>>,
}

impl Conversion {
    /// Transcribes `left`/`right` (48 kHz) as `kind`.
    pub fn start(kind: Kind, left: Vec<f32>, right: Vec<f32>, pitch: PitchMaker) -> Conversion {
        let share = Arc::new(Mutex::new(0.0f32));
        let cancel = Arc::new(AtomicBool::new(false));
        let result = Arc::new(Mutex::new(None));
        let (s, c, r) = (share.clone(), cancel.clone(), result.clone());
        std::thread::Builder::new()
            .name("ripple-convert".into())
            .spawn(move || {
                *s.lock().unwrap() = 0.1;
                let out = match kind {
                    Kind::Melody => Ok(tomidi::melody_to_notes(&left, Some(&right))),
                    Kind::Drums => Ok(tomidi::drums_to_notes(&left, Some(&right))),
                    Kind::Harmony => pitch().and_then(|mut net| {
                        basicpitch::harmony_to_notes(
                            &left,
                            Some(&right),
                            net.as_mut(),
                            &mut |p| *s.lock().unwrap() = p,
                            &|| c.load(Ordering::Relaxed),
                        )
                    }),
                };
                *s.lock().unwrap() = 1.0;
                *r.lock().unwrap() = Some(out.map_err(|e| match e {
                    Error::Cancelled => "cancelled".to_string(),
                    Error::Failed(e) => e,
                }));
            })
            .expect("a thread");
        Conversion {
            share,
            cancel,
            result,
        }
    }

    /// The notes, once done.
    pub fn take(&self) -> Option<Result<Vec<Note>, String>> {
        self.result.lock().unwrap().take()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Waits until it is done (tests).
    pub fn wait(&self, timeout: std::time::Duration) -> bool {
        let t = std::time::Instant::now();
        while self.result.lock().unwrap().is_none() {
            if t.elapsed() > timeout {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        true
    }
}
