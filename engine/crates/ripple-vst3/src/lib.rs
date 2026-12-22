//! Hosts VST3 plug-ins as [`ripple_engine::Plugin`]s.
//!
//! [`Module::load`] opens a `.vst3` (a bundle folder or, on Windows, a single file) and
//! [`Module::classes`] lists what it holds. [`Module::instantiate`] makes a plug-in and returns
//! its two halves: a [`Vst3`] the control side keeps (parameters, state) and a [`Processor`]
//! that goes to the engine with `Command::SetPlugin`. Everything the processor needs on the
//! audio thread is sized when it is made; the plug-in's own code is the plug-in's business.

// The VST3 enum and character types differ between Windows and other systems, so casts that
// are no-ops on one are needed on the other.
#![allow(clippy::unnecessary_cast)]

pub mod ara;
mod host;
pub mod sandbox;

pub use ara::{AraFactory, Document, Model, RegionModel, SourceModel, TrackModel, Updates};
use host::{read_cstring, read_wstring, Changes, Events, Handler, HostApp, Stream};
pub use host::{Edit, Gesture};
use ripple_engine::{EventKind, NoteEvent, Plugin, Transport, PLUGIN_OUTS, SAMPLE_RATE};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vst3::{ComPtr, ComWrapper, Interface, Steinberg::Vst::*, Steinberg::*};

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn err<T>(msg: impl Into<String>) -> Result<T, Error> {
    Err(Error(msg.into()))
}

/// What a module offers: one playable or effect class.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassInfo {
    pub cid: [u8; 16],
    pub name: String,
    pub vendor: String,
    /// VST3 sub-categories, such as `Instrument|Synth` or `Fx|Reverb`.
    pub categories: String,
}

impl ClassInfo {
    /// Whether it plays notes (an instrument) rather than changing audio.
    pub fn is_instrument(&self) -> bool {
        self.categories.split('|').any(|c| c == "Instrument")
    }
}

/// The standard place for VST3 plug-ins.
pub fn standard_folders() -> Vec<PathBuf> {
    if cfg!(windows) {
        vec![PathBuf::from(r"C:\Program Files\Common Files\VST3")]
    } else if cfg!(target_os = "macos") {
        vec![PathBuf::from("/Library/Audio/Plug-Ins/VST3")]
    } else {
        let mut v = vec![
            PathBuf::from("/usr/lib/vst3"),
            PathBuf::from("/usr/local/lib/vst3"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            v.insert(0, Path::new(&home).join(".vst3"));
        }
        v
    }
}

/// Every `.vst3` under the folders (not inside another `.vst3`), sorted.
pub fn find(folders: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("vst3"))
            {
                out.push(p);
            } else if depth < 4 && p.is_dir() {
                walk(&p, out, depth + 1);
            }
        }
    }
    let mut out = Vec::new();
    for f in folders {
        walk(f, &mut out, 0);
    }
    out.sort();
    out
}

/// The library inside a `.vst3` for this machine.
pub fn binary_of(path: &Path) -> PathBuf {
    if path.is_file() {
        return path.to_path_buf(); // Windows' single-file form
    }
    let stem = path.file_stem().unwrap_or_default();
    let (arch, ext) = if cfg!(windows) {
        ("x86_64-win", "vst3")
    } else if cfg!(target_os = "macos") {
        ("MacOS", "")
    } else {
        ("x86_64-linux", "so")
    };
    let mut p = path.join("Contents").join(arch).join(stem);
    if !ext.is_empty() {
        p.set_extension(ext);
    }
    p
}

/// An open `.vst3`. Plug-ins made from it keep it open.
pub struct Module {
    // Always Some until dropped: the factory must go before the library holding its code.
    factory: Option<ComPtr<IPluginFactory>>,
    lib: Option<libloading::Library>,
    pub path: PathBuf,
}

// SAFETY: a VST3 factory may be used from any thread the host makes plug-ins on.
unsafe impl Send for Module {}
unsafe impl Sync for Module {}

impl Module {
    pub fn load(path: &Path) -> Result<Arc<Module>, Error> {
        let bin = binary_of(path);
        // SAFETY: loading a plug-in runs its code; that is what hosting is.
        let lib = unsafe { libloading::Library::new(&bin) }
            .map_err(|e| Error(format!("{}: {e}", bin.display())))?;
        unsafe {
            if cfg!(windows) {
                if let Ok(init) = lib.get::<unsafe extern "system" fn() -> bool>(b"InitDll") {
                    init();
                }
            } else if let Ok(entry) =
                lib.get::<unsafe extern "system" fn(*mut c_void) -> bool>(b"ModuleEntry")
            {
                if !entry(std::ptr::null_mut()) {
                    return err(format!("{}: ModuleEntry failed", path.display()));
                }
            }
            let get = lib
                .get::<unsafe extern "system" fn() -> *mut IPluginFactory>(b"GetPluginFactory")
                .map_err(|_| Error(format!("{}: not a VST3 plug-in", path.display())))?;
            let Some(factory) = ComPtr::from_raw(get()) else {
                return err(format!("{}: no plug-in factory", path.display()));
            };
            Ok(Arc::new(Module {
                factory: Some(factory),
                lib: Some(lib),
                path: path.to_path_buf(),
            }))
        }
    }

    fn factory(&self) -> &ComPtr<IPluginFactory> {
        self.factory
            .as_ref()
            .expect("the factory lives as long as the module")
    }

    /// The audio classes it holds: instruments and effects.
    pub fn classes(&self) -> Vec<ClassInfo> {
        let mut out = Vec::new();
        let factory = self.factory();
        unsafe {
            let f2 = factory.cast::<IPluginFactory2>();
            let mut vendor = String::new();
            let mut fi: PFactoryInfo = std::mem::zeroed();
            if factory.getFactoryInfo(&mut fi) == kResultOk {
                vendor = read_cstring(&fi.vendor);
            }
            for i in 0..factory.countClasses() {
                let mut info: PClassInfo = std::mem::zeroed();
                if factory.getClassInfo(i, &mut info) != kResultOk {
                    continue;
                }
                if read_cstring(&info.category) != "Audio Module Class" {
                    continue;
                }
                let mut c = ClassInfo {
                    cid: info.cid.map(|b| b as u8),
                    name: read_cstring(&info.name),
                    vendor: vendor.clone(),
                    categories: String::from("Fx"),
                };
                if let Some(f2) = &f2 {
                    let mut i2: PClassInfo2 = std::mem::zeroed();
                    if f2.getClassInfo2(i, &mut i2) == kResultOk {
                        c.categories = read_cstring(&i2.subCategories);
                        let v = read_cstring(&i2.vendor);
                        if !v.is_empty() {
                            c.vendor = v;
                        }
                    }
                }
                out.push(c);
            }
        }
        out
    }

