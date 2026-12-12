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
//!
//! Two more ways in (M21, anticipative processing and parallel racks):
//! - [`Pool::start`] hands out a batch and returns at once; the workers run it while the audio
//!   thread is away (between two callbacks), and [`Pool::finish`] runs what is left on the
//!   caller and waits for the rest. The tracks rendered a block ahead go this way.
//! - [`fork`] runs a few jobs from inside a job (a heavy rack's chains or bands) on whichever
//!   threads are idle: one nested batch at a time; a fork that finds it taken, or a thread with
//!   no pool, runs its jobs itself, in order. Idle workers, and a caller waiting for its batch,
//!   help with it.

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
pub type Trampoline = unsafe fn(*const (), usize, usize);

/// One cache line, so the workers' flags don't share one.
#[repr(align(64))]
struct Padded<T>(T);

/// One batch's hand-off.
struct Batch {
    /// generation (the high bits) | jobs in the batch | the next job to claim.
    state: Padded<AtomicU64>,
    done: Padded<AtomicU32>,
    job: AtomicPtr<()>,
    func: AtomicUsize,
    /// The caller's MXCSR for this batch (x86-64).
    csr: AtomicU32,
}

struct Shared {
    /// The batch the audio thread hands out ([`Pool::run`], [`Pool::start`]).
    main: Batch,
    /// A batch a job hands out ([`fork`]), and whether one is under way.
    nest: Batch,
    nest_busy: Padded<AtomicBool>,
    stop: AtomicBool,
    /// Per worker: it is parked, or about to be (the caller then wakes it).
    sleeping: Vec<Padded<AtomicBool>>,
    /// The workers, to wake them (set once they have started).
    threads: std::sync::OnceLock<Vec<Thread>>,
}

fn count_of(s: u64) -> u64 {
    (s >> IDX_BITS) & IDX_MASK
}

fn next_of(s: u64) -> u64 {
    s & IDX_MASK
}

impl Batch {
    fn new() -> Self {
        Batch {
            state: Padded(AtomicU64::new(0)),
            done: Padded(AtomicU32::new(0)),
            job: AtomicPtr::new(std::ptr::null_mut()),
            func: AtomicUsize::new(0),
            csr: AtomicU32::new(0),
        }
    }

    /// Hands out `jobs` jobs of `func` over `ctx` (the caller keeps `ctx` alive until they are
    /// all done).
    fn publish(&self, jobs: usize, ctx: *const (), func: Trampoline) {
        assert!(jobs <= MAX_JOBS);
        self.done.0.store(0, Ordering::Relaxed);
        self.job.store(ctx as *mut (), Ordering::Release);
        self.func.store(func as usize, Ordering::Release);
        self.csr.store(get_csr(), Ordering::Release);
        let gen = (self.state.0.load(Ordering::Relaxed) >> (2 * IDX_BITS)) + 1;
        let s = (gen << (2 * IDX_BITS)) | ((jobs as u64) << IDX_BITS);
        self.state.0.store(s, Ordering::SeqCst);
    }

    fn all_done(&self) -> bool {
        self.done.0.load(Ordering::Acquire) as u64 >= count_of(self.state.0.load(Ordering::Acquire))
    }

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

    #[inline]
    fn has_work_relaxed(&self) -> bool {
        let s = self.state.0.load(Ordering::Relaxed);
        next_of(s) < count_of(s)
    }
}

impl Shared {
    fn has_work(&self) -> bool {
        self.main.has_work() || self.nest.has_work()
    }

    /// Wakes up to `n` parked workers: whichever are parked, not only the first `n` (a worker
    /// that forks, or one still busy, is skipped over rather than counted).
    fn wake(&self, n: usize) {
        let Some(threads) = self.threads.get() else {
            return;
        };
        let mut woken = 0;
        for (w, t) in threads.iter().enumerate() {
            if woken >= n {
                break;
            }
            let flag = &self.sleeping[w].0;
            if flag.load(Ordering::SeqCst) && flag.swap(false, Ordering::SeqCst) {
                t.unpark();
                woken += 1;
            }
        }
    }

    /// Waits for `b`'s jobs to finish, helping with a nested batch meanwhile.
    fn wait(&self, b: &Batch, thread: usize) {
        while !b.all_done() {
            if !self.nest.work(thread) {
                std::hint::spin_loop();
            }
        }
    }
}

/// The worker threads. Dropping the pool stops and joins them (on the control side).
pub struct Pool {
    shared: Arc<Shared>,
    threads: Vec<(Thread, JoinHandle<()>)>,
    /// A batch [`Pool::start`] handed out that [`Pool::finish`] hasn't waited for.
    started: std::cell::Cell<bool>,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pool({} workers)", self.threads.len())
    }
}

