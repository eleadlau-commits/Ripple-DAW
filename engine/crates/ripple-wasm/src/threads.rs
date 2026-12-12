//! The browser's worker pool (M23). Built for `wasm32-wasip1-threads` (shared memory, atomics;
//! `scripts/build-web.sh` makes `ripple_wasm_threads.wasm`), the engine's worker threads are
//! Web Workers the page starts when the module asks (`wasi.thread-spawn`, answered by
//! `app/web/lite/wasi-threads.js`), each running the same module on the same memory. The page
//! loads this build only when it is cross-origin isolated (`app/web/lite/threads.js`);
//! otherwise, and in the plain `wasm32-unknown-unknown` build, the engine stays on the
//! AudioWorklet's thread, as before. The mix is bit for bit the same with or without workers
//! (the engine's `multicore` tests).

use std::sync::atomic::{AtomicUsize, Ordering};

/// The most workers the page may ask for.
pub const MAX_WORKERS: usize = 15;

/// Workers the next [`crate::rl_init`] makes.
static WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Whether this build can make threads: the wasi-threads build can (`target_feature =
/// "atomics"` is not a stable cfg), the plain `wasm32-unknown-unknown` one can't.
pub const fn threaded() -> bool {
    !cfg!(all(target_arch = "wasm32", target_os = "unknown"))
}

/// Workers the next engine is made with.
pub fn workers() -> usize {
    WORKERS.load(Ordering::Relaxed)
}

/// Asks for `n` worker threads in the engine the next `rl_init` makes (call before it). Returns
/// how many it will have: none in a build without threads.
#[no_mangle]
pub extern "C" fn rl_set_workers(n: u32) -> u32 {
    let n = if threaded() {
        (n as usize).min(MAX_WORKERS)
    } else {
        0
    };
    WORKERS.store(n, Ordering::Relaxed);
    n as u32
}

/// 1 in the threads build, 0 in the plain one.
#[no_mangle]
pub extern "C" fn rl_threaded() -> u32 {
    threaded() as u32
}

/// The engine's worker threads (0 on one thread).
#[no_mangle]
pub extern "C" fn rl_workers() -> u32 {
    crate::with(|st| st.engine.config().workers as u32)
}

/// The Web Audio render quantum: the worklet's blocks.
const QUANTUM: usize = 128;

/// Renders the tracks nothing live reaches `depth` blocks ahead on the workers (0: off), as
/// the desktop app does ([`ripple_engine::Engine::set_anticipative_depth`]). Nothing without
/// workers.
#[no_mangle]
pub extern "C" fn rl_anticipative(depth: u32) -> i32 {
    crate::with(|st| {
        st.engine.set_anticipative(depth > 0);
        // Rings for the worklet's 128-frame quanta at this depth (M25; asked once, as the
        // engine is set up, before it plays).
        st.engine.size_ahead(depth.max(1) as usize, QUANTUM);
        0
    })
}

/// Blocks of tracks rendered ahead so far, summed over the tracks (a check that the workers run).
#[no_mangle]
pub extern "C" fn rl_ahead_tracks() -> f64 {
    crate::with(|st| st.engine.ahead_stats().tracks as f64)
}
