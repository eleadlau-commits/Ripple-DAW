//! What an engine holds up front (M20): a track's built-in instrument makes the registered
//! instruments only when asked for (a Tension alone is about 250 KB), so an engine of 512
//! tracks, as the browser and the desktop make it, stays small. Counts the bytes asked of the
//! allocator.

use ripple_engine::{instrument, new, Config, RETURNS};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

struct Counting;

static LIVE: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        LIVE.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static A: Counting = Counting;

/// Bytes `f`'s result holds (one test at a time: the count is the whole process's).
fn held<R>(f: impl FnOnce() -> R) -> (R, isize) {
    let before = LIVE.load(Ordering::Relaxed);
    let r = f();
    (r, LIVE.load(Ordering::Relaxed) - before)
}

#[test]
fn engines_hold_only_the_instruments_they_play() {
    // A built-in instrument: the fixed kinds, none of the registered ones (main at M20: 333 KB).
    let (b, bytes) = held(|| instrument::Builtin::new(16, None));
    assert!(
        bytes < 96 * 1024,
        "a built-in instrument holds {bytes} bytes"
    );
    drop(b);
    // The browser's engine of 512 tracks (rl_init: 4096 frames of delay compensation, 256
    // clips a track; main at M20: 368 MB).
    let ((engine, ctl), bytes) = held(|| {
        new(Config {
            max_block: 1024,
            tracks: 512,
            clips_per_track: 256,
            queue: 8192,
            record_buffer: 16 * 48_000,
            max_latency: 4096,
            returns: RETURNS,
            voices: 16,
            workers: 0,
        })
    });
    let mb = bytes as f64 / 1e6;
    assert!(mb < 260.0, "512 tracks hold {mb:.1} MB");
    drop((engine, ctl));
}