impl Pool {
    /// Starts `workers` threads; `None` for none (or where threads can't be made: the plain
    /// browser build stays on the AudioWorklet's thread; the threads build, with shared memory,
    /// starts Web Workers: `ripple-wasm`'s `threads.rs`).
    pub fn new(workers: usize) -> Option<Pool> {
        if workers == 0 || cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
            return None;
        }
        let shared = Arc::new(Shared {
            main: Batch::new(),
            nest: Batch::new(),
            nest_busy: Padded(AtomicBool::new(false)),
            stop: AtomicBool::new(false),
            sleeping: (0..workers)
                .map(|_| Padded(AtomicBool::new(false)))
                .collect(),
            threads: std::sync::OnceLock::new(),
        });
        let mut threads = Vec::with_capacity(workers);
        for w in 0..workers {
            let s = shared.clone();
            let mut b = std::thread::Builder::new().name(format!("ripple-audio-{}", w + 1));
            if cfg!(target_arch = "wasm32") {
                // A Web Worker's stack is what this asks for (the desktop's threads have 2 MB).
                b = b.stack_size(2 << 20);
            }
            let h = b.spawn(move || worker(s, w)).ok()?;
            threads.push((h.thread().clone(), h));
        }
        let _ = shared
            .threads
            .set(threads.iter().map(|(t, _)| t.clone()).collect());
        Some(Pool {
            shared,
            threads,
            started: std::cell::Cell::new(false),
        })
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
        self.finish();
        let sh = &*self.shared;
        sh.main
            .publish(jobs, f as *const F as *const (), call::<F> as Trampoline);
        // Wake the parked workers (a worker that saw the batch first un-flags itself).
        sh.wake(jobs.saturating_sub(1));
        sh.main.work(0);
        // The last jobs may still run on workers: wait for them (bounded by one job), helping
        // with a rack they fork meanwhile.
        sh.wait(&sh.main, 0);
    }

    /// Hands out `jobs` jobs of `func(ctx, job, thread)` to the workers and returns at once:
    /// they run while the caller is away, and [`Pool::finish`] (or the next `run` or `start`)
    /// runs what is left and waits for the rest. Real-time safe.
    ///
    /// # Safety
    /// `ctx` and whatever `func` reaches through it must stay valid, and untouched by the
    /// caller, until [`Pool::finish`] returns.
    pub unsafe fn start(&self, jobs: usize, ctx: *const (), func: Trampoline) {
        self.finish();
        if jobs == 0 || self.threads.is_empty() {
            // No one to run them meanwhile: they run at `finish`, on the caller.
            if jobs > 0 {
                self.shared.main.publish(jobs, ctx, func);
                self.started.set(true);
            }
            return;
        }
        let sh = &*self.shared;
        sh.main.publish(jobs, ctx, func);
        sh.wake(jobs);
        self.started.set(true);
    }

    /// Whether a batch [`Pool::start`] handed out is still to be waited for.
    pub fn started(&self) -> bool {
        self.started.get()
    }

    /// Runs what is left of the batch [`Pool::start`] handed out on this thread, and waits for
    /// the jobs the workers have under way. Nothing if none is out. Real-time safe.
    pub fn finish(&self) {
        if !self.started.replace(false) {
            return;
        }
        let sh = &*self.shared;
        sh.main.work(0);
        sh.wait(&sh.main, 0);
    }

    /// Finishes the first `keep` jobs of the batch [`Pool::start`] gave out (running what is
    /// left of them on this thread) and the jobs already under way, and drops the rest. Nothing
    /// if none is out. Real-time safe. (M23: the tracks rendered several blocks ahead need
    /// the block that plays now; the blocks after it wait for the next gap.)
    pub fn pause(&self, keep: usize) {
        if !self.started.replace(false) {
            return;
        }
        let sh = &*self.shared;
        let b = &sh.main;
        let mut s = b.state.0.load(Ordering::Acquire);
        // The batch's size becomes the jobs claimed so far, or `keep`: no more are claimed,
        // and it is done once those are.
        while next_of(s).max(keep as u64) < count_of(s) {
            let size = next_of(s).max(keep as u64);
            let cut = (s & !(IDX_MASK << IDX_BITS)) | (size << IDX_BITS);
            match b
                .state
                .0
                .compare_exchange_weak(s, cut, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => break,
                Err(now) => s = now,
            }
        }
        b.work(0);
        sh.wait(b, 0);
    }

    /// Makes this pool the one [`fork`] uses on this thread (the audio thread, before it hands
    /// out work), as thread 0. Real-time safe.
    pub fn enter(&self) {
        CURRENT.with(|c| c.set((Arc::as_ptr(&self.shared), 0)));
    }
}

/// Calls the `F` behind `ctx`.
unsafe fn call<F: Fn(usize, usize) + Sync>(ctx: *const (), job: usize, thread: usize) {
    // SAFETY: `ctx` is the `&F` that `run` (or `fork`) keeps borrowed until every job is done.
    let f = unsafe { &*(ctx as *const F) };
    f(job, thread);
}

/// Unhooks this thread from the pool [`Pool::enter`] gave it (the audio thread, before it
/// returns from its callback).
pub fn leave() {
    CURRENT.with(|c| c.set((std::ptr::null(), 0)));
}

thread_local! {
    /// The pool [`fork`] hands its jobs to on this thread, and this thread's number in it.
    static CURRENT: std::cell::Cell<(*const Shared, usize)> =
        const { std::cell::Cell::new((std::ptr::null(), 0)) };
}

