//! The Pd instances, made ahead and reused.
//!
//! Making a Pd instance grows every class's table of methods (one entry per instance) and the
//! list of instances, and freeing one renumbers the rest; an instance that ticks reads those
//! tables without a lock (see csrc/ripple_pd.c). So instances are never freed: a patch that
//! goes puts its instance back here for the next one.
//!
//! More are made ahead, [`GROW`] at a time, whenever fewer than [`LOW`] are free, so a new
//! patch rarely waits for one. Growing never silences the patches that play: the tables Pd
//! moves while it makes an instance are copied, and the old ones kept until no tick could
//! still be reading them (csrc/ripple_memory.c `rpd_defer_frees`). Every audio-side call is
//! inside [`enter`] / [`leave`], which only count (two atomic operations, never waiting); the
//! control side frees the kept tables once it has seen that count at zero.
//!
//! In the browser the instances live in a second WebAssembly module that the page loads when
//! a song first needs a patch (app/web/lite/pd-bridge.js): until it is there no instance can
//! be made, and Pd is set up the first time one can.

use crate::ffi;
use std::sync::atomic::{fence, AtomicUsize, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Instances made at a time.
pub const GROW: usize = 8;
/// Fewer free than this, and more are made ahead.
pub const LOW: usize = 2;

static INSIDE: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Free {
    list: Vec<*mut ffi::Instance>,
    /// Pd is set up (`rpd_init`): once, the first time it can be (in the browser, once the
    /// page has loaded the Pd module).
    ready: bool,
    /// Instances made so far.
    made: usize,
}
// SAFETY: the instances in the free list are used by nobody until taken, under the lock.
unsafe impl Send for Free {}

fn state() -> &'static Mutex<Free> {
    static S: OnceLock<Mutex<Free>> = OnceLock::new();
    S.get_or_init(|| {
        Mutex::new(Free {
            list: Vec::new(),
            ready: false,
            made: 0,
        })
    })
}

/// Everything on the control side (loading, closing, growing) holds this: one thread at a
/// time talks to Pd's shared parts.
pub(crate) fn control() -> MutexGuard<'static, Free> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

/// Sets Pd up if it isn't yet; whether it is.
fn ready(free: &mut Free) -> bool {
    if !free.ready {
        // SAFETY: once (until it succeeds), with the control lock held, before any instance.
        free.ready = unsafe { ffi::rpd_init() } != 0;
    }
    free.ready
}

/// An instance nobody uses (with [`control`] held: `free` is its list), made if needed; then
/// more are made ahead if few are left. `None` when Pd can't run here (yet).
pub(crate) fn take(free: &mut Free) -> Option<*mut ffi::Instance> {
    if !ready(free) {
        return None;
    }
    if free.list.is_empty() {
        grow(free);
    }
    let x = free.list.pop();
    if x.is_some() && free.list.len() < LOW {
        grow(free);
    }
    x
}

/// Makes [`GROW`] instances while others may tick (with [`control`] held).
fn grow(free: &mut Free) {
    // SAFETY: control side, under the lock. While frees are deferred, nothing a ticking
    // instance could read is freed; each new instance is used by nobody until taken.
    unsafe { ffi::rpd_defer_frees(1) };
    for _ in 0..GROW {
        // SAFETY: as above.
        let x = unsafe { ffi::rpd_new() };
        if x.is_null() {
            break;
        }
        free.list.push(x);
        free.made += 1;
    }
    // SAFETY: as above.
    unsafe { ffi::rpd_defer_frees(0) };
    settle();
}

/// After frees were deferred (with [`control`] held): frees what was kept once no tick could
/// be reading it.
pub(crate) fn settle() {
    // Pd's new tables are in place: once no tick runs, none can be reading the old ones (a tick
    // that starts after this fence finds the new tables).
    fence(SeqCst);
    if quiet(Duration::from_millis(250)) {
        // SAFETY: no tick runs that could hold the blocks kept.
        unsafe { ffi::rpd_free_deferred() };
    }
    // Else they are kept until the next growth (or settling) frees them (a few kilobytes).
}

/// Waits (yielding, at most `limit`) for a moment when no audio-side call is inside Pd.
fn quiet(limit: Duration) -> bool {
    if INSIDE.load(SeqCst) == 0 {
        // Always, in the browser: its one thread is here, not ticking.
        return true;
    }
    let start = Instant::now();
    loop {
        if INSIDE.load(SeqCst) == 0 {
            return true;
        }
        if start.elapsed() > limit {
            return false;
        }
        std::thread::yield_now();
    }
}

/// Puts an instance back (with [`control`] held).
pub(crate) fn give(free: &mut Free, x: *mut ffi::Instance) {
    free.list.push(x);
}

/// Instances free and made so far (tests).
pub fn counts() -> (usize, usize) {
    let g = control();
    (g.list.len(), g.made)
}

/// Before any audio-side call into Pd.
///
/// The count must be seen before the call reads any of Pd's tables, or [`grow`] could find it
/// at zero and free a table this tick is about to read (a store-buffering race: the control
/// side stores the new table, fences and reads the count; this side adds to the count and
/// reads the table). Each side needs a full fence between its write and its read. On x86 the
/// locked add is one; elsewhere (ARM: an `ldaxr`/`stlxr` pair lets a later load pass the store)
/// it takes a fence of its own.
#[inline]
pub(crate) fn enter() {
    INSIDE.fetch_add(1, SeqCst);
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    fence(SeqCst);
}

/// After an audio-side call: its reads of Pd's tables are done before the count drops (the
/// release half of the subtraction), so the control side that sees zero may free them.
#[inline]
pub(crate) fn leave() {
    INSIDE.fetch_sub(1, SeqCst);
}
