//! Draws the clip painters' demo board (src/clips/demo.rs) at each of its zooms to PNGs,
//! through wgpu (a software rasteriser is enough): what CI uploads to look at.
//!
//! `cargo run --example clip_shots -- <out folder>`

use egui_kittest::Harness;
use ripple_ui::clips::{demo, TimeX};
use ripple_ui::tokens;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir).expect("the folder");
    for (name, pps, t0) in demo::ZOOMS {
        let tx = TimeX::new(demo::LABEL_W, t0, pps);
        let mut h = Harness::builder()
            .with_size(demo::shot_size())
            .with_context_setup(tokens::apply)
            .wgpu()
            .build_ui_state(
                move |ui, cp: &mut ripple_ui::clips::ClipPainter| {
                    demo::paint_board_window(cp, ui, tx);
                },
                demo::board(),
            );
        h.run();
        let img = h.render().expect("renders");
        let path = dir.join(format!("clips-{name}.png"));
        img.save(&path).expect("writes the PNG");
        println!("wrote {}", path.display());
    }
}
