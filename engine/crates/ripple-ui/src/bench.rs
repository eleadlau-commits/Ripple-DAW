//! The frame-time bench: a 500-track song (24 MIDI clips of 32 notes on each track, groups,
//! some folded) opened in the Workspace and a fixed 24 s script played one step per frame on
//! the whole arrangement (heads, ruler, grid, clips), as PR #135's prototype did
//! (`engine/proto/native-ui` on its branch): 0-8 s scroll down through every track and back;
//! 8-14 s zoom the tracks' height in and out; 14-18 s zoom the timeline in to 16 times and out
//! to a sixteenth (the whole song and more on screen), scrolled to the middle; 18-24 s play,
//! the transport moving and the view following it.
//!
//! Headless ([`run_headless`]: CI's gate, on Linux's software Vulkan) it times each frame's
//! work (egui's pass over the Workspace, then tessellation) and, with a GPU or a software
//! rasteriser, the render to an offscreen 1600 x 900 target until the GPU is done.
//! Windowed ([`run_windowed`]: the Windows artifact, on DX12) it measures what a person sees:
//! the interval between frames with vsync off.

use std::time::{Duration, Instant};

use ripple_song::json::{parse, Value};
use ripple_song::{Obj, Song};

use crate::app::Workspace;
use crate::arrange::layout::{DEFAULT_PPS, MAX_PPS, MIN_PPS};
use crate::bridge::NullBridge;
use crate::tokens;

pub const TRACKS: usize = 500;
pub const CLIPS_PER_TRACK: usize = 24;
pub const NOTES_PER_CLIP: usize = 32;
/// Where the song's clips end (s): 24 clips 40 s apart, 32 s long, up to 7 s late.
pub const SONG_SECONDS: f64 = (CLIPS_PER_TRACK as f64 - 1.0) * 40.0 + 32.0 + 7.0;
/// A group every 20 tracks holding the next 9; every third group folded.
pub const GROUP_EVERY: usize = 20;
pub const GROUP_SIZE: usize = 9;
/// 24 s of script at 60 steps a second.
pub const FRAMES: usize = 1440;
pub const STEPS_PER_SECOND: f32 = 60.0;
/// Frames drawn before measuring (the font atlas, first layouts).
pub const WARMUP: usize = 30;
pub const WIDTH: f32 = 1600.0;
pub const HEIGHT: f32 = 900.0;

/// The deterministic generator the prototype and the page's bench use (xorshift32).
pub struct Rng(u32);
impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed.max(1))
    }
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: u32) -> u32 {
        self.next_u32() % n
    }
}

fn num(x: f64) -> Value {
    Value::Num(x)
}

/// The 500-track song, as a saved file's text opens (so it goes through ripple-song's reading
/// and mending as any song does).
pub fn song() -> Song {
    let base = Song::new_song("Bench: 500 tracks", 1_765_000_000_000.0, 1).save(1.0);
    let mut file = match parse(&base) {
        Ok(Value::Obj(o)) => o,
        _ => unreachable!("a saved song is an object"),
    };
    let mut rng = Rng::new(0x5eed);
    let mut tracks = Vec::with_capacity(TRACKS);
    let mut midi = Vec::new();
    let mut groups = 0;
    for lane in 0..TRACKS {
        let mut t = Obj::new();
        t.insert("lane", num(lane as f64));
        let slot = lane % GROUP_EVERY;
        if slot == 0 {
            groups += 1;
            t.insert("name", format!("Group {groups}"));
            t.insert("group", true);
            if groups % 3 == 0 {
                t.insert("folded", true);
            }
        } else {
            t.insert("name", format!("Track {}", lane + 1));
            if slot <= GROUP_SIZE {
                t.insert("output", num((lane - slot) as f64));
            }
            if lane % 7 == 3 {
                t.insert("mute", true);
            }
            if lane % 11 == 5 {
                t.insert("solo", true);
            }
            for c in 0..CLIPS_PER_TRACK {
                let notes: Vec<Value> = (0..NOTES_PER_CLIP)
                    .map(|n| {
                        let mut o = Obj::new();
                        o.insert("p", num(48.0 + rng.below(24) as f64));
                        o.insert("t", num(n as f64));
                        o.insert("d", num(0.5 + rng.below(4) as f64 * 0.25));
                        o.insert("v", num(100.0));
                        Value::Obj(o)
                    })
                    .collect();
                let mut clip = Obj::new();
                clip.insert("id", format!("bench-{lane}-{c}"));
                clip.insert("lane", num(lane as f64));
                clip.insert("at", num(c as f64 * 40.0 + (lane % 8) as f64));
                clip.insert("len", num(32.0));
                clip.insert("name", format!("Clip {}", c + 1));
                clip.insert("notes", Value::Arr(notes));
                midi.push(Value::Obj(clip));
            }
        }
        tracks.push(Value::Obj(t));
    }
    if let Some(Value::Obj(room)) = file.get_mut("room") {
        room.insert("tracks", Value::Arr(tracks));
        room.insert("midi", Value::Arr(midi));
    }
    Song::open(&Value::Obj(file).to_json(), 1_765_000_000_000.0, 1).expect("the bench song opens")
}

