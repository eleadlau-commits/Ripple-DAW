//! Separations running in the background, for the desktop app's Separate to Stems (the page
//! asks for one, follows its progress, takes its stems, or cancels it): each on a thread of
//! its own, the model downloaded first if it isn't here yet, Demucs loaded once per process.

use crate::demucs::{separate, Error, Network, Quality, Stems, Stereo, SOURCES};
use crate::runtime;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
struct Status {
    /// "download", "load", "run", "done", "error" or "cancelled".
    phase: &'static str,
    share: f32,
    error: Option<String>,
}

struct Job {
    status: Mutex<Status>,
    cancel: AtomicBool,
    stems: Mutex<Option<Stems>>,
}

impl Job {
    fn set(&self, phase: &'static str, share: f32) {
        let mut s = self.status.lock().unwrap();
        s.phase = phase;
        s.share = share;
    }
}

/// Where a job's network comes from: Demucs (downloaded if need be), or a given model file.
#[derive(Clone)]
pub enum Source {
    Demucs,
    Model(PathBuf),
}

/// The jobs, by id.
pub struct Jobs {
    next: AtomicU64,
    list: Mutex<HashMap<u64, Arc<Job>>>,
    source: Source,
}

impl Default for Jobs {
    fn default() -> Self {
        Jobs::new(Source::Demucs)
    }
}

impl Jobs {
    pub fn new(source: Source) -> Jobs {
        Jobs {
            next: AtomicU64::new(1),
            list: Mutex::new(HashMap::new()),
            source,
        }
    }

    /// Starts separating a 48 kHz recording; returns the job's id.
    pub fn start(&self, left: Vec<f32>, right: Vec<f32>, quality: Quality) -> u64 {
        self.start_part(left, right, quality, None)
    }