    /// Makes a plug-in of class `cid`, ready to process up to `max_block` frames at a time,
    /// in real time (playing live).
    pub fn instantiate(
        self: &Arc<Self>,
        cid: &[u8; 16],
        max_block: usize,
    ) -> Result<(Vst3, Processor), Error> {
        self.instantiate_in(cid, max_block, Mode::Realtime)
    }

    /// As [`Module::instantiate`], in `mode`: [`Mode::Offline`] for an export, so plug-ins
    /// that render better given the time (oversampling, finer reverbs, samplers that stream
    /// from disk) do.
    pub fn instantiate_in(
        self: &Arc<Self>,
        cid: &[u8; 16],
        max_block: usize,
        mode: Mode,
    ) -> Result<(Vst3, Processor), Error> {
        unsafe { make(self, cid, max_block, mode, None) }
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // The factory goes before the library that holds its code.
        self.factory = None;
        unsafe {
            if let Some(lib) = self.lib.take() {
                if cfg!(windows) {
                    if let Ok(exit) = lib.get::<unsafe extern "system" fn() -> bool>(b"ExitDll") {
                        exit();
                    }
                } else if let Ok(exit) =
                    lib.get::<unsafe extern "system" fn() -> bool>(b"ModuleExit")
                {
                    exit();
                }
                drop(lib);
            }
        }
    }
}

/// How a plug-in is run: as the song plays, or rendered as fast as it goes (an export).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Realtime,
    Offline,
}

impl Mode {
    /// VST3's process mode.
    fn vst3(self) -> i32 {
        match self {
            Mode::Realtime => ProcessModes_::kRealtime as i32,
            Mode::Offline => ProcessModes_::kOffline as i32,
        }
    }
}

/// The plug-in itself, shared by its two halves; torn down when both are gone.
struct Core {
    component: ComPtr<IComponent>,
    controller: Option<ComPtr<IEditController>>,
    /// Whether the controller is a separate object (initialised and connected by the host).
    separate: bool,
    _host: ComWrapper<HostApp>,
    handler: ComWrapper<Handler>,
    _module: Arc<Module>,
    /// The delay it reports adding, frames: read when it switches on and again when it says
    /// the delay changed ([`Vst3::refresh_latency`]); the audio half reads it.
    latency: std::sync::atomic::AtomicU32,
    /// The audio half processed a block at a tempo other than the last one's: a plug-in whose
    /// delay follows the tempo (a tempo-synced look-ahead) may have a new latency without
    /// saying so, so [`Vst3::refresh_latency`] reads it again.
    tempo_moved: std::sync::atomic::AtomicBool,
    /// Parameter changes the audio half made itself (outputParameterChanges), for the control
    /// side: the audio half pushes without waiting, the UI thread drains ([`Vst3::take_edits`]).
    output: std::sync::Mutex<rtrb::Consumer<(ParamID, ParamValue)>>,
    /// The parameters only the plug-in sets (meters and the like): never recorded.
    read_only: std::sync::OnceLock<std::collections::HashSet<u32>>,
    /// Its ARA document controller, when it is bound to one.
    ara: std::sync::OnceLock<ara::Link>,
    /// Its sidechain input and extra outputs (W1), read when it was made.
    buses: std::sync::OnceLock<Buses>,
}

// SAFETY: VST3 lets the host call a plug-in's control methods from its UI thread and `process`
// from its audio thread; the engine keeps the two apart.
unsafe impl Send for Core {}
unsafe impl Sync for Core {}

impl Drop for Core {
    fn drop(&mut self) {
        if let Some(l) = self.ara.get() {
            l.doc.unregister(l.id);
        }
        unsafe {
            self.component.setActive(0);
            if let Some(ctl) = &self.controller {
                if self.separate {
                    if let (Some(a), Some(b)) = (
                        self.component.cast::<IConnectionPoint>(),
                        ctl.cast::<IConnectionPoint>(),
                    ) {
                        a.disconnect(b.as_ptr());
                        b.disconnect(a.as_ptr());
                    }
                    ctl.setComponentHandler(std::ptr::null_mut());
                    ctl.terminate();
                }
            }
            self.component.terminate();
        }
    }
}

/// One of a plug-in's parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub id: u32,
    pub name: String,
    pub units: String,
    /// 0 for continuous, else the number of steps.
    pub steps: i32,
    pub default: f64,
    pub value: f64,
}

/// A plug-in's audio buses past its main ones, as the host uses them (W1): its sidechain input
/// (the first aux input bus, which [`Plugin::set_key`] feeds) and its extra outputs (each aux
/// output bus, which [`Plugin::extra_out`] gives, in order).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Buses {
    /// The sidechain input's name, if it has one.
    pub key: Option<String>,
    pub outs: Vec<OutBus>,
}

/// One extra output: its name, channels (1 or 2 are heard; a wider one's first two), and its
/// first channel's number among all the plug-in's outputs (3 for outs 3-4).
#[derive(Debug, Clone, PartialEq)]
pub struct OutBus {
    pub name: String,
    pub channels: u32,
    pub first: u32,
}

impl OutBus {
    /// How the page names it: "3-4", or "5" for a mono one.
    pub fn label(&self) -> String {
        match self.channels {
            0 | 1 => format!("{}", self.first),
            _ => format!("{}-{}", self.first, self.first + 1),
        }
    }
}

/// The control half of a plug-in: parameters and state. Keep it on the UI thread.
pub struct Vst3 {
    core: Arc<Core>,
    pub info: ClassInfo,
}

impl Vst3 {
    /// Its sidechain input and extra outputs (W1).
    pub fn buses(&self) -> Buses {
        self.core.buses.get().cloned().unwrap_or_default()
    }

    pub fn params(&self) -> Vec<Param> {
        let Some(ctl) = &self.core.controller else {
            return Vec::new();
        };
        let mut out = Vec::new();
        unsafe {
            for i in 0..ctl.getParameterCount() {
                let mut p: ParameterInfo = std::mem::zeroed();
                if ctl.getParameterInfo(i, &mut p) == kResultOk {
                    out.push(Param {
                        id: p.id,
                        name: read_wstring(&p.title),
                        units: read_wstring(&p.units),
                        steps: p.stepCount,
                        default: p.defaultNormalizedValue,
                        value: ctl.getParamNormalized(p.id),
                    });
                }
            }
        }
        out
    }

