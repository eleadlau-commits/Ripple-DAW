//! A fixed pool of worker threads for the audio thread: [`Pool::run`] spreads a batch of jobs
//! (one per track of a routing level) over the workers and the calling thread, and returns once
//! every job has run.
//!
//! Real-time rules: made once (the threads start in [`Pool::new`], on the control side), then
//! nothing allocates, frees, locks or blocks on the caller's side. The hand-off is three atomics:
//! a word holding the batch's generation, its size and the next job to claim (one
//! compare-and-swap claims a job), a count of the jobs done, and the batch's job pointer.
//! Workers spin a short, bounded time for the next batch (the next routing level usually
//! follows within microseconds), then park; the caller wakes a parked worker with `unpark`
//! (a futex wake, never a lock), and works on the batch itself meanwhile, so a slow wake costs
//! nothing but that worker's share.
//!
//! Each worker takes the caller's floating-point control word (flush-to-zero and
//! denormals-are-zero) with each batch, so the workers round exactly as the audio thread does:
//! the mix is bit for bit the one a single thread makes.

use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

/// The most jobs one batch can hold, and bits for each part of the hand-off word.
const IDX_BITS: u32 = 20;
const IDX_MASK: u64 = (1 << IDX_BITS) - 1;
pub const MAX_JOBS: usize = IDX_MASK as usize;

/// How long a worker spins for the next batch before it parks.
const SPIN: Duration = Duration::from_micros(40);

/// Called on each worker thread as it starts, with its number (1 and up): the desktop app
/// raises the thread's priority there (MMCSS "Pro Audio" on Windows); tests mark the thread.
static THREAD_INIT: AtomicUsize = AtomicUsize::new(0);

/// Sets what each worker thread runs as it starts (for pools made after this call).
pub fn set_thread_init(f: fn(usize)) {
    THREAD_INIT.store(f as usize, Ordering::Release);
}

/// A job: called with the batch's context, the job's index and the thread's number (0 is the
/// caller, 1 and up the workers).
type Trampoline = unsafe fn(*const (), usize, usize);

/// One cache line, so the workers' flags don't share one.
#[repr(align(64))]
struct Padded<T>(T);

struct Shared {
    /// generation (the high bits) | jobs in the batch | the next job to claim.
    state: Padded<AtomicU64>,
    done: Padded<AtomicU32>,
    job: AtomicPtr<()>,
    func: AtomicUsize,
    /// The caller's MXCSR for this batch (x86-64).
    csr: AtomicU32,
    stop: AtomicBool,
    /// Per worker: it is parked, or about to be (the caller then wakes it).
    sleeping: Vec<Padded<AtomicBool>>,
}

fn count_of(s: u64) -> u64 {
    (s >> IDX_BITS) & IDX_MASK
}

fn next_of(s: u64) -> u64 {
    s & IDX_MASK
}

impl Shared {
    /// Claims and runs jobs of the current batch until none is left; `thread` is the
    /// caller's number. True if it ran any.
    #[inline]
    fn work(&self, thread: usize) -> bool {
        let mut ran = false;
        let mut s = self.state.0.load(Ordering::Acquire);
        loop {
            if next_of(s) >= count_of(s) {
                return ran;
            }
            match self
                .state
                .0
                .compare_exchange_weak(s, s + 1, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    // The batch can't end (nor its job change) before this job is done.
                    let job = self.job.load(Ordering::Acquire);
                    let func = self.func.load(Ordering::Acquire);
                    // SAFETY: `func` was stored from a `Trampoline` by `run`, for this batch.
                    let func: Trampoline = unsafe { std::mem::transmute(func) };
                    // SAFETY: `run` keeps the context alive until every job is done.
                    unsafe { func(job, next_of(s) as usize, thread) };
                    self.done.0.fetch_add(1, Ordering::Release);
                    ran = true;
                    s = self.state.0.load(Ordering::Acquire);
                }
                Err(now) => s = now,
            }
        }
    }

    fn has_work(&self) -> bool {
        let s = self.state.0.load(Ordering::SeqCst);
        next_of(s) < count_of(s)
    }
}

