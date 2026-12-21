//! The browser's entry: the same Workspace on a canvas (`app/web/native/index.html`), drawn by
//! wgpu on WebGPU, or WebGL2 where there is none. It opens the demo song; a song file dropped
//! on the page opens in its place.
//!
//! The engine is today's AudioWorklet engine (`app/web/engine-worklet.js` on
//! `ripple_wasm.wasm`) behind ripple-bridge's `WebBridge`. A browser starts sound only from a
//! person's gesture, so the node is made at the first click or key on the page, as
//! `app/web/lite/engine.js` `startNow` makes it; what the bridge sends before then (the song)
//! waits in [`LazyPort`] and goes first, in order.

use ripple_bridge::web::{Incoming, Outgoing, Port};
use ripple_bridge::worklet::WorkletPort;
use ripple_bridge::WebBridge;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Where the engine's files are, from `app/web/native/`.
const BASE: &str = "../";
/// Tracks the worklet is made with (core/lite.js MAX_TRACKS, as the page makes it).
const TRACKS: usize = 512;

/// The worklet as it starts: nothing until a gesture made it, then its port.
#[derive(Default)]
struct Shared {
    ctx: Option<web_sys::AudioContext>,
    port: Option<WorkletPort>,
    node: Option<web_sys::AudioWorkletNode>,
    /// What the bridge posted before the node was there.
    queue: Vec<Outgoing>,
    error: Option<String>,
}

/// The WebBridge's port: posts wait until the node is made.
#[derive(Clone, Default)]
pub struct LazyPort(Rc<RefCell<Shared>>);

impl Port for LazyPort {
    fn post(&mut self, m: Outgoing) {
        let mut s = self.0.borrow_mut();
        match &mut s.port {
            Some(p) => p.post(m),
            None => s.queue.push(m),
        }
    }
    fn receive(&mut self) -> Vec<Incoming> {
        match &mut self.0.borrow_mut().port {
            Some(p) => p.receive(),
            None => Vec::new(),
        }
    }
    fn now(&self) -> f64 {
        self.0.borrow().port.as_ref().map_or(0.0, |p| p.now())
    }
}

impl LazyPort {
    /// The output's latency in ms once the sound runs (None before).
    fn out_ms(&self) -> Option<f64> {
        let s = self.0.borrow();
        let ctx = s.ctx.as_ref()?;
        if s.port.is_none() || ctx.state() != web_sys::AudioContextState::Running {
            return None;
        }
        let get = |k: &str| {
            js_sys::Reflect::get(ctx, &JsValue::from_str(k))
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
        };
        Some((get("baseLatency") + get("outputLatency")) * 1000.0)
    }

    /// Makes the AudioContext (now, inside the gesture, so it may sound), then loads the engine
    /// and makes its node.
    fn start(&self) {
        if self.0.borrow().ctx.is_some() {
            return;
        }
        let opts = web_sys::AudioContextOptions::new();
        opts.set_sample_rate(48_000.0);
        opts.set_latency_hint(&JsValue::from_str("interactive"));
        let ctx = match web_sys::AudioContext::new_with_context_options(&opts) {
            Ok(c) => c,
            Err(e) => {
                self.0.borrow_mut().error = Some(format!("{e:?}"));
                return;
            }
        };
        let _ = ctx.resume();
        self.0.borrow_mut().ctx = Some(ctx.clone());
        let me = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match make_node(&ctx).await {
                Ok(node) => {
                    let clock = ctx.clone();
                    let port = match node.port() {
                        Ok(p) => WorkletPort::new(p, Box::new(move || clock.current_time())),
                        Err(e) => {
                            me.0.borrow_mut().error = Some(format!("{e:?}"));
                            return;
                        }
                    };
                    let mut s = me.0.borrow_mut();
                    let mut port = port;
                    for m in s.queue.drain(..) {
                        port.post(m);
                    }
                    s.port = Some(port);
                    s.node = Some(node);
                }
                Err(e) => {
                    let text = e.as_string().unwrap_or_else(|| format!("{e:?}"));
                    web_sys::console::error_1(&JsValue::from_str(&format!(
                        "Ripple: the engine didn't start: {text}"
                    )));
                    me.0.borrow_mut().error = Some(text);
                }
            }
        });
    }
}