    /// How the plug-in shows a parameter's value (`0.5` → `-6.0 dB`).
    pub fn param_text(&self, id: u32, value: f64) -> String {
        let Some(ctl) = &self.core.controller else {
            return format!("{value:.2}");
        };
        let mut s: String128 = [0; 128];
        unsafe {
            if ctl.getParamStringByValue(id, value, &mut s) == kResultOk {
                return read_wstring(&s);
            }
        }
        format!("{value:.2}")
    }

    /// Sets a parameter (0..1): the editor shows it and the sound has it from the next block.
    pub fn set_param(&self, id: u32, value: f64) {
        let value = value.clamp(0.0, 1.0);
        unsafe {
            if let Some(ctl) = &self.core.controller {
                ctl.setParamNormalized(id, value);
            }
        }
        self.core.handler.to_audio(id, value);
    }

    /// Shows a value in the plug-in's own window (setParamNormalized) without sending it to
    /// the audio half: automation is already playing it there. UI thread only.
    pub fn show_param(&self, id: u32, value: f64) {
        if let Some(ctl) = &self.core.controller {
            unsafe {
                ctl.setParamNormalized(id, value.clamp(0.0, 1.0));
            }
        }
    }

    /// What the plug-in changed itself since the last call, oldest first: its editor's
    /// gestures (beginEdit, performEdit, endEdit), then the moves its audio half reported
    /// (outputParameterChanges), which are also passed on to its controller, as VST3 asks of
    /// a host. Read-only parameters (meters) are passed on but not returned. UI thread only.
    pub fn take_edits(&self) -> Vec<Edit> {
        let mut out = self.core.handler.take();
        let mut moved: Vec<(u32, f64)> = Vec::new();
        if let Ok(mut rx) = self.core.output.lock() {
            while let Ok((id, v)) = rx.pop() {
                match moved.iter_mut().find(|m| m.0 == id) {
                    Some(m) => m.1 = v,
                    None => moved.push((id, v)),
                }
            }
        }
        if moved.is_empty() {
            return out;
        }
        let read_only = self.core.read_only.get_or_init(|| self.read_only_params());
        for (id, value) in moved {
            self.show_param(id, value);
            if !read_only.contains(&id) {
                out.push(Edit {
                    id,
                    value,
                    gesture: Gesture::Move,
                });
            }
        }
        out
    }

    fn read_only_params(&self) -> std::collections::HashSet<u32> {
        let mut out = std::collections::HashSet::new();
        let Some(ctl) = &self.core.controller else {
            return out;
        };
        unsafe {
            for i in 0..ctl.getParameterCount() {
                let mut p: ParameterInfo = std::mem::zeroed();
                if ctl.getParameterInfo(i, &mut p) == kResultOk
                    && p.flags & ParameterInfo_::ParameterFlags_::kIsReadOnly as i32 != 0
                {
                    out.insert(p.id);
                }
            }
        }
        out
    }

    /// If the plug-in said its latency changed since the last call (restartComponent with
    /// kLatencyChanged), or it has played at a new tempo since and its latency is not what it
    /// was (a delay that follows the tempo, which plug-ins often don't announce), reads it
    /// again and returns it; then tell the engine ([`ripple_engine::Command::LatencyChanged`]),
    /// which lines up delay compensation again, crossfaded, within the next block. Call it on
    /// the UI thread now and then (every frame is cheap: two atomic swaps, and one call into
    /// the plug-in only after a tempo change).
    pub fn refresh_latency(&self) -> Option<u32> {
        use std::sync::atomic::Ordering;
        let told = self
            .core
            .handler
            .latency_changed
            .swap(false, Ordering::AcqRel);
        let moved = self.core.tempo_moved.swap(false, Ordering::AcqRel);
        if !told && !moved {
            return None;
        }
        let processor = self.core.component.cast::<IAudioProcessor>()?;
        let latency = unsafe { processor.getLatencySamples() };
        let was = self.core.latency.swap(latency, Ordering::Relaxed);
        (told || latency != was).then_some(latency)
    }

    /// The delay it adds, frames, as last read (the plug-in card shows it).
    pub fn latency(&self) -> u32 {
        self.core.latency.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Everything the plug-in needs to come back as it is, for the song file.
    pub fn state(&self) -> Vec<u8> {
        let mut out = b"RV3S".to_vec();
        let mut part = |save: &dyn Fn(*mut IBStream) -> tresult| {
            let stream = ComWrapper::new(Stream::new(Vec::new()));
            let ptr = stream.to_com_ptr::<IBStream>().expect("IBStream");
            let ok = save(ptr.as_ptr()) == kResultOk;
            let bytes = if ok {
                stream.data.borrow().clone()
            } else {
                Vec::new()
            };
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(&bytes);
        };
        unsafe {
            part(&|s| self.core.component.getState(s));
            match &self.core.controller {
                Some(ctl) if self.core.separate => part(&|s| ctl.getState(s)),
                _ => part(&|_| kResultFalse),
            }
        }
        out
    }

    /// Brings back a state from [`Vst3::state`].
    pub fn set_state(&self, bytes: &[u8]) -> Result<(), Error> {
        let (component, controller) =
            split_state(bytes).ok_or(Error("not a plug-in state".into()))?;
        let stream = |b: &[u8]| {
            let s = ComWrapper::new(Stream::new(b.to_vec()));
            s.to_com_ptr::<IBStream>().expect("IBStream")
        };
        unsafe {
            if !component.is_empty() {
                if self.core.component.setState(stream(component).as_ptr()) != kResultOk {
                    return err("the plug-in refused its state");
                }
                if let Some(ctl) = &self.core.controller {
                    ctl.setComponentState(stream(component).as_ptr());
                }
            }
            if let (Some(ctl), false) = (&self.core.controller, controller.is_empty()) {
                ctl.setState(stream(controller).as_ptr());
            }
        }
        Ok(())
    }
}

/// A plug-in's own window, open inside a host window. Closing it is dropping it.
pub struct Editor {
    view: ComPtr<IPlugView>,
    _frame: ComWrapper<host::Frame>,
    _core: Arc<Core>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            self.view.setFrame(std::ptr::null_mut());
            self.view.removed();
        }
    }
}

impl Editor {
    /// Whether the person may resize it.
    pub fn resizable(&self) -> bool {
        unsafe { self.view.canResize() == kResultTrue }
    }

    /// Tells the plug-in its window is now about `width` × `height` (physical pixels); returns
    /// the size it settled on.
    pub fn resized(&self, width: i32, height: i32) -> (i32, i32) {
        let mut r = ViewRect {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        unsafe {
            self.view.checkSizeConstraint(&mut r);
            self.view.onSize(&mut r);
        }
        (r.right - r.left, r.bottom - r.top)
    }
}

impl Vst3 {
    /// Whether the plug-in has its own window.
    pub fn has_editor(&self) -> bool {
        let Some(ctl) = &self.core.controller else {
            return false;
        };
        unsafe {
            match ComPtr::from_raw(ctl.createView(ViewType::kEditor)) {
                Some(v) => v.isPlatformTypeSupported(platform()) == kResultTrue,
                None => false,
            }
        }
    }