/// The worker threads. Dropping the pool stops and joins them (on the control side).
pub struct Pool {
    shared: Arc<Shared>,
    threads: Vec<(Thread, JoinHandle<()>)>,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pool({} workers)", self.threads.len())
    }
}

impl Pool {
    /// Starts `workers` threads; `None` for none (or where threads can't be made: the
    /// browser's AudioWorklet stays on one thread).
    pub fn new(workers: usize) -> Option<Pool> {
        if workers == 0 || cfg!(target_arch = "wasm32") {
            return None;
        }
        let shared = Arc::new(Shared {
            state: Padded(AtomicU64::new(0)),
            done: Padded(AtomicU32::new(0)),
            job: AtomicPtr::new(std::ptr::null_mut()),
            func: AtomicUsize::new(0),
            csr: AtomicU32::new(0),
            stop: AtomicBool::new(false),
            sleeping: (0..workers)
                .map(|_| Padded(AtomicBool::new(false)))
                .collect(),
        });
        let mut threads = Vec::with_capacity(workers);
        for w in 0..workers {
            let s = shared.clone();
            let h = std::thread::Builder::new()
                .name(format!("ripple-audio-{}", w + 1))
                .spawn(move || worker(s, w))
                .ok()?;
            threads.push((h.thread().clone(), h));
        }
        Some(Pool { shared, threads })
    }

    /// How many worker threads it has (the caller makes one more).
    pub fn workers(&self) -> usize {
        self.threads.len()
    }

