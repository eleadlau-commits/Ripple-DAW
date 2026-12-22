//! ripple-workspace-native: Ripple Workspace drawn natively (egui on wgpu; DX12 on Windows).
//!
//! `ripple-workspace-native [song.ripple | song folder]` opens a song (the demo song without
//! one). `--device NAME` and `--buffer FRAMES` choose the audio interface (the default
//! driver at 128 frames; off Windows a simulated one where none opens). `--bench [--out report.json]` plays the 500-track frame-time script in a window and
//! writes its report; `--bench-headless [--out report.json] [--no-render]` runs it offscreen.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), String> {
    use ripple_ui::bench;
    let args: Vec<String> = std::env::args().skip(1).collect();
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
    let device = value("--device");
    let buffer = value("--buffer")
        .and_then(|b| b.parse().ok())
        .unwrap_or(ripple_ui::bridge::BUFFER);
    let (engine, note) = ripple_ui::bridge::desktop(device.as_deref(), buffer);
    let mut ws = ripple_ui::Workspace::demo_on(engine);
    ws.shell.start_wanted = song.is_none();
    if let Some(p) = song {
        ws.open_path(std::path::Path::new(p))?;
    }
    if let Some(n) = note {
        ws.set_status(n);
    }
    eframe::run_native(
        "Ripple Workspace",
        ripple_ui::app::native_options(),
        Box::new(|cc| Ok(Box::new(ripple_ui::App::new(cc, ws)))),
    )
    .map_err(|e| e.to_string())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