    /// Opens the plug-in's window inside `parent` (a Windows HWND) and gives its size in
    /// physical pixels. `on_resize` hears the plug-in ask for a new size.
    ///
    /// # Safety
    /// `parent` must be a live window of the platform's kind, on the thread that calls this.
    pub unsafe fn open_editor(
        &self,
        parent: *mut c_void,
        on_resize: Box<dyn Fn(i32, i32)>,
    ) -> Result<(Editor, (i32, i32)), Error> {
        // An ARA plug-in's window shows its track's clips.
        self.ara_select();
        let ctl = self
            .core
            .controller
            .as_ref()
            .ok_or(Error("this plug-in has no window".into()))?;
        let view = ComPtr::from_raw(ctl.createView(ViewType::kEditor))
            .ok_or(Error("this plug-in has no window".into()))?;
        if view.isPlatformTypeSupported(platform()) != kResultTrue {
            return err("this plug-in's window doesn't work here");
        }
        let frame = ComWrapper::new(host::Frame { on_resize });
        view.setFrame(frame.to_com_ptr::<IPlugFrame>().expect("frame").as_ptr());
        if view.attached(parent, platform()) != kResultOk {
            return err("the plug-in's window would not open");
        }
        let mut r = ViewRect {
            left: 0,
            top: 0,
            right: 400,
            bottom: 300,
        };
        view.getSize(&mut r);
        let size = ((r.right - r.left).max(100), (r.bottom - r.top).max(60));
        Ok((
            Editor {
                view,
                _frame: frame,
                _core: self.core.clone(),
            },
            size,
        ))
    }
}

fn platform() -> FIDString {
    if cfg!(windows) {
        kPlatformTypeHWND
    } else if cfg!(target_os = "macos") {
        kPlatformTypeNSView
    } else {
        kPlatformTypeX11EmbedWindowID
    }
}

/// The component and controller parts of a saved state.
pub fn split_state(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = bytes.strip_prefix(b"RV3S")?;
    let take = |b: &[u8]| -> Option<(usize, usize)> {
        let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
        (b.len() >= 4 + n).then_some((4, 4 + n))
    };
    let (a0, a1) = take(rest)?;
    let comp = &rest[a0..a1];
    let rest = &rest[a1..];
    let (b0, b1) = take(rest)?;
    Some((comp, &rest[b0..b1]))
}

/// One bus's channel buffers, and the pointers to them a plug-in reads.
struct Bus {
    data: Vec<Vec<f32>>,
    ptrs: Vec<*mut f32>,
}

impl Bus {
    fn new(channels: usize, frames: usize) -> Self {
        let mut data: Vec<Vec<f32>> = (0..channels).map(|_| vec![0.0; frames]).collect();
        let ptrs = data.iter_mut().map(|c| c.as_mut_ptr()).collect();
        Self { data, ptrs }
    }
}

/// The audio half of a plug-in, for the engine (`Command::SetPlugin`). With the engine's
/// workers (`Config::workers`) a block's `process` may run on any audio thread, but always on
/// one at a time: the plug-in belongs to one track, and a track renders on one thread per block
/// (`&mut self`), which is all VST3 asks of a host.
pub struct Processor {
    // Keeps the plug-in alive while the engine holds this half.
    _core: Arc<Core>,
    processor: ComPtr<IAudioProcessor>,
    max_block: usize,
    inputs: Vec<Bus>,
    outputs: Vec<Bus>,
    in_bufs: Vec<AudioBusBuffers>,
    out_bufs: Vec<AudioBusBuffers>,
    events: ComWrapper<Events>,
    changes: ComWrapper<Changes>,
    edits: rtrb::Consumer<(ParamID, ParamValue)>,
    /// Where the plug-in writes the changes it makes itself (outputParameterChanges), and the
    /// queue they go to the control side on.
    out_changes: ComWrapper<Changes>,
    out_tx: rtrb::Producer<(ParamID, ParamValue)>,
    context: ProcessContext,
    /// Notes the plug-in may still be holding, so `release_all` can let them go.
    /// Per pitch, the channels (bit `channel`: 0 none, else an MPE channel plus one) holding it.
    held: [u32; 128],
    /// The parameter each MIDI controller moves, as the plug-in says (IMidiMapping): CCs 0..127,
    /// then channel pressure, then pitch bend ([`MIDI_MAP`]); `NONE` where it takes none.
    midi_map: [u32; MIDI_MAP],
    release: bool,
    /// VST3's process mode, as it was set up.
    mode: i32,
    /// An ARA playback renderer: kept out of `process` while its regions change, and its
    /// input (which ARA renderers ignore) added to what it renders, so a track's Session
    /// clips and live input still pass through it.
    ara: Option<(Arc<ara::Gate>, [Vec<f32>; 2])>,
    /// The tempo of the last block processed ([`Core::tempo_moved`]).
    bpm: f64,
    /// W1: its sidechain input's bus (in `inputs`), the key for the next block (set by
    /// [`Plugin::set_key`]) and whether it was set, and whether the bus holds an old key.
    key_bus: Option<usize>,
    key: [Vec<f32>; 2],
    keyed: bool,
    key_stale: bool,
    /// W1: the extra outputs' buses (in `outputs`), and the frames the last piece made.
    extra: Vec<usize>,
    made: usize,
}

// SAFETY: the processor is used by one thread at a time (made and dropped on the control side,
// processing on the audio side), as VST3 expects.
unsafe impl Send for Processor {}

impl Drop for Processor {
    fn drop(&mut self) {
        unsafe {
            self.processor.setProcessing(0);
        }
    }
}

impl Plugin for Processor {
    fn process(
        &mut self,
        transport: &Transport,
        events: &[NoteEvent],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let n = left.len().min(right.len());
        // An ARA renderer whose regions are changing sits this block out (its input plays).
        let gate = self.ara.as_ref().map(|a| a.0.clone());
        if gate.as_ref().is_some_and(|g| !g.enter()) {
            return;
        }
        self.process_open(transport, events, &mut left[..n], &mut right[..n]);
        if let Some(g) = gate {
            g.leave();
        }
    }

    fn set_param(&mut self, id: u32, value: f64) {
        self.changes.set(id, value.clamp(0.0, 1.0));
    }