/// Where the view is at one step of the script.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewAt {
    pub scroll_y: f32,
    pub track_h: f32,
    /// The timeline's zoom (points a second) and the second at its left edge; None: left as
    /// it is (following the playhead).
    pub pps: Option<f64>,
    pub scroll_x: Option<f64>,
    pub playing: bool,
    pub seconds: f64,
}

/// The script at `step`, for `rows` rows shown in a list `height` high.
pub fn view_at(step: usize, rows: usize, height: f32) -> ViewAt {
    let t = step as f32 / STEPS_PER_SECOND;
    let pi = std::f32::consts::PI;
    let max_y = |h: f32| (rows as f32 * h - height).max(0.0);
    let h0 = tokens::TRACK_H;
    let pps0 = DEFAULT_PPS;
    if t < 8.0 {
        ViewAt {
            scroll_y: (1.0 - (pi * t / 4.0).cos()) / 2.0 * max_y(h0),
            track_h: h0,
            pps: Some(pps0),
            scroll_x: Some(0.0),
            playing: false,
            seconds: 0.0,
        }
    } else if t < 14.0 {
        // In to nearly three times as tall and out to a third, the middle kept in view.
        let h = h0 * 2f32.powf(1.5 * (2.0 * pi * (t - 8.0) / 6.0).sin());
        ViewAt {
            scroll_y: max_y(h) / 2.0,
            track_h: h,
            pps: Some(pps0),
            scroll_x: Some(0.0),
            playing: false,
            seconds: 0.0,
        }
    } else if t < 18.0 {
        // The timeline in to 16 times and out to a sixteenth, round the song's middle.
        let pps =
            pps0 * 2f64.powf(4.0 * (2.0 * std::f64::consts::PI * (t as f64 - 14.0) / 4.0).sin());
        let mid = SONG_SECONDS / 2.0;
        ViewAt {
            scroll_y: max_y(h0) / 2.0,
            track_h: h0,
            pps: Some(pps),
            scroll_x: Some((mid - (WIDTH - tokens::HEAD_W) as f64 / 2.0 / pps).max(0.0)),
            playing: false,
            seconds: 0.0,
        }
    } else {
        ViewAt {
            scroll_y: max_y(h0) / 2.0,
            track_h: h0,
            pps: None,
            scroll_x: None,
            playing: true,
            seconds: (t - 18.0) as f64,
        }
    }
}

/// Puts the script's step into the Workspace (scroll, height, transport).
pub(crate) fn set_view(ws: &mut Workspace, v: &ViewAt) {
    ws.view.scroll_to = Some(v.scroll_y);
    ws.view.track_h = v.track_h;
    if ws.session.open {
        // The Session View's grid scrolls with the list (down and across; it clamps), its
        // clips playing throughout (stopping the transport would stop them).
        ws.session.scroll = egui::vec2(v.scroll_y, v.scroll_y);
        return;
    }
    if let Some(pps) = v.pps {
        ws.view.arrange.time.pps = pps.clamp(MIN_PPS, MAX_PPS);
    }
    if let Some(x) = v.scroll_x {
        ws.view.arrange.time.scroll_x = x;
    }
    let tr = ws.bridge().transport();
    if v.playing != tr.playing {
        ws.run("play");
    }
}

