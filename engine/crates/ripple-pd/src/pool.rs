//! The Pd instances, made once and reused.
//!
//! Making a Pd instance resizes every class's table of methods (one entry per instance), and
//! freeing one renumbers the rest, while an instance that ticks reads those tables without a
//! lock (see csrc/ripple_pd.c). So instances are never freed: a patch that goes puts its
//! instance back here for the next one. When none is free, more are made, and while they are
//! being made no instance runs: every audio-side call is inside [`enter`] / [`leave`], which
//! only count (two atomic operations, never waiting); a tick that finds the pool growing gives
//! silence instead, and the control side waits for the ticks in flight to finish before it
//! makes anything.

use crate::ffi;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// Instances made at a time.
const GROW: usize = 8;

static GROWING: AtomicBool = AtomicBool::new(false);
static INSIDE: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Free(Vec<*mut ffi::Instance>);
// SAFETY: the instances in the free list are used by nobody until taken, under the lock.
unsafe impl Send for Free {}

fn state() -> &'static Mutex<Free> {
    static S: OnceLock<Mutex<Free>> = OnceLock::new();
    S.get_or_init(|| {
        // SAFETY: once, before any instance exists.
        unsafe { ffi::rpd_init() };
        Mutex::new(Free(Vec::new()))
    })
}

/// Everything on the control side (loading, closing, growing) holds this: one thread at a
/// time talks to Pd's shared parts.
pub(crate) fn control() -> MutexGuard<'static, Free> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

/// An instance nobody uses, made if needed (with [`control`] held: `free` is its list).
pub(crate) fn take(free: &mut Free) -> Option<*mut ffi::Instance> {
    if let Some(x) = free.0.pop() {
        return Some(x);
    }
    GROWING.store(true, SeqCst);
    while INSIDE.load(SeqCst) != 0 {
        std::thread::yield_now();
    }
    for _ in 0..GROW {
        // SAFETY: no instance runs while GROWING is set and nothing is inside.
        let x = unsafe { ffi::rpd_new() };
        if !x.is_null() {
            free.0.push(x);
        }
    }
    GROWING.store(false, SeqCst);
    free.0.pop()
}

/// Puts an instance back (with [`control`] held).
pub(crate) fn give(free: &mut Free, x: *mut ffi::Instance) {
    free.0.push(x);
}

/// Before any audio-side call into Pd: false while the pool grows (then make no call).
#[inline]
pub(crate) fn enter() -> bool {
    INSIDE.fetch_add(1, SeqCst);
    if GROWING.load(SeqCst) {
        INSIDE.fetch_sub(1, SeqCst);
        return false;
    }
    true
}

/// After an audio-side call that [`enter`] let through.
#[inline]
pub(crate) fn leave() {
    INSIDE.fetch_sub(1, SeqCst);
}