    /// Starts separating a 48 kHz recording, keeping only the frames `keep` of the stems (Live
    /// 12.4's audible part of a clip or a time selection: the page sends the part with some
    /// audio around it as context, and only the part comes back). Returns the job's id.
    pub fn start_part(
        &self,
        left: Vec<f32>,
        right: Vec<f32>,
        quality: Quality,
        keep: Option<Range<usize>>,
    ) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let job = Arc::new(Job {
            status: Mutex::new(Status {
                phase: "load",
                share: 0.0,
                error: None,
            }),
            cancel: AtomicBool::new(false),
            stems: Mutex::new(None),
        });
        self.list.lock().unwrap().insert(id, job.clone());
        let source = self.source.clone();
        std::thread::Builder::new()
            .name("ripple-stems".into())
            .spawn(move || {
                let cancelled = || job.cancel.load(Ordering::Relaxed);
                let result = (|| {
                    let path = match source {
                        Source::Model(p) => p,
                        Source::Demucs => {
                            if !runtime::have_model() {
                                job.set("download", 0.0);
                            }
                            runtime::ensure_model(&mut |p| job.set("download", p), &cancelled)?
                        }
                    };
                    job.set("load", 0.0);
                    let net = runtime::shared(&path)?;
                    let mut net = net.lock().unwrap_or_else(|e| e.into_inner());
                    job.set("run", 0.0);
                    separate(
                        &left,
                        &right,
                        &mut *net as &mut dyn Network,
                        quality,
                        &mut |p| job.set("run", p),
                        &cancelled,
                    )
                })();
                let mut s = job.status.lock().unwrap();
                match result {
                    Ok(stems) => {
                        let stems = match keep {
                            Some(r) => crop(stems, r),
                            None => stems,
                        };
                        *job.stems.lock().unwrap() = Some(stems);
                        *s = Status {
                            phase: "done",
                            share: 1.0,
                            error: None,
                        };
                    }
                    Err(Error::Cancelled) => s.phase = "cancelled",
                    Err(Error::Failed(e)) => {
                        s.phase = "error";
                        s.error = Some(e);
                    }
                }
            })
            .expect("a thread");
        id
    }

    /// A job's progress: `{ phase, share, error? }`, or None for no such job.
    pub fn status(&self, id: u64) -> Option<Value> {
        let job = self.list.lock().unwrap().get(&id).cloned()?;
        let s = job.status.lock().unwrap().clone();
        Some(match s.error {
            Some(e) => json!({ "phase": s.phase, "share": s.share, "error": e }),
            None => json!({ "phase": s.phase, "share": s.share }),
        })
    }

    /// A finished job's stems, packed (see [`pack`]); the job is then forgotten.
    pub fn take(&self, id: u64) -> Option<Vec<u8>> {
        let job = self.list.lock().unwrap().get(&id).cloned()?;
        let stems = job.stems.lock().unwrap().take()?;
        self.list.lock().unwrap().remove(&id);
        Some(pack(&stems))
    }

    /// A finished job's stems as they are (the native app's Separate to Stems); the job is
    /// then forgotten.
    pub fn take_stems(&self, id: u64) -> Option<Stems> {
        let job = self.list.lock().unwrap().get(&id).cloned()?;
        let stems = job.stems.lock().unwrap().take()?;
        self.list.lock().unwrap().remove(&id);
        Some(stems)
    }

    /// Stops a job between segments and forgets it.
    pub fn cancel(&self, id: u64) {
        if let Some(job) = self.list.lock().unwrap().remove(&id) {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// Whether the model is here yet, and how big it is: `{ present, size, name }`.
pub fn model_status() -> Value {
    json!({ "present": runtime::have_model(), "size": runtime::MODEL.size, "name": runtime::MODEL.name })
}

/// Stems as the page reads them: `[frames: u32][stems: u32]`, then per stem in [`SOURCES`]
/// order its left and right (`f32` × frames each), little-endian.
pub fn pack(stems: &Stems) -> Vec<u8> {
    let n = stems[0].left.len();
    let mut out = Vec::with_capacity(8 + SOURCES.len() * 8 * n);
    out.extend_from_slice(&(n as u32).to_le_bytes());
    out.extend_from_slice(&(SOURCES.len() as u32).to_le_bytes());
    for s in stems {
        for ch in [&s.left, &s.right] {
            for x in ch {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
    out
}

/// The part `keep` of each stem (clamped to the stems' length; the stems still add up to the
/// mix's same part, since they do at every sample).
pub fn crop(stems: Stems, keep: Range<usize>) -> Stems {
    stems.map(|s| {
        let n = s.left.len();
        let (a, b) = (keep.start.min(n), keep.end.min(n).max(keep.start.min(n)));
        Stereo {
            left: s.left[a..b].to_vec(),
            right: s.right[a..b].to_vec(),
        }
    })
}

/// The part a request asks for: `from` and `to` frames (both, `from < to`), or None for all.
pub fn part(from: Option<usize>, to: Option<usize>) -> Option<Range<usize>> {
    match (from, to) {
        (Some(a), Some(b)) if a < b => Some(a..b),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stems(n: usize) -> Stems {
        std::array::from_fn(|k| Stereo {
            left: (0..n).map(|i| (i * 4 + k) as f32).collect(),
            right: (0..n).map(|i| -((i * 4 + k) as f32)).collect(),
        })
    }

    #[test]
    fn a_part_is_cut_from_every_stem_and_packs_at_its_length() {
        let out = crop(stems(10), 3..7);
        for (k, s) in out.iter().enumerate() {
            assert_eq!(
                s.left,
                vec![
                    (12 + k) as f32,
                    (16 + k) as f32,
                    (20 + k) as f32,
                    (24 + k) as f32
                ]
            );
            assert_eq!(s.right[0], -((12 + k) as f32));
        }
        let b = pack(&out);
        assert_eq!(u32::from_le_bytes(b[0..4].try_into().unwrap()), 4);
        assert_eq!(b.len(), 8 + 4 * 8 * 4);
        // Past the end it is clamped, never a panic.
        assert_eq!(crop(stems(5), 3..9)[0].left.len(), 2);
        assert_eq!(crop(stems(5), 8..9)[0].left.len(), 0);
    }

    #[test]
    fn a_request_names_a_part_only_with_both_ends_in_order() {
        assert_eq!(part(Some(2), Some(9)), Some(2..9));
        assert_eq!(part(Some(9), Some(2)), None);
        assert_eq!(part(Some(2), None), None);
        assert_eq!(part(None, None), None);
    }
}