/// The Workspace on the bench song, the null engine under it.
pub fn workspace() -> Workspace {
    Workspace::new(song(), Box::new(NullBridge::default()))
}

/// Mean and quantiles of a list of times (ms).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub mean: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

impl Stats {
    pub fn of(v: &[f64]) -> Stats {
        if v.is_empty() {
            return Stats::default();
        }
        let mut s = v.to_vec();
        s.sort_by(f64::total_cmp);
        let q = |p: f64| s[((s.len() - 1) as f64 * p).round() as usize];
        Stats {
            mean: s.iter().sum::<f64>() / s.len() as f64,
            p50: q(0.5),
            p95: q(0.95),
            p99: q(0.99),
            max: s[s.len() - 1],
        }
    }
    fn json(&self) -> String {
        format!(
            "{{\"mean\":{:.3},\"p50\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3}}}",
            self.mean, self.p50, self.p95, self.p99, self.max
        )
    }
}

/// A run's numbers (ms per frame).
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub mode: &'static str,
    pub frames: usize,
    /// Vertices drawn per frame, on average (headless): what the frames hold.
    pub vertices: usize,
    /// egui's pass over the Workspace and tessellation (CPU).
    pub work: Stats,
    /// The render until the GPU finished (headless), or none.
    pub render: Option<Stats>,
    /// Work and render (headless) or the interval between frames (windowed).
    pub frame: Stats,
    pub adapter: Option<String>,
    pub build_ms: f64,
    pub peak_mb: f64,
    pub tracks: usize,
}

impl Report {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"mode\":\"{}\",\"tracks\":{},\"frames\":{},\"vertices\":{},\"work\":{},\"render\":{},\"frame\":{},\"adapter\":{},\"buildMs\":{:.1},\"peakMB\":{:.1},\"window\":[{},{}]}}",
            self.mode,
            self.tracks,
            self.frames,
            self.vertices,
            self.work.json(),
            self.render.map_or("null".into(), |r| r.json()),
            self.frame.json(),
            self.adapter
                .as_ref()
                .map_or("null".into(), |a| Value::from(a.as_str()).to_json()),
            self.build_ms,
            self.peak_mb,
            WIDTH,
            HEIGHT
        )
    }
}

/// An offscreen wgpu target egui renders into (a software rasteriser is welcome: CI has one).
struct Gpu {
    device: eframe::wgpu::Device,
    queue: eframe::wgpu::Queue,
    renderer: eframe::egui_wgpu::Renderer,
    view: eframe::wgpu::TextureView,
    adapter: String,
}

impl Gpu {
    fn new() -> Result<Gpu, String> {
        use eframe::egui_wgpu;
        use eframe::wgpu;
        let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        if cfg!(windows) {
            setup.instance_descriptor.backends = wgpu::Backends::DX12;
        }
        setup
            .instance_descriptor
            .backends
            .remove(wgpu::Backends::BROWSER_WEBGPU);
        let instance = pollster::block_on(egui_wgpu::WgpuSetup::CreateNew(setup).new_instance());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("bench"),
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU device: {e}"))?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer =
            egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bench target"),
            size: wgpu::Extent3d {
                width: WIDTH as u32,
                height: HEIGHT as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Gpu {
            device,
            queue,
            renderer,
            view,
            adapter: format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type),
        })
    }

    /// Draws one frame and waits for the GPU to finish it.
    fn render(
        &mut self,
        prims: &[egui::ClippedPrimitive],
        textures: &egui::TexturesDelta,
    ) -> Result<(), String> {
        use eframe::wgpu;
        for (id, deltas) in &textures.set {
            for delta in deltas {
                self.renderer
                    .update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        let screen = eframe::egui_wgpu::ScreenDescriptor {
            size_in_pixels: [WIDTH as u32, HEIGHT as u32],
            pixels_per_point: 1.0,
        };
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        let user =
            self.renderer
                .update_buffers(&self.device, &self.queue, &mut enc, prims, &screen);
        {
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("bench pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.renderer.render(&mut pass, prims, &screen);
        }
        self.queue
            .submit(user.into_iter().chain(std::iter::once(enc.finish())));
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })
            .map_err(|e| format!("the GPU didn't finish: {e}"))?;
        for id in &textures.free {
            self.renderer.free_texture(id);
        }
        Ok(())
    }
}

