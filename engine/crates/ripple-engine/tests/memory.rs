//! What an engine holds up front (M20): a track's built-in instrument makes the registered
//! instruments only when asked for (a Tension alone is about 250 KB), so an engine of 512
//! tracks, as the browser and the desktop make it, stays small. Counts the bytes asked of the
//! allocator.

use ripple_engine::{instrument, new, Command, Config, RETURNS};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;

/// The count is the whole process's: one test at a time.
static TURN: Mutex<()> = Mutex::new(());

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
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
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

#[test]
fn tracks_switched_off_give_back_their_delay_rings() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    // The desktop's room for delay compensation: six stereo rings of 16385 frames a track.
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 64,
        clips_per_track: 4,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 16384,
        returns: RETURNS,
        voices: 4,
        workers: 0,
    });
    let ring = ripple_engine::rings::Rings::new(16384).floats() as isize * 4;
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let switch = |ctl: &mut ripple_engine::Controller, active: bool| {
        for track in 0..32 {
            ctl.send(Command::SetTrackActive {
                track,
                active,
                rings: None,
            })
            .unwrap();
        }
    };
    let ((), off) = held(|| {
        switch(&mut ctl, false);
        engine.process(&mut l, &mut r);
        ctl.collect();
    });
    assert!(
        off < -30 * ring,
        "32 tracks off gave back {} MB (their rings: {} MB)",
        -off as f64 / 1e6,
        32 * ring / 1_000_000
    );
    // Back on, they have their rings again.
    let ((), on) = held(|| {
        switch(&mut ctl, true);
        engine.process(&mut l, &mut r);
        ctl.collect();
    });
    assert!(on > 30 * ring, "back on: {} MB", on as f64 / 1e6);
    drop((engine, ctl));
}