/// engine.js `startNow`: the engine's module, the worklet's script, the node on the output.
async fn make_node(ctx: &web_sys::AudioContext) -> Result<web_sys::AudioWorkletNode, JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let resp: web_sys::Response =
        JsFuture::from(window.fetch_with_str(&format!("{BASE}ripple_wasm.wasm")))
            .await?
            .dyn_into()?;
    if !resp.ok() {
        return Err("The engine is not built yet: run scripts/build-web.sh".into());
    }
    let wasm = JsFuture::from(resp.array_buffer()?).await?;
    JsFuture::from(
        ctx.audio_worklet()?
            .add_module(&format!("{BASE}engine-worklet.js"))?,
    )
    .await?;
    let options = js_sys::Object::new();
    let set = |k: &str, v: &JsValue| js_sys::Reflect::set(&options, &JsValue::from_str(k), v);
    set("wasm", &wasm)?;
    set("threads", &JsValue::NULL)?;
    set("maxBlock", &JsValue::from_f64(1024.0))?;
    set("tracks", &JsValue::from_f64(TRACKS as f64))?;
    set("clipsPerTrack", &JsValue::from_f64(256.0))?;
    let o = web_sys::AudioWorkletNodeOptions::new();
    o.set_number_of_inputs(1);
    o.set_output_channel_count(&js_sys::Array::of1(&JsValue::from_f64(2.0)));
    o.set_processor_options(Some(&options));
    let node = web_sys::AudioWorkletNode::new_with_options(ctx, "ripple-engine", &o)?;
    node.connect_with_audio_node(&ctx.destination())?;
    Ok(node)
}

thread_local! {
    /// What the page's checks read (`engineState()`): playing, the playhead, the loudest master
    /// peak heard since play.
    static STATE: RefCell<(bool, f64, f32, Option<String>)> = const { RefCell::new((false, 0.0, 0.0, None)) };
}

/// The engine as the UI last saw it, as JSON: `{ playing, seconds, heard, error }` (the
/// browser check, scripts/check-native-ui.cjs, reads it).
#[wasm_bindgen(js_name = engineState)]
pub fn engine_state() -> String {
    STATE.with(|s| {
        let s = s.borrow();
        let error = match &s.3 {
            Some(e) => format!("{e:?}"),
            None => "null".into(),
        };
        format!(
            "{{\"playing\":{},\"seconds\":{},\"heard\":{},\"error\":{}}}",
            s.0, s.1, s.2, error
        )
    })
}

/// The Workspace on the page, and the port its engine starts on.
struct WebApp {
    app: crate::App,
    port: LazyPort,
}

impl eframe::App for WebApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let started = self.port.0.borrow().ctx.is_some();
        if !started {
            let gesture = ui.ctx().input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::PointerButton { pressed: true, .. }
                            | egui::Event::Key { pressed: true, .. }
                    )
                })
            });
            if gesture {
                self.port.start();
            }
        }
        self.app.ws.web_audio = Some(self.port.out_ms());
        self.app.ui(ui, frame);
        let ws = &self.app.ws;
        let error = self.port.0.borrow().error.clone();
        STATE.with(|s| {
            *s.borrow_mut() = (
                ws.bridge().transport().playing,
                ws.playhead(),
                ws.master_meter().heard,
                error,
            );
        });
        if started && self.port.0.borrow().port.is_none() {
            // The engine is loading: look again soon.
            ui.ctx().request_repaint();
        }
    }
}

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
                Box::new(|cc| {
                    let port = LazyPort::default();
                    let bridge = WebBridge::new(port.clone(), TRACKS);
                    let ws = crate::Workspace::demo_on(Box::new(bridge));
                    Ok(Box::new(WebApp {
                        app: crate::App::new(cc, ws),
                        port,
                    }))
                }),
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
