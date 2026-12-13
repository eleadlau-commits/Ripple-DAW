//! The browser's entry: the same Workspace on a canvas (`app/web/native/index.html`), drawn by
//! wgpu on WebGPU, or WebGL2 where there is none. It opens the demo song; a song file dropped
//! on the page opens in its place. The engine is the null bridge until the browser's bridge
//! (today's AudioWorklet engine behind `EngineBridge`) is wired in.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// Starts the app on the page's `<canvas id="ripple">` (called by the module as it loads).
#[wasm_bindgen(start)]
pub fn start() {
    let doc = web_sys::window()
        .and_then(|w| w.document())
        .expect("a page");
    let canvas = doc
        .get_element_by_id("ripple")
        .expect("a <canvas id=\"ripple\">")
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .expect("#ripple is a canvas");
    wasm_bindgen_futures::spawn_local(async move {
        let started = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| Ok(Box::new(crate::App::new(cc, crate::Workspace::demo())))),
            )
            .await;
        if let Some(note) = doc.get_element_by_id("loading") {
            match started {
                Ok(()) => note.remove(),
                Err(e) => {
                    note.set_text_content(Some(&format!("Ripple Workspace couldn't start: {e:?}")))
                }
            }
        }
    });
}