/// The rows the list shows (a folded group's tracks hidden).
pub(crate) fn shown_rows(ws: &mut Workspace) -> usize {
    ws.tracks().iter().filter(|r| !r.hidden).count()
}

/// The list's height in the bench's window (the window less the top bar and status line).
pub(crate) fn list_height() -> f32 {
    HEIGHT - tokens::BAR_H - 24.0
}

/// Plays the script offscreen: each frame's work, and its render when `render` (and a GPU or
/// software rasteriser is there; without one, `render` is an error).
pub fn run_headless(render: bool) -> Result<Report, String> {
    run_headless_frames(render, FRAMES)
}

/// [`run_headless`] for the first `frames` steps of the script (the debug build's smoke test).
pub fn run_headless_frames(render: bool, frames: usize) -> Result<Report, String> {
    let t0 = Instant::now();
    let ws = workspace();
    run_headless_on(ws, t0, render, frames)
}

/// The 500-track song with an envelope on every track (volume: a point every two seconds over
/// the song), in automation mode: each track's lane open, as the automation frame gate plays it.
pub fn automation_workspace() -> Workspace {
    let mut song = song();
    let mut cmds = Vec::with_capacity(TRACKS);
    for lane in 0..TRACKS {
        let points: Vec<Value> = (0..(SONG_SECONDS / 2.0) as usize)
            .map(|i| {
                let v = 0.25 + 0.75 * ((i + lane) % 5) as f64 / 4.0;
                Value::Arr(vec![num(i as f64 * 2.0), num(v)])
            })
            .collect();
        let mut c = Obj::new();
        c.insert("cmd", "setAutomation");
        c.insert("lane", num(lane as f64));
        c.insert("key", "gain");
        c.insert("points", Value::Arr(points));
        cmds.push(Value::Obj(c));
    }
    let mut batch = Obj::new();
    batch.insert("cmd", "batch");
    batch.insert("cmds", Value::Arr(cmds));
    song.apply(&Value::Obj(batch))
        .expect("every track's envelope");
    song.clear_history();
    let mut ws = Workspace::new(song, Box::new(NullBridge::default()));
    ws.run("automation");
    ws
}

/// The kinds of the device panel's gate: a 12-device chain on the first track, each with a
/// face (N7b: curves, transfer curves, meters, a spectrum).
pub const CHAIN: [&str; 12] = [
    "eq8",
    "comp",
    "gate",
    "glue",
    "limiter",
    "spectrum",
    "utility",
    "saturator",
    "autoFilter",
    "echo",
    "hybrid",
    "eq",
];

/// The bench song with [`CHAIN`] on its first track (selected: the device panel shows it
/// through the whole script), on a null engine whose meters move every frame (every track's
/// level and reduction, the master's) and that reports an output spectrum and a Spectrum
/// device's: the faces' meters and spectra are redrawn live.
pub fn devices_workspace() -> Workspace {
    ripple_bridge::registry::install();
    let mut song = song();
    let cmds: Vec<Value> = CHAIN
        .iter()
        .map(|k| {
            let mut c = Obj::new();
            c.insert("cmd", "insertDevice");
            c.insert("lane", Value::Num(0.0));
            c.insert("kind", *k);
            Value::Obj(c)
        })
        .collect();
    let mut batch = Obj::new();
    batch.insert("cmd", "batch");
    batch.insert("cmds", Value::Arr(cmds));
    song.apply(&Value::Obj(batch)).expect("the chain");
    song.clear_history();
    let tracks = 600; // every lane of the bench song (500 tracks)
    let mut bridge = NullBridge::default();
    bridge.wobble = true;
    bridge.levels = ripple_bridge::Meters {
        tracks: vec![0.7; tracks],
        reductions: vec![9.0; tracks],
        returns: vec![0.4; 4],
        master: [0.8, 0.8],
        master_reductions: [4.0, 2.0],
        loudness: [-14.0; 3],
        power: None,
    };
    bridge.spectrum = Some(
        (0..ripple_bridge::SPECTRUM_BANDS)
            .map(|i| -20.0 - i as f32 * 0.4)
            .collect(),
    );
    let mut ws = Workspace::new(song, Box::new(bridge));
    ws.view.selected = 0;
    ws
}

