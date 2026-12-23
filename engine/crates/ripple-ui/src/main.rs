//! ripple-workspace-native: Ripple Workspace drawn natively (egui on wgpu; DX12 on Windows).
//!
//! `ripple-workspace-native [song.ripple | song folder]` opens a song (the demo song without
//! one). `--device NAME` and `--buffer FRAMES` choose the audio interface (else the one
//! remembered in native-ui.json, or the WebView2 app's; else the default
//! driver at 128 frames; off Windows a simulated one where none opens). `--bench [--out report.json]` plays the 500-track frame-time script in a window and
//! writes its report; `--bench-headless [--out report.json] [--no-render]` runs it offscreen.
//! `--version` prints the build (the installer's check that the exe starts where it is installed).
//! `--plughost` and `--pdhost` are the app run as a plug-in sandbox or an isolated Pd patch
//! (ripple-native starts its own exe for them, as the WebView2 app's main does).
//! `--selftest-isolation <plug-in folder> [--out report.json]` plays a sandboxed plug-in and an
//! isolated Pd patch through those, headless (src/selftest.rs; CI runs it on Windows).

// The release build opens no console window behind the app (run from the Start menu); its
// output still reaches a parent that redirects it (the installer test, the CI bench).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), String> {
    use ripple_ui::bench;
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A plug-in sandbox (crash isolation) or an isolated Pd patch: the app runs itself to host one.
    match args.first().map(String::as_str) {
        Some("--plughost") => ripple_native::ripple_vst3::sandbox::child_main(&args[1..]),
        Some("--pdhost") => ripple_native::pd_host::child_main(&args[1..]),
        Some("--version") => {
            println!(
                "Ripple Workspace (native UI) {} build {}",
                env!("CARGO_PKG_VERSION"),
                option_env!("RIPPLE_BUILD").unwrap_or("dev")
            );
            return Ok(());
        }
        _ => {}
    }
    let flag = |f: &str| args.iter().any(|a| a == f);
    let out = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let write = |json: &str| match &out {
        Some(p) => std::fs::write(p, json).map_err(|e| format!("couldn't write {p}: {e}")),
        None => {
            println!("{json}");
            Ok(())
        }
    };
    // N7f: crash isolation end to end through this exe (no window, no audio interface).
    if let Some(i) = args.iter().position(|a| a == "--selftest-isolation") {
        let folder = args
            .get(i + 1)
            .ok_or("--selftest-isolation needs the folder that holds the plug-in")?;
        let (report, ok) = ripple_ui::selftest::isolation(std::path::Path::new(folder));
        write(&report)?;
        return if ok {
            Ok(())
        } else {
            Err(format!("isolation self-test failed: {report}"))
        };
    }
    if flag("--bench-headless") {
        let report = bench::run_headless(!flag("--no-render"))?;
        return write(&report.to_json());
    }
    if flag("--bench") {
        return bench::run_windowed(out);
    }
    let song = args.iter().enumerate().find_map(|(i, a)| {
        let after_flag = i > 0 && ["--out", "--device", "--buffer"].contains(&args[i - 1].as_str());
        (!a.starts_with("--") && !after_flag).then_some(a)
    });
    // The audio interface (`--device NAME`, `--buffer FRAMES`; the default driver at 128).
    let value = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    // Else the device, buffer and MIDI inputs off remembered from last time (native-ui.json),
    // or the WebView2 app's choice (its settings.json).
    let device = value("--device");
    let buffer = value("--buffer").and_then(|b| b.parse().ok());
    // N7a: a panic's text kept beside the autosaves (the window's catch keeps the song).
    let autosave = ripple_ui::safety::store::default_root();
    ripple_ui::safety::install_panic_hook(autosave.clone());
    let (engine, note) = ripple_ui::audio_prefs::open_desktop(device, buffer);
    let mut ws = ripple_ui::Workspace::demo_on(engine);
    ws.shell.start_wanted = song.is_none();
    if let Some(p) = song {
        ws.open_path(std::path::Path::new(p))?;
    }
    // Autosave, and what a crashed (or killed) session left: restored when no song was given,
    // else offered.
    ws.use_autosave(&autosave);
    ws.start_recovery(song.is_some());
    if let Some(n) = note {
        ws.set_status(n);
    }
    eframe::run_native(
        "Ripple Workspace",
        ripple_ui::app::native_options(),
        Box::new(|cc| Ok(Box::new(ripple_ui::App::new(cc, ws)))),
    )
    .map_err(|e| {
        let e = e.to_string();
        // No console in the release build on Windows: say why the window didn't open.
        #[cfg(windows)]
        rfd::MessageDialog::new()
            .set_title("Ripple Workspace")
            .set_description(format!("Ripple Workspace couldn't start: {e}"))
            .set_level(rfd::MessageLevel::Error)
            .show();
        e
    })
}

#[cfg(target_arch = "wasm32")]
fn main() {}
