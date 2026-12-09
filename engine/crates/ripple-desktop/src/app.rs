use ripple_native::{audio, config, Backend, Msg};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::http::{header, Request, Response, StatusCode};
use wry::WebViewBuilder;

/// Frames per audio callback: the standard setup's buffer.
const BUFFER: u32 = 128;

enum UserEvent {
    /// About 30 times a second: status to the page, freeing, driver resets.
    Tick,
    /// An answer for the page.
    Reply(Value),
}

/// Shows a message box with what went wrong (there is no console).
pub fn fail(msg: &str) {
    let text: Vec<u16> = format!("{msg}\0").encode_utf16().collect();
    let title: Vec<u16> = "Ripple Lite\0".encode_utf16().collect();
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }
    // SAFETY: both strings are NUL-terminated UTF-16.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10);
    }
}

/// The folder holding `app/web` and `core`: next to the exe (`web/`) when installed, or the
/// repository when run from a build.
fn web_root() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("RIPPLE_WEB") {
        return Ok(PathBuf::from(p));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    for dir in exe.ancestors().skip(1) {
        for root in [dir.join("web"), dir.to_path_buf()] {
            if root.join("app/web/index.html").is_file() && root.join("core").is_dir() {
                return Ok(root);
            }
        }
    }
    Err("Ripple Lite's page is missing: keep the web folder next to ripple-lite.exe".into())
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "json" | "briktion" | "ripple" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn respond(status: StatusCode, kind: &str, body: Vec<u8>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, kind)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Cow::Owned(body))
        .expect("a valid response")
}

/// Reads `[frames: u32][left: f32 × frames][right: f32 × frames]`, little-endian.
pub fn read_sample(body: &[u8]) -> Option<(Vec<f32>, Vec<f32>)> {
    let n = u32::from_le_bytes(body.get(..4)?.try_into().ok()?) as usize;
    let floats = body.get(4..4 + 8 * n)?;
    let f = |b: &[u8]| {
        b.chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect::<Vec<f32>>()
    };
    Some((f(&floats[..4 * n]), f(&floats[4 * n..])))
}

/// Writes takes as `[count: u32]` then per take `[track: u32][start: f64][frames: u32][left][right]`.
fn write_takes(takes: &[ripple_engine::Recording]) -> Vec<u8> {
    let mut out = (takes.len() as u32).to_le_bytes().to_vec();
    for t in takes {
        out.extend_from_slice(&(t.track as u32).to_le_bytes());
        out.extend_from_slice(&(t.start as f64).to_le_bytes());
        let n = t.sample.frames() as usize;
        out.extend_from_slice(&(n as u32).to_le_bytes());
        for ch in [&t.sample.left, &t.sample.right] {
            for x in &ch[..n] {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
    out
}

pub fn run() -> Result<(), String> {
    let root = web_root()?;
    let (backend, engine) = Backend::new(config(4096));
    let backend = Arc::new(Mutex::new(backend));

    // The interface: inputs too where there are any.
    let audio = audio::Audio::start(
        None,
        audio::Options {
            buffer: BUFFER,
            record: true,
        },
        engine,
    )
    .or_else(|_| {
        let (b, e) = Backend::new(config(4096));
        *backend.lock().unwrap() = b;
        audio::Audio::start(
            None,
            audio::Options {
                buffer: BUFFER,
                record: false,
            },
            e,
        )
    })
    .map_err(|e| format!("The audio interface could not be opened: {e}"))?;
    let audio = Arc::new(Mutex::new(audio));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("Ripple Lite")
        .with_inner_size(tao::dpi::LogicalSize::new(1600.0, 960.0))
        .with_maximized(true)
        .build(&event_loop)
        .map_err(|e| e.to_string())?;

    let files = root.clone();
    let b_proto = backend.clone();
    let b_ipc = backend.clone();
    let reply = proxy.clone();
    let webview = WebViewBuilder::new()
        .with_initialization_script("window.__RIPPLE_NATIVE__ = { buffer: 128 };")
        .with_custom_protocol("ripple".into(), move |_id, req: Request<Vec<u8>>| {
            let path = req.uri().path().to_string();
            match (req.method().as_str(), path.as_str()) {
                ("POST", "/sample") => match read_sample(req.body()) {
                    Some((l, r)) => {
                        let id = b_proto.lock().unwrap().add_sample(l, r);
                        respond(
                            StatusCode::OK,
                            "application/json",
                            json!({ "id": id }).to_string().into_bytes(),
                        )
                    }
                    None => respond(
                        StatusCode::BAD_REQUEST,
                        "text/plain",
                        b"bad sample".to_vec(),
                    ),
                },
                ("GET", "/takes") => {
                    let takes = b_proto.lock().unwrap().take_takes();
                    respond(
                        StatusCode::OK,
                        "application/octet-stream",
                        write_takes(&takes),
                    )
                }
                (_, p) => {
                    let rel = p.trim_start_matches('/');
                    let file = files.join(rel);
                    // Only what is inside the web folder.
                    let inside = file
                        .canonicalize()
                        .ok()
                        .zip(files.canonicalize().ok())
                        .is_some_and(|(f, r)| f.starts_with(r));
                    match std::fs::read(&file) {
                        Ok(bytes) if inside => respond(StatusCode::OK, mime(&file), bytes),
                        _ => respond(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec()),
                    }
                }
            }
        })
        .with_ipc_handler(move |req: Request<String>| {
            let Ok(msg) = serde_json::from_str::<Msg>(req.body()) else {
                return;
            };
            if let Some(answer) = b_ipc.lock().unwrap().handle(msg) {
                let _ = reply.send_event(UserEvent::Reply(answer));
            }
        })
        .with_url("http://ripple.localhost/app/web/index.html")
        .with_devtools(cfg!(debug_assertions))
        .build(&window)
        .map_err(|e| format!("WebView2 could not start: {e}"))?;

    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(33));
        if proxy.send_event(UserEvent::Tick).is_err() {
            break;
        }
    });

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::Tick) => {
                let status = {
                    let mut b = backend.lock().unwrap();
                    b.collect();
                    b.status()
                };
                if let Ok(mut a) = audio.lock() {
                    backend
                        .lock()
                        .unwrap()
                        .set_record_offset(a.shared.record_offset());
                    if let Err(e) = a.poll() {
                        let _ = webview.evaluate_script(&format!(
                            "window.__ripple && window.__ripple({})",
                            json!({ "type": "error", "message": e })
                        ));
                    }
                }
                let _ = webview
                    .evaluate_script(&format!("window.__ripple && window.__ripple({status})"));
            }
            Event::UserEvent(UserEvent::Reply(v)) => {
                let _ =
                    webview.evaluate_script(&format!("window.__ripple && window.__ripple({v})"));
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *flow = ControlFlow::Exit,
            _ => {}
        }
    });
}