    /// Runs `f(job, thread)` for every job in `0..jobs`, on the workers and on this thread
    /// (`thread` 0 here, 1 and up on the workers), and returns when all have run. Real-time
    /// safe; must not be called from inside a job.
    pub fn run<F: Fn(usize, usize) + Sync>(&self, jobs: usize, f: &F) {
        if jobs == 0 {
            return;
        }
        assert!(jobs <= MAX_JOBS);
        unsafe fn call<F: Fn(usize, usize) + Sync>(ctx: *const (), job: usize, thread: usize) {
            // SAFETY: `ctx` is the `&F` that `run` keeps borrowed until every job is done.
            let f = unsafe { &*(ctx as *const F) };
            f(job, thread);
        }
        let sh = &*self.shared;
        sh.done.0.store(0, Ordering::Relaxed);
        sh.job.store(f as *const F as *mut (), Ordering::Release);
        sh.func
            .store(call::<F> as Trampoline as usize, Ordering::Release);
        sh.csr.store(get_csr(), Ordering::Release);
        let gen = (sh.state.0.load(Ordering::Relaxed) >> (2 * IDX_BITS)) + 1;
        let s = (gen << (2 * IDX_BITS)) | ((jobs as u64) << IDX_BITS);
        sh.state.0.store(s, Ordering::SeqCst);
        // Wake the parked workers (a worker that saw the batch first un-flags itself).
        for (w, (t, _)) in self.threads.iter().enumerate().take(jobs.saturating_sub(1)) {
            let flag = &sh.sleeping[w].0;
            if flag.load(Ordering::SeqCst) && flag.swap(false, Ordering::SeqCst) {
                t.unpark();
            }
        }
        sh.work(0);
        // The last jobs may still run on workers: wait for them (bounded by one job).
        while sh.done.0.load(Ordering::Acquire) < jobs as u32 {
            std::hint::spin_loop();
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for (t, _) in &self.threads {
            t.unpark();
        }
        for (_, h) in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}

fn worker(sh: Arc<Shared>, w: usize) {
    let init = THREAD_INIT.load(Ordering::Acquire);
    if init != 0 {
        // SAFETY: stored from an `fn(usize)` by `set_thread_init`.
        let f: fn(usize) = unsafe { std::mem::transmute(init) };
        f(w + 1);
    }
    let mut csr = get_csr();
    let mut idle = Instant::now();
    let mut spins = 0u32;
    loop {
        if sh.stop.load(Ordering::Acquire) {
            return;
        }
        if sh.has_work_relaxed() {
            let want = sh.csr.load(Ordering::Acquire);
            if want != csr {
                set_csr(want);
                csr = want;
            }
            if sh.work(w + 1) {
                idle = Instant::now();
                spins = 0;
            }
            continue;
        }
        spins = spins.wrapping_add(1);
        std::hint::spin_loop();
        if !spins.is_multiple_of(64) || idle.elapsed() < SPIN {
            continue;
        }
        // Park: flag first, then look once more, so a batch published meanwhile is seen
        // (by us, or by the caller, which then wakes us).
        let flag = &sh.sleeping[w].0;
        flag.store(true, Ordering::SeqCst);
        if sh.has_work() || sh.stop.load(Ordering::SeqCst) {
            flag.store(false, Ordering::SeqCst);
            continue;
        }
        std::thread::park();
        flag.store(false, Ordering::SeqCst);
        idle = Instant::now();
        spins = 0;
    }
}

impl Shared {
    #[inline]
    fn has_work_relaxed(&self) -> bool {
        let s = self.state.0.load(Ordering::Relaxed);
        next_of(s) < count_of(s)
    }
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn get_csr() -> u32 {
    #[allow(deprecated)]
    // SAFETY: reads this thread's MXCSR.
    unsafe {
        std::arch::x86_64::_mm_getcsr()
    }
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn set_csr(v: u32) {
    #[allow(deprecated)]
    // SAFETY: the caller's own MXCSR (rounding and flush flags), as valid here as there.
    unsafe {
        std::arch::x86_64::_mm_setcsr(v)
    }
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
fn get_csr() -> u32 {
    0
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
fn set_csr(_: u32) {}

/// How many workers the desktop app uses: one fewer than the computer's cores (the audio
/// thread is the last), at least none.
pub fn default_workers() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn every_job_runs_once_on_some_thread() {
        let pool = Pool::new(3).unwrap();
        for round in 0..2000 {
            let jobs = 1 + round % 37;
            let hits: Vec<AtomicU64> = (0..jobs).map(|_| AtomicU64::new(0)).collect();
            let threads = AtomicU64::new(0);
            pool.run(jobs, &|j, t| {
                hits[j].fetch_add(1, Ordering::Relaxed);
                threads.fetch_or(1 << t, Ordering::Relaxed);
                // Unequal work, so the claims interleave.
                for _ in 0..(j * 7 % 50) {
                    std::hint::spin_loop();
                }
            });
            assert!(hits.iter().all(|h| h.load(Ordering::Relaxed) == 1));
            assert!(threads.load(Ordering::Relaxed) & !0b1111 == 0);
        }
    }

    #[test]
    fn parked_workers_wake_for_the_next_batch() {
        let pool = Pool::new(2).unwrap();
        let seen = AtomicU64::new(0);
        for _ in 0..5 {
            // Long enough that every worker parks.
            std::thread::sleep(Duration::from_millis(5));
            pool.run(64, &|_, t| {
                seen.fetch_or(1 << t, Ordering::Relaxed);
                std::thread::sleep(Duration::from_micros(200));
            });
        }
        assert_eq!(
            seen.load(Ordering::Relaxed) & 0b110,
            0b110,
            "both workers took jobs"
        );
    }

    #[test]
    fn the_workers_round_as_the_caller_does() {
        let pool = Pool::new(2).unwrap();
        let was = get_csr();
        #[cfg(target_arch = "x86_64")]
        set_csr(was | 0x8040);
        let want = get_csr();
        let csrs: Vec<AtomicU32> = (0..16).map(|_| AtomicU32::new(0)).collect();
        pool.run(16, &|j, _| {
            csrs[j].store(get_csr(), Ordering::Relaxed);
            std::thread::sleep(Duration::from_micros(100));
        });
        set_csr(was);
        assert!(csrs.iter().all(|c| c.load(Ordering::Relaxed) == want));
    }
}