    fn set_param_at(&mut self, id: u32, offset: u32, value: f64) {
        let at = offset.min(i32::MAX as u32) as i32;
        self.changes.set_at(id, at, value.clamp(0.0, 1.0));
    }

    fn release_all(&mut self) {
        self.release = true;
    }

    fn latency(&self) -> u32 {
        self._core
            .latency
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    fn set_key(&mut self, key: Option<(&[f32], &[f32])>) {
        if self.key_bus.is_none() {
            return;
        }
        self.keyed = key.is_some();
        if let Some((l, r)) = key {
            let n = l.len().min(r.len()).min(self.max_block);
            self.key[0][..n].copy_from_slice(&l[..n]);
            self.key[1][..n].copy_from_slice(&r[..n]);
            self.key[0][n..].fill(0.0);
            self.key[1][n..].fill(0.0);
        }
    }

    fn extra_outs(&self) -> usize {
        self.extra.len()
    }

    fn extra_out(&self, k: usize, n: usize) -> Option<(&[f32], &[f32])> {
        let bus = self.outputs.get(*self.extra.get(k)?)?;
        let n = n.min(self.made);
        match bus.data.len() {
            0 => None,
            1 => Some((&bus.data[0][..n], &bus.data[0][..n])),
            _ => Some((&bus.data[0][..n], &bus.data[1][..n])),
        }
    }
}

impl Processor {
    fn process_open(
        &mut self,
        transport: &Transport,
        events: &[NoteEvent],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let n = left.len();
        // Controllers move the parameters the plug-in maps them to, on their frames (VST3 has
        // no MIDI CC events going in: hosts turn them into parameter changes).
        for e in events.iter().filter(|e| !e.is_note()) {
            if let Some((id, value)) = midi_param(&self.midi_map, e) {
                self.changes
                    .set_at(id, e.at.min(i32::MAX as u32) as i32, value);
            }
        }
        // The editor's own edits land at the block's start, after (so over) automation.
        while let Ok((id, v)) = self.edits.pop() {
            self.changes.set(id, v);
        }
        let mut done = 0;
        let mut first = true;
        while done < n {
            let len = (n - done).min(self.max_block);
            let (from, to) = (done, done + len);
            // Notes for this piece, moved to its start.
            self.events.clear();
            if first && self.release {
                self.release = false;
                for pitch in 0..128u8 {
                    let mut chans = std::mem::take(&mut self.held[pitch as usize]);
                    while chans != 0 {
                        let ch = chans.trailing_zeros() as u8;
                        chans &= chans - 1;
                        self.events.push(note_event(0, false, pitch, 0.0, ch));
                    }
                }
            }
            for e in events
                .iter()
                .filter(|e| e.is_note() || ripple_engine::mpe::per_note(e.kind))
                .filter(|e| (e.at as usize) >= from && (e.at as usize) < to)
            {
                if !e.is_note() {
                    // A note's own expression (MPE): VST3 note expression, to the note
                    // whose id is its (channel, pitch) ([`note_id`]).
                    self.events.push(expression_event(
                        (e.at as usize - from) as i32,
                        e.kind,
                        e.pitch,
                        e.velocity,
                        e.channel,
                    ));
                    continue;
                }
                if let Some(h) = self.held.get_mut(e.pitch as usize) {
                    let bit = 1u32 << (e.channel & 31);
                    if e.on {
                        *h |= bit;
                    } else {
                        *h &= !bit;
                    }
                }
                self.events.push(note_event(
                    (e.at as usize - from) as i32,
                    e.on,
                    e.pitch,
                    e.velocity,
                    e.channel,
                ));
            }
            first = false;
            let t = Transport {
                position: transport.position + from as u64,
                ..*transport
            };
            // This piece's parameter points (automation's, at their frames).
            self.changes.window(from, len);
            self.feed_key(from, len);
            self.run(&t, &mut left[from..to], &mut right[from..to]);
            self.made = len;
            done = to;
        }
        self.changes.clear();
        self.keyed = false;
    }
}

/// MIDI controllers a plug-in can map to parameters: CCs 0..127, channel pressure (128) and
/// pitch bend (129), VST3's controller numbers.
pub const MIDI_MAP: usize = 130;
const NONE: u32 = u32::MAX;

/// Where controller `number` (0..[`MIDI_MAP`]) sits in a map, for an event's kind.
fn midi_index(kind: EventKind, number: u8) -> Option<usize> {
    match kind {
        EventKind::Cc if number < 128 => Some(number as usize),
        EventKind::Pressure => Some(ControllerNumbers_::kAfterTouch as usize),
        EventKind::Bend => Some(ControllerNumbers_::kPitchBend as usize),
        _ => None,
    }
}

/// The parameter a controller event moves and its normalised value, if the plug-in maps it.
fn midi_param(map: &[u32; MIDI_MAP], e: &NoteEvent) -> Option<(u32, f64)> {
    let id = map[midi_index(e.kind, e.pitch)?];
    if id == NONE {
        return None;
    }
    let value = match e.kind {
        EventKind::Bend => (e.velocity as f64 + 1.0) * 0.5,
        _ => e.velocity as f64,
    };
    Some((id, value.clamp(0.0, 1.0)))
}

/// MIDI's channels: IMidiMapping is asked about each.
const CHANNELS: i16 = 16;

/// Asks the controller which parameter each MIDI controller moves (IMidiMapping), on the
/// first event bus, on all 16 channels: the engine's controller events don't carry their
/// channel, so a controller moves what channel 1 maps it to, or else what the first channel
/// that maps it does ([`fold_channels`]).
unsafe fn midi_map_of(controller: Option<&ComPtr<IEditController>>) -> [u32; MIDI_MAP] {
    let Some(mapping) = controller.and_then(|c| c.cast::<IMidiMapping>()) else {
        return [NONE; MIDI_MAP];
    };
    fold_channels(|channel, n| {
        let mut id: ParamID = 0;
        (mapping.getMidiControllerAssignment(0, channel, n as CtrlNumber, &mut id) == kResultOk)
            .then_some(id)
    })
}

/// One map from a per-channel question (`ask(channel, controller)`): for each controller, the
/// lowest channel's answer.
fn fold_channels(mut ask: impl FnMut(i16, usize) -> Option<u32>) -> [u32; MIDI_MAP] {
    let mut map = [NONE; MIDI_MAP];
    for (n, slot) in map.iter_mut().enumerate() {
        if let Some(id) = (0..CHANNELS).find_map(|ch| ask(ch, n)) {
            *slot = id;
        }
    }
    map
}

/// A note's VST3 id: its pitch, and its MPE channel (plus one; 0: none) above it, so two
/// fingers on one pitch are two notes, each with its own expression (M21 referee bug 3).
pub fn note_id(pitch: u8, channel: u8) -> i32 {
    pitch as i32 | (channel as i32) << 7
}

fn note_event(at: i32, on: bool, pitch: u8, velocity: f32, channel: u8) -> Event {
    // SAFETY: Event is plain data.
    let mut e: Event = unsafe { std::mem::zeroed() };
    e.sampleOffset = at;
    if on {
        e.r#type = Event_::EventTypes_::kNoteOnEvent as u16;
        e.__field0.noteOn = NoteOnEvent {
            channel: 0,
            pitch: pitch as i16,
            tuning: 0.0,
            velocity,
            length: 0,
            // The note's id, so its note expression can find it.
            noteId: note_id(pitch, channel),
        };
    } else {
        e.r#type = Event_::EventTypes_::kNoteOffEvent as u16;
        e.__field0.noteOff = NoteOffEvent {
            channel: 0,
            pitch: pitch as i16,
            velocity,
            noteId: note_id(pitch, channel),
            tuning: 0.0,
        };
    }
    e
}

/// A note's own expression as a VST3 event: its bend as tuning, its slide as brightness
/// (MPE's timbre), its pressure as polyphonic pressure; to the note's id ([`note_id`]).
fn expression_event(at: i32, kind: EventKind, pitch: u8, value: f32, channel: u8) -> Event {
    // SAFETY: Event is plain data.
    let mut e: Event = unsafe { std::mem::zeroed() };
    e.sampleOffset = at;
    let v = ripple_engine::mpe::vst3_value(kind, value);
    if kind == EventKind::NotePressure {
        e.r#type = Event_::EventTypes_::kPolyPressureEvent as u16;
        e.__field0.polyPressure = PolyPressureEvent {
            channel: 0,
            pitch: pitch as i16,
            pressure: v as f32,
            noteId: note_id(pitch, channel),
        };
    } else {
        e.r#type = Event_::EventTypes_::kNoteExpressionValueEvent as u16;
        e.__field0.noteExpressionValue = NoteExpressionValueEvent {
            typeId: if kind == EventKind::NoteBend {
                NoteExpressionTypeIDs_::kTuningTypeID
            } else {
                NoteExpressionTypeIDs_::kBrightnessTypeID
            },
            noteId: note_id(pitch, channel),
            value: v,
        };
    }
    e
}

impl Processor {
    /// Its sidechain input for the piece at `from`, `len` frames: the key (or silence, written
    /// once after a key stops).
    fn feed_key(&mut self, from: usize, len: usize) {
        let Some(bus) = self.key_bus.and_then(|b| self.inputs.get_mut(b)) else {
            return;
        };
        if self.keyed {
            let from = from.min(self.max_block);
            let len = len.min(self.max_block - from);
            let [kl, kr] = &self.key;
            match bus.data.len() {
                0 => {}
                1 => {
                    for (o, (l, r)) in bus.data[0][..len]
                        .iter_mut()
                        .zip(kl[from..].iter().zip(&kr[from..]))
                    {
                        *o = 0.5 * (l + r);
                    }
                }
                _ => {
                    bus.data[0][..len].copy_from_slice(&kl[from..from + len]);
                    bus.data[1][..len].copy_from_slice(&kr[from..from + len]);
                }
            }
            self.key_stale = true;
        } else if self.key_stale {
            for c in bus.data.iter_mut() {
                c.fill(0.0);
            }
            self.key_stale = false;
        }
    }

