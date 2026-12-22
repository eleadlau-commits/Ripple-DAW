//! Renders the Workspace on the demo song (and the 500-track bench song, with the palette
//! open) to PNGs, through wgpu (a software rasteriser is enough): what CI uploads to look at.
//!
//! `cargo run --example screenshot -- <out folder>`

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use ripple_ui::{bench, tokens, Workspace};

fn shot(ws: Workspace, palette: bool, path: &std::path::Path) {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_context_setup(tokens::apply)
        .wgpu()
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run();
    if palette {
        h.key_press_modifiers(Modifiers::COMMAND, Key::K);
        h.run();
    }
    let img = h.render().expect("renders");
    img.save(path).expect("writes the PNG");
    println!("wrote {}", path.display());
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir).expect("the folder");
    shot(Workspace::demo(), false, &dir.join("native-demo.png"));
    shot(
        bench::workspace(),
        true,
        &dir.join("native-500-palette.png"),
    );
    // Automation mode: the demo with an envelope on its first track, and the 500 tracks'.
    let mut demo = Workspace::demo();
    let _ = demo.apply(ripple_ui::app::cmd(
        r#"{"cmd":"setAutomation","lane":0,"key":"gain","points":[[0,0.2],[4,1,0.6],[8,0.5],[12,1.2]]}"#,
    ));
    demo.run("automation");
    shot(demo, false, &dir.join("native-automation.png"));
    shot(
        bench::automation_workspace(),
        false,
        &dir.join("native-500-automation.png"),
    );
}
