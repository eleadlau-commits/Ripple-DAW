//! The patch devices' side of the browser's engine (Patch Effect, Patch MIDI Effect, Patch
//! Instrument: ripple-engine's kinds/pd_*.rs). Pd itself is a second WebAssembly module
//! (app/web/ripple_pd.wasm, scripts/build-pd-wasm.sh) that the page loads when a song first
//! needs a patch; ripple-pd's calls into it are this module's imports, which the page's bridge
//! (app/web/lite/pd-bridge.js) forwards. Everything here is the control side (the worklet's
//! message handler), never inside `rl_process`.
//!
//! - `rl_pd_text(len)`: room for a patch's text (UTF-8), which the page writes there; then
//!   `rl_pd_register(len)` keeps it by its number for the devices that name it.
//! - `rl_pd_ready()`: 1 once Pd runs (the module is loaded and set up).
//! - `rl_pd_console()`: every loaded patch's console as JSON
//!   (ripple_pd::console::reports_json) at `rl_pd_console_ptr()`; its length.
//! - `rl_pd_probe(len, ticks)`: the patch at `rl_pd_text` played through ripple_pd::probe; a
//!   pointer to its `ticks × 128` samples (0 if it didn't load). The tests compare it with the
//!   desktop's.

use std::cell::RefCell;

thread_local! {
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static CONSOLE: RefCell<String> = const { RefCell::new(String::new()) };
    static PROBE: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

/// The text at `rl_pd_text`, its first `len` bytes.
fn text(len: u32) -> String {
    TEXT.with(|t| {
        let t = t.borrow();
        String::from_utf8_lossy(&t[..(len as usize).min(t.len())]).into_owned()
    })
}

#[no_mangle]
pub extern "C" fn rl_pd_text(len: u32) -> usize {
    TEXT.with(|t| {
        let mut t = t.borrow_mut();
        t.clear();
        t.resize(len as usize, 0);
        t.as_mut_ptr() as usize
    })
}

#[no_mangle]
pub extern "C" fn rl_pd_register(len: u32) -> i32 {
    let text = text(len);
    if text.is_empty() {
        return 0;
    }
    ripple_pd::register(&text);
    1
}

#[no_mangle]
pub extern "C" fn rl_pd_ready() -> i32 {
    ripple_pd::available() as i32
}

#[no_mangle]
pub extern "C" fn rl_pd_console() -> usize {
    CONSOLE.with(|c| {
        let mut c = c.borrow_mut();
        *c = ripple_pd::console::reports_json();
        c.len()
    })
}

#[no_mangle]
pub extern "C" fn rl_pd_console_ptr() -> usize {
    CONSOLE.with(|c| c.borrow().as_ptr() as usize)
}

#[no_mangle]
pub extern "C" fn rl_pd_probe(len: u32, ticks: u32) -> usize {
    let text = text(len);
    PROBE.with(|p| {
        let mut p = p.borrow_mut();
        match ripple_pd::probe(&text, ticks as usize) {
            Some(v) => {
                *p = v;
                p.as_ptr() as usize
            }
            None => 0,
        }
    })
}