    fn run(&mut self, t: &Transport, left: &mut [f32], right: &mut [f32]) {
        let n = left.len();
        if let Some((_, dry)) = &mut self.ara {
            dry[0][..n].copy_from_slice(left);
            dry[1][..n].copy_from_slice(right);
        }
        if let Some(main) = self.inputs.first_mut() {
            match main.data.len() {
                0 => {}
                1 => {
                    for (o, (l, r)) in main.data[0][..n]
                        .iter_mut()
                        .zip(left.iter().zip(right.iter()))
                    {
                        *o = 0.5 * (l + r);
                    }
                }
                _ => {
                    main.data[0][..n].copy_from_slice(left);
                    main.data[1][..n].copy_from_slice(right);
                }
            }
        }
        let c = &mut self.context;
        c.state = ProcessContext_::StatesAndFlags_::kTempoValid as u32
            | ProcessContext_::StatesAndFlags_::kTimeSigValid as u32
            | ProcessContext_::StatesAndFlags_::kProjectTimeMusicValid as u32
            | ProcessContext_::StatesAndFlags_::kBarPositionValid as u32
            | if t.playing {
                ProcessContext_::StatesAndFlags_::kPlaying as u32
            } else {
                0
            };
        c.sampleRate = SAMPLE_RATE as f64;
        c.projectTimeSamples = t.position as i64;
        c.projectTimeMusic = t.quarters();
        c.barPositionMusic = t.bar_start();
        c.tempo = t.bpm;
        c.timeSigNumerator = t.beats as i32;
        c.timeSigDenominator = t.unit as i32;
        let events = self
            .events
            .as_com_ref::<IEventList>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr());
        let changes = if self.changes.is_empty() {
            std::ptr::null_mut()
        } else {
            self.changes
                .as_com_ref::<IParameterChanges>()
                .map_or(std::ptr::null_mut(), |r| r.as_ptr())
        };
        self.out_changes.clear();
        let out_changes = self
            .out_changes
            .as_com_ref::<IParameterChanges>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr());
        let mut data = ProcessData {
            processMode: self.mode,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: n as i32,
            numInputs: self.in_bufs.len() as i32,
            numOutputs: self.out_bufs.len() as i32,
            inputs: self.in_bufs.as_mut_ptr(),
            outputs: self.out_bufs.as_mut_ptr(),
            inputParameterChanges: changes,
            outputParameterChanges: out_changes,
            inputEvents: events,
            outputEvents: std::ptr::null_mut(),
            processContext: &mut self.context,
        };
        let ok = unsafe { self.processor.process(&mut data) } == kResultOk;
        // A new tempo: once the plug-in has played a block at it, its latency may have moved
        // with it. Flagged after the block, so the control side reads the latency it set there.
        if t.bpm != self.bpm {
            self.bpm = t.bpm;
            self._core
                .tempo_moved
                .store(true, std::sync::atomic::Ordering::Release);
        }
        // What the plug-in changed itself goes to the control side (dropped if it is full).
        let tx = &mut self.out_tx;
        self.out_changes.each_last(|id, v| {
            let _ = tx.push((id, v));
        });
        let Some(out) = self.outputs.first() else {
            return;
        };
        if !ok {
            return; // leave the audio as it came
        }
        match out.data.len() {
            0 => {}
            1 => {
                left.copy_from_slice(&out.data[0][..n]);
                right.copy_from_slice(&out.data[0][..n]);
            }
            _ => {
                left.copy_from_slice(&out.data[0][..n]);
                right.copy_from_slice(&out.data[1][..n]);
            }
        }
        if let Some((_, dry)) = &self.ara {
            for (o, d) in left.iter_mut().zip(&dry[0][..n]) {
                *o += d;
            }
            for (o, d) in right.iter_mut().zip(&dry[1][..n]) {
                *o += d;
            }
        }
    }
}