/// [`run_headless_frames`] on a Workspace made since `t0` (its making is the report's build).
pub fn run_headless_on(
    mut ws: Workspace,
    t0: Instant,
    render: bool,
    frames: usize,
) -> Result<Report, String> {
    let rows = shown_rows(&mut ws);
    run_headless_with(ws, t0, render, frames, &mut |ws, step| {
        set_view(ws, &view_at(step, rows, list_height()))
    })
}

/// [`run_headless_on`] with another script: `script(ws, step)` sets each step's view (the
/// mixer's gate scrolls its strips).
pub fn run_headless_with(
    mut ws: Workspace,
    t0: Instant,
    render: bool,
    frames: usize,
    script: &mut dyn FnMut(&mut Workspace, usize),
) -> Result<Report, String> {
    let build_ms = t0.elapsed().as_secs_f64() * 1e3;
    let mut gpu = if render { Some(Gpu::new()?) } else { None };
    let ctx = egui::Context::default();
    tokens::apply(&ctx);
    let mut work = Vec::with_capacity(frames);
    let mut rend = Vec::with_capacity(frames);
    let mut total = Vec::with_capacity(frames);
    let mut vertices = 0usize;
    for i in 0..WARMUP + frames {
        let step = i.saturating_sub(WARMUP);
        script(&mut ws, step);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(WIDTH, HEIGHT),
            )),
            time: Some(i as f64 / STEPS_PER_SECOND as f64),
            predicted_dt: 1.0 / STEPS_PER_SECOND,
            ..Default::default()
        };
        let a = Instant::now();
        let mut out = ctx.run_ui(input, |ui| ws.ui(ui));
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        let w = a.elapsed().as_secs_f64() * 1e3;
        if i >= WARMUP {
            vertices += prims
                .iter()
                .map(|p| match &p.primitive {
                    egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                    _ => 0,
                })
                .sum::<usize>();
        }
        let b = Instant::now();
        if let Some(g) = gpu.as_mut() {
            g.render(&prims, &out.textures_delta)?;
        }
        // Applied (or, with nothing to draw on, let go of on purpose).
        out.textures_delta.clear();
        let r = b.elapsed().as_secs_f64() * 1e3;
        if i >= WARMUP {
            work.push(w);
            rend.push(r);
            total.push(w + r);
        }
    }
    Ok(Report {
        mode: "headless",
        frames,
        vertices: vertices / frames.max(1),
        work: Stats::of(&work),
        render: gpu.as_ref().map(|_| Stats::of(&rend)),
        frame: Stats::of(&total),
        adapter: gpu.map(|g| g.adapter),
        build_ms,
        peak_mb: memory_peak_mb(),
        tracks: TRACKS,
    })
}

