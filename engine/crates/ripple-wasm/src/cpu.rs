//! The CPU meters for the page (ripple_engine::cpu): the engine's load, each lane's
//! Performance Impact and its instrument's, and one watched lane's devices. The worklet calls
//! `rl_cpu_update` before it reads them (engine-worklet.js postStatus).
//!
//! The browser's clock is the page's, imported as `env.rl_now` (milliseconds: an AudioWorklet
//! has only `Date.now`; app/web/lite/wasmenv.js); the engine times its tracks and devices one
//! block in `ripple_engine::cpu::EVERY`.

use crate::with;
use ripple_engine::cpu::{self, Meters};
use std::cell::RefCell;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
extern "C" {
    fn rl_now() -> f64;
}

#[cfg(target_arch = "wasm32")]
fn now_ns() -> u64 {
    // SAFETY: an import that only reads the page's clock.
    (unsafe { rl_now() } * 1e6) as u64
}

thread_local! {
    static METERS: RefCell<Option<Meters>> = const { RefCell::new(None) };
}

/// Made with the engine (`rl_init`): the meters' room, so reading them never allocates.
pub(crate) fn init(status: &ripple_engine::Status) {
    #[cfg(target_arch = "wasm32")]
    cpu::set_clock(now_ns);
    METERS.with(|m| *m.borrow_mut() = Some(Meters::new(status)));
}

fn meters<R: Default>(f: impl FnOnce(&mut Meters, &ripple_engine::Status) -> R) -> R {
    with(|st| {
        METERS.with(|m| match m.borrow_mut().as_mut() {
            Some(m) => f(m, st.ctl.status()),
            None => R::default(),
        })
    })
}

/// Takes the engine's totals and works out the loads since the last call.
#[no_mangle]
pub extern "C" fn rl_cpu_update() {
    meters(|m, s| m.update(s))
}

/// The engine's share of the time its audio lasts (1.0: all of it), smoothed.
#[no_mangle]
pub extern "C" fn rl_cpu_load() -> f32 {
    meters(|m, _| m.load())
}

/// A lane's share (a track, `RETURN_LANE + r`, `0xffff` the master): Performance Impact.
#[no_mangle]
pub extern "C" fn rl_cpu_track(lane: u32) -> f32 {
    meters(|m, s| m.lane(lane as usize, s))
}

/// A lane's instrument's share.
#[no_mangle]
pub extern "C" fn rl_cpu_instrument(lane: u32) -> f32 {
    meters(|m, s| m.instrument(lane as usize, s))
}

/// Watches a lane's devices (-1: none).
#[no_mangle]
pub extern "C" fn rl_cpu_watch(lane: i32) {
    meters(|m, s| m.watch(s, usize::try_from(lane).ok()))
}

/// The watched lane's row of loads, `rl_cpu_row_len` floats: the lane, its instrument, each
/// device slot, each insert slot (ripple_engine::cpu::ROW).
#[no_mangle]
pub extern "C" fn rl_cpu_row_ptr() -> usize {
    meters(|m, _| m.row().as_ptr() as usize)
}

#[no_mangle]
pub extern "C" fn rl_cpu_row_len() -> u32 {
    cpu::ROW as u32
}