unsafe fn make(
    module: &Arc<Module>,
    cid: &[u8; 16],
    max_block: usize,
    mode: Mode,
    doc: Option<&ara::Document>,
) -> Result<(Vst3, Processor), Error> {
    let factory = module.factory();
    let info = module
        .classes()
        .into_iter()
        .find(|c| &c.cid == cid)
        .ok_or(Error("no such plug-in in this module".into()))?;
    let tuid: TUID = cid.map(|b| b as std::ffi::c_char);
    let mut obj: *mut c_void = std::ptr::null_mut();
    if factory.createInstance(
        tuid.as_ptr(),
        IComponent::IID.as_ptr() as FIDString,
        &mut obj,
    ) != kResultOk
    {
        return err(format!("{}: could not be made", info.name));
    }
    let component = ComPtr::from_raw(obj as *mut IComponent).ok_or(Error("no component".into()))?;
    let host = ComWrapper::new(HostApp);
    let host_ptr = host.to_com_ptr::<FUnknown>().expect("FUnknown");
    if component.initialize(host_ptr.as_ptr()) != kResultOk {
        return err(format!("{}: did not start", info.name));
    }
    // ARA: bound before anything else is asked of it (state, activation, its window).
    let ara_ext = match doc {
        Some(d) => Some(ara::bind(&component, d).ok_or(Error(format!(
            "{}: would not join the ARA document",
            info.name
        )))?),
        None => None,
    };
    // The controller: the component itself, or a separate object the host makes and connects.
    let mut separate = false;
    let controller = match component.cast::<IEditController>() {
        Some(c) => Some(c),
        None => {
            let mut ccid: TUID = [0; 16];
            let mut obj: *mut c_void = std::ptr::null_mut();
            if component.getControllerClassId(&mut ccid) == kResultOk
                && factory.createInstance(
                    ccid.as_ptr(),
                    IEditController::IID.as_ptr() as FIDString,
                    &mut obj,
                ) == kResultOk
            {
                let c = ComPtr::from_raw(obj as *mut IEditController);
                if let Some(c) = &c {
                    c.initialize(host_ptr.as_ptr());
                    separate = true;
                    if let (Some(a), Some(b)) = (
                        component.cast::<IConnectionPoint>(),
                        c.cast::<IConnectionPoint>(),
                    ) {
                        a.connect(b.as_ptr());
                        b.connect(a.as_ptr());
                    }
                }
                c
            } else {
                None
            }
        }
    };
    let (tx, rx) = rtrb::RingBuffer::new(1024);
    let handler = ComWrapper::new(Handler {
        edits: std::sync::Mutex::new(tx),
        latency_changed: Default::default(),
        gestures: Default::default(),
    });
    let (out_tx, out_rx) = rtrb::RingBuffer::new(1024);
    if let Some(ctl) = &controller {
        // The controller learns the component's starting state.
        let stream = ComWrapper::new(Stream::new(Vec::new()));
        let sp = stream.to_com_ptr::<IBStream>().expect("IBStream");
        if component.getState(sp.as_ptr()) == kResultOk {
            stream.pos.set(0);
            ctl.setComponentState(sp.as_ptr());
        }
        ctl.setComponentHandler(
            handler
                .to_com_ptr::<IComponentHandler>()
                .expect("handler")
                .as_ptr(),
        );
    }
    let core = Arc::new(Core {
        component,
        controller,
        separate,
        _host: host,
        handler,
        _module: module.clone(),
        latency: Default::default(),
        tempo_moved: Default::default(),
        output: std::sync::Mutex::new(out_rx),
        read_only: Default::default(),
        ara: Default::default(),
        buses: Default::default(),
    });
    let component = &core.component;
    let processor = component
        .cast::<IAudioProcessor>()
        .ok_or(Error(format!("{}: makes no audio", info.name)))?;

    // Stereo in and out where the plug-in agrees; every bus on (W1: the aux buses carry a
    // sidechain key in and extra outputs out; a plug-in's sidechain is silent until keyed).
    let audio = MediaTypes_::kAudio as MediaType;
    let ins = component
        .getBusCount(audio, BusDirections_::kInput as BusDirection)
        .max(0) as usize;
    let outs = component
        .getBusCount(audio, BusDirections_::kOutput as BusDirection)
        .max(0) as usize;
    let mut in_arr = vec![SpeakerArr::kStereo; ins];
    let mut out_arr = vec![SpeakerArr::kStereo; outs];
    processor.setBusArrangements(
        in_arr.as_mut_ptr(),
        ins as i32,
        out_arr.as_mut_ptr(),
        outs as i32,
    );
    for (dir, count) in [
        (BusDirections_::kInput, ins),
        (BusDirections_::kOutput, outs),
    ] {
        for i in 0..count {
            component.activateBus(audio, dir as BusDirection, i as i32, 1);
        }
    }
    let ev = MediaTypes_::kEvent as MediaType;
    if component.getBusCount(ev, BusDirections_::kInput as BusDirection) > 0 {
        component.activateBus(ev, BusDirections_::kInput as BusDirection, 0, 1);
    }
    let channels = |dir, i| {
        let mut b: BusInfo = std::mem::zeroed();
        if component.getBusInfo(audio, dir as BusDirection, i as i32, &mut b) == kResultOk {
            b.channelCount.clamp(0, 32) as usize
        } else {
            2
        }
    };
    let mut inputs: Vec<Bus> = (0..ins)
        .map(|i| Bus::new(channels(BusDirections_::kInput, i), max_block))
        .collect();
    let mut outputs: Vec<Bus> = (0..outs)
        .map(|i| Bus::new(channels(BusDirections_::kOutput, i), max_block))
        .collect();
    let buffers = |buses: &mut Vec<Bus>| -> Vec<AudioBusBuffers> {
        buses
            .iter_mut()
            .map(|b| AudioBusBuffers {
                numChannels: b.ptrs.len() as i32,
                silenceFlags: 0,
                __field0: AudioBusBuffers__type0 {
                    channelBuffers32: b.ptrs.as_mut_ptr(),
                },
            })
            .collect()
    };
    let in_bufs = buffers(&mut inputs);
    let out_bufs = buffers(&mut outputs);
    let (buses, key_bus, extra) = buses_of(component, ins, outs);
    let _ = core.buses.set(buses);

    let mut setup = ProcessSetup {
        processMode: mode.vst3(),
        symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
        maxSamplesPerBlock: max_block as i32,
        sampleRate: SAMPLE_RATE as f64,
    };
    if processor.canProcessSampleSize(SymbolicSampleSizes_::kSample32 as i32) != kResultOk {
        return err(format!("{}: needs 64-bit audio", info.name));
    }
    if processor.setupProcessing(&mut setup) != kResultOk {
        return err(format!("{}: refused 48 kHz", info.name));
    }
    if component.setActive(1) != kResultOk {
        return err(format!("{}: would not switch on", info.name));
    }
    processor.setProcessing(1);
    core.latency.store(
        processor.getLatencySamples(),
        std::sync::atomic::Ordering::Relaxed,
    );
    let gate = match (doc, ara_ext) {
        (Some(d), Some(ext)) => {
            let gate = Arc::new(ara::Gate::new());
            let _ = core
                .ara
                .set(ara::link(d, ext, &core.component, gate.clone()));
            Some((gate, [vec![0.0; max_block], vec![0.0; max_block]]))
        }
        _ => None,
    };
    let proc = Processor {
        _core: core.clone(),
        processor,
        max_block,
        inputs,
        outputs,
        in_bufs,
        out_bufs,
        events: ComWrapper::new(Events::new()),
        changes: ComWrapper::new(Changes::new()),
        edits: rx,
        out_changes: ComWrapper::new(Changes::new()),
        out_tx,
        context: std::mem::zeroed(),
        held: [0; 128],
        midi_map: midi_map_of(core.controller.as_ref()),
        release: false,
        mode: mode.vst3(),
        ara: gate,
        bpm: 0.0,
        key_bus,
        key: [vec![0.0; max_block], vec![0.0; max_block]],
        keyed: false,
        key_stale: false,
        extra,
        made: 0,
    };
    Ok((Vst3 { core, info }, proc))
}