/// Plays the script in a window (vsync off), writes the report to `out` (or prints it) and
/// closes.
pub fn run_windowed(out: Option<String>) -> Result<(), String> {
    let t0 = Instant::now();
    let mut ws = workspace();
    let rows = shown_rows(&mut ws);
    let build_ms = t0.elapsed().as_secs_f64() * 1e3;
    let app = Windowed {
        ws,
        rows,
        build_ms,
        step: 0,
        last: None,
        intervals: Vec::with_capacity(FRAMES),
        work: Vec::with_capacity(FRAMES),
        out,
        done: false,
    };
    eframe::run_native(
        "Ripple Workspace: frame-time bench",
        crate::app::native_options_with(false),
        Box::new(|cc| {
            tokens::apply(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())
}

struct Windowed {
    ws: Workspace,
    rows: usize,
    build_ms: f64,
    step: usize,
    last: Option<Instant>,
    intervals: Vec<f64>,
    work: Vec<f64>,
    out: Option<String>,
    done: bool,
}

impl eframe::App for Windowed {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let now = Instant::now();
        let measuring = self.step >= WARMUP;
        if let (Some(l), true) = (self.last, measuring) {
            self.intervals.push((now - l).as_secs_f64() * 1e3);
            if let Some(cpu) = frame.info().cpu_usage {
                self.work.push(cpu as f64 * 1e3);
            }
        }
        self.last = Some(now);
        if self.step >= WARMUP + FRAMES {
            if !self.done {
                self.done = true;
                let adapter = frame
                    .wgpu_render_state()
                    .map(|r| eframe::egui_wgpu::adapter_info_summary(&r.adapter.get_info()));
                let report = Report {
                    mode: "windowed",
                    frames: self.intervals.len(),
                    vertices: 0,
                    work: Stats::of(&self.work),
                    render: None,
                    frame: Stats::of(&self.intervals),
                    adapter,
                    build_ms: self.build_ms,
                    peak_mb: memory_peak_mb(),
                    tracks: TRACKS,
                };
                let json = report.to_json();
                match &self.out {
                    Some(p) => {
                        if let Err(e) = std::fs::write(p, &json) {
                            eprintln!("couldn't write {p}: {e}");
                        }
                    }
                    None => println!("{json}"),
                }
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        let v = view_at(
            self.step.saturating_sub(WARMUP),
            self.rows,
            ui.ctx().content_rect().height() - tokens::BAR_H - 24.0,
        );
        set_view(&mut self.ws, &v);
        self.ws.ui(ui);
        self.step += 1;
        ui.ctx().request_repaint();
    }
}

/// The process's peak memory in MB (working set on Windows, resident on Linux).
#[cfg(windows)]
pub fn memory_peak_mb() -> f64 {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: a zeroed counters struct with its size set, filled by the call.
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) != 0 {
            return c.PeakWorkingSetSize as f64 / 1048576.0;
        }
    }
    0.0
}

#[cfg(not(windows))]
pub fn memory_peak_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
        .find(|l| l.starts_with("VmHWM:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|n| n.parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_song_has_500_tracks_in_groups() {
        let mut ws = workspace();
        let rows = ws.tracks().to_vec();
        assert_eq!(rows.len(), TRACKS);
        assert_eq!(
            rows.iter().filter(|r| r.group).count(),
            TRACKS / GROUP_EVERY
        );
        let folded = TRACKS / GROUP_EVERY / 3;
        assert_eq!(
            rows.iter().filter(|r| r.hidden).count(),
            folded * GROUP_SIZE
        );
        assert_eq!(rows[1].depth, 1);
        assert_eq!(
            ws.song()
                .room()
                .get("midi")
                .and_then(Value::as_arr)
                .map(Vec::len),
            Some((TRACKS - TRACKS / GROUP_EVERY) * CLIPS_PER_TRACK)
        );
    }

    #[test]
    fn the_script_scrolls_to_the_bottom_and_zooms() {
        let (rows, h) = (455, 800.0);
        let max_y = rows as f32 * tokens::TRACK_H - h;
        assert!((view_at(4 * 60, rows, h).scroll_y - max_y).abs() < 1.0);
        assert!(view_at(9 * 60 + 30, rows, h).track_h > 2.5 * tokens::TRACK_H);
        assert!(view_at(12 * 60 + 30, rows, h).track_h < tokens::TRACK_H / 2.5);
        // The timeline zoomed in and out round the song's middle.
        let zin = view_at(15 * 60, rows, h);
        let zout = view_at(17 * 60, rows, h);
        assert!((zin.pps.unwrap() - DEFAULT_PPS * 16.0).abs() < 1e-6);
        assert!((zout.pps.unwrap() - DEFAULT_PPS / 16.0).abs() < 1e-6);
        assert!(zin.scroll_x.unwrap() > 400.0 && zout.scroll_x.unwrap() < 300.0);
        let end = view_at(FRAMES - 1, rows, h);
        assert!(end.playing && end.seconds > 5.9 && end.pps.is_none());
    }

    #[test]
    fn stats_are_quantiles() {
        let v: Vec<f64> = (1..=100).map(f64::from).collect();
        let s = Stats::of(&v);
        assert_eq!((s.p50, s.max), (51.0, 100.0));
    }
}
