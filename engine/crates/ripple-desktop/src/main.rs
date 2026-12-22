//! Ripple Workspace for Windows: the page (app/web) in a WebView2 window, playing through the
//! native engine on the audio interface (ASIO at 48 kHz) with VST3 plug-ins.
//!
//! The page talks to the engine as it talks to the browser's AudioWorklet, through
//! `window.ipc.postMessage` (see `app/web/lite/native.js`); answers and status come back by
//! `window.__ripple(...)`. Audio for clips goes up as raw floats with `POST /sample`, and
//! finished takes come down with `GET /takes`. Everything else is served from the web folder.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod icon;
// A song given on the command line (a .ripple file opened from Explorer).
#[cfg(any(windows, test))]
mod launch;
// A problem report's native part (the log, the measured buffer, where it is saved).
#[cfg(any(windows, test))]
mod report;

#[cfg(windows)]
fn main() {
    // A plug-in sandbox (crash isolation): the app runs itself to host one plug-in.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--plughost") {
        ripple_native::ripple_vst3::sandbox::child_main(&args[1..]);
    }
    // An isolated Pd patch ("Isolate patches"): the app runs itself to host one patch.
    if args.first().map(String::as_str) == Some("--pdhost") {
        ripple_native::pd_host::child_main(&args[1..]);
    }
    if let Err(e) = app::run() {
        app::fail(&e);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "Ripple Workspace's desktop app runs on Windows (the standard setup); use the browser app here."
    );
    std::process::exit(1);
}