/// A plug-in's buses past its main ones (W1): what they are called and hold, the input bus
/// its sidechain key goes to (the first aux input), and the output buses of its extra outputs
/// (every output bus after the first, up to [`PLUGIN_OUTS`]).
unsafe fn buses_of(
    component: &ComPtr<IComponent>,
    ins: usize,
    outs: usize,
) -> (Buses, Option<usize>, Vec<usize>) {
    let audio = MediaTypes_::kAudio as MediaType;
    let info = |dir: BusDirections, i: usize| {
        let mut b: BusInfo = std::mem::zeroed();
        (component.getBusInfo(audio, dir as BusDirection, i as i32, &mut b) == kResultOk)
            .then_some(b)
    };
    let mut buses = Buses::default();
    let key_bus = (1..ins).find(|&i| {
        info(BusDirections_::kInput, i).is_some_and(|b| b.busType as u32 == BusTypes_::kAux as u32)
    });
    if let Some(i) = key_bus {
        let name = info(BusDirections_::kInput, i).map_or(String::new(), |b| read_wstring(&b.name));
        buses.key = Some(if name.is_empty() {
            "Sidechain".into()
        } else {
            name
        });
    }
    let mut first = 1u32;
    let mut extra = Vec::new();
    for i in 0..outs {
        let b = info(BusDirections_::kOutput, i);
        let channels = b.map_or(2, |b| b.channelCount.clamp(0, 32) as u32);
        if i > 0 && extra.len() < PLUGIN_OUTS && channels > 0 {
            let out = OutBus {
                name: b.map_or(String::new(), |b| read_wstring(&b.name)),
                channels,
                first,
            };
            extra.push(i);
            buses.outs.push(out);
        }
        first += channels;
    }
    (buses, key_bus, extra)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_channel_is_asked_and_the_lowest_wins() {
        // CC 7 on channel 1 and on channel 3 (different parameters), CC 11 only on channel 2,
        // pitch bend only on channel 16.
        let mut asked = 0;
        let map = fold_channels(|ch, n| {
            asked += 1;
            match (ch, n) {
                (0, 7) => Some(10),
                (2, 7) => Some(30),
                (1, 11) => Some(11),
                (15, 129) => Some(99),
                _ => None,
            }
        });
        assert_eq!(map[7], 10, "channel 1's answer first");
        assert_eq!(map[11], 11, "a plug-in that maps on channel 2 is heard");
        assert_eq!(map[129], 99);
        assert_eq!(map[1], NONE);
        assert!(
            asked > MIDI_MAP * 15,
            "each controller is asked on each channel until found"
        );
    }

    #[test]
    fn a_notes_expression_goes_to_its_note() {
        // SAFETY: reading the union field each event's type says it holds.
        unsafe {
            let on = note_event(5, true, 64, 0.8, 0);
            assert_eq!(on.__field0.noteOn.noteId, 64);
            // Two fingers on one pitch (MPE channels 4 and 5, plus one) are two notes.
            let a = note_event(0, true, 64, 0.8, 5).__field0.noteOn.noteId;
            let b = expression_event(0, EventKind::NoteBend, 64, 1.0, 6);
            assert_eq!(a, note_id(64, 5));
            assert_ne!(a, b.__field0.noteExpressionValue.noteId);
            assert_eq!(b.__field0.noteExpressionValue.noteId, 64 + 6 * 128);
            let bend = expression_event(9, EventKind::NoteBend, 64, 12.0, 0);
            assert_eq!(
                bend.r#type,
                Event_::EventTypes_::kNoteExpressionValueEvent as u16
            );
            let x = bend.__field0.noteExpressionValue;
            assert_eq!(x.typeId, NoteExpressionTypeIDs_::kTuningTypeID);
            assert_eq!((x.noteId, bend.sampleOffset), (64, 9));
            assert!((x.value - 0.55).abs() < 1e-9);
            let slide = expression_event(0, EventKind::NoteSlide, 64, 0.25, 0);
            let x = slide.__field0.noteExpressionValue;
            assert_eq!(x.typeId, NoteExpressionTypeIDs_::kBrightnessTypeID);
            assert_eq!(x.value, 0.25);
            let p = expression_event(0, EventKind::NotePressure, 61, 0.5, 0);
            assert_eq!(p.r#type, Event_::EventTypes_::kPolyPressureEvent as u16);
            assert_eq!(
                (
                    p.__field0.polyPressure.pitch,
                    p.__field0.polyPressure.pressure
                ),
                (61, 0.5)
            );
        }
    }
}