/// Whether [`fork`] could spread jobs on this thread (it has a pool with workers).
pub fn can_fork() -> bool {
    CURRENT.with(|c| !c.get().0.is_null())
}

/// Runs `f(job)` for every job in `0..jobs` and returns when all have run: on this thread and
/// whichever of its pool's threads are idle, if the thread has a pool ([`Pool::enter`], or a
/// worker) and no other fork is under way; otherwise on this thread alone, in order. Whether it
/// spread them. Real-time safe; may be called from inside a job (one level deep: a fork inside
/// a fork runs its jobs in order).
pub fn fork<F: Fn(usize) + Sync>(jobs: usize, f: &F) -> bool {
    let (sh, thread) = CURRENT.with(|c| c.get());
    // SAFETY: a pool's `Shared` outlives its threads (they hold it), and the audio thread
    // clears its pointer (`leave`) before its pool can go.
    let sh = unsafe { sh.as_ref() };
    let Some(sh) = sh.filter(|_| jobs > 1) else {
        (0..jobs).for_each(f);
        return false;
    };
    if sh
        .nest_busy
        .0
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        (0..jobs).for_each(f);
        return false;
    }
    let g = |j: usize, _t: usize| f(j);
    sh.nest
        .publish(jobs, &g as *const _ as *const (), call_of(&g));
    sh.wake(jobs - 1);
    sh.nest.work(thread);
    while !sh.nest.all_done() {
        std::hint::spin_loop();
    }
    sh.nest_busy.0.store(false, Ordering::Release);
    true
}

fn call_of<F: Fn(usize, usize) + Sync>(_: &F) -> Trampoline {
    call::<F>
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.finish();
        let me = Arc::as_ptr(&self.shared);
        CURRENT.with(|c| {
            if c.get().0 == me {
                c.set((std::ptr::null(), 0));
            }
        });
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
    CURRENT.with(|c| c.set((Arc::as_ptr(&sh), w + 1)));
    let mut csr = get_csr();
    let mut idle = Instant::now();
    let mut spins = 0u32;
    loop {
        if sh.stop.load(Ordering::Acquire) {
            CURRENT.with(|c| c.set((std::ptr::null(), 0)));
            return;
        }
        // The audio thread's batch first; a rack's forked chains when it has none.
        let batch = if sh.main.has_work_relaxed() {
            Some(&sh.main)
        } else if sh.nest.has_work_relaxed() {
            Some(&sh.nest)
        } else {
            None
        };
        if let Some(b) = batch {
            let want = b.csr.load(Ordering::Acquire);
            if want != csr {
                set_csr(want);
                csr = want;
            }
            if b.work(w + 1) {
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
    fn a_started_batch_runs_while_the_caller_is_away() {
        let pool = Pool::new(3).unwrap();
        for round in 0..500 {
            let jobs = 1 + round % 23;
            let hits: Vec<AtomicU64> = (0..jobs).map(|_| AtomicU64::new(0)).collect();
            unsafe fn job(ctx: *const (), j: usize, _t: usize) {
                // SAFETY: the test keeps `hits` alive until `finish`.
                let hits = unsafe { &*(ctx as *const Vec<AtomicU64>) };
                hits[j].fetch_add(1, Ordering::Relaxed);
            }
            // SAFETY: `hits` outlives the batch (finished below).
            unsafe { pool.start(jobs, &hits as *const _ as *const (), job) };
            assert!(pool.started());
            if round % 3 == 0 {
                std::thread::sleep(Duration::from_micros(50));
            }
            pool.finish();
            assert!(!pool.started());
            assert!(hits.iter().all(|h| h.load(Ordering::Relaxed) == 1));
        }
    }

    #[test]
    fn forks_spread_inside_jobs_and_every_job_runs_once() {
        let pool = Pool::new(3).unwrap();
        pool.enter();
        let spread = AtomicU64::new(0);
        for round in 0..300 {
            let outer = 1 + round % 5;
            let inner = 2 + round % 9;
            let hits: Vec<AtomicU64> = (0..outer * inner).map(|_| AtomicU64::new(0)).collect();
            pool.run(outer, &|o, _| {
                let threads = AtomicU64::new(0);
                if fork(inner, &|i| {
                    hits[o * inner + i].fetch_add(1, Ordering::Relaxed);
                    let t = CURRENT.with(|c| c.get().1);
                    threads.fetch_or(1 << t, Ordering::Relaxed);
                    for _ in 0..2000 {
                        std::hint::spin_loop();
                    }
                }) && threads.load(Ordering::Relaxed).count_ones() > 1
                {
                    spread.fetch_add(1, Ordering::Relaxed);
                }
            });
            assert!(hits.iter().all(|h| h.load(Ordering::Relaxed) == 1));
        }
        leave();
        assert!(
            spread.load(Ordering::Relaxed) > 0,
            "some forks ran on two threads"
        );
        // Without a pool, a fork runs its jobs in order on this thread.
        let order = std::sync::Mutex::new(Vec::new());
        assert!(!fork(4, &|i| order.lock().unwrap().push(i)));
        assert_eq!(*order.lock().unwrap(), vec![0, 1, 2, 3]);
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
